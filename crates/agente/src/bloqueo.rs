//! Pantalla de puesto bloqueado de Nice Panel Control (fase 9.1).
//!
//! Ventana Win32/GDI nativa a pantalla completa (sin WebView ni video),
//! ligera para 4 GB de RAM. Se muestra en la sesión interactiva del usuario
//! estándar cuando el servicio `NicePanelAgent` lo indica por el named pipe.
//!
//! Estados visuales (los decide el servicio con la conexión REAL al servidor):
//! - `SinSesion`  → «Tu espacio digital te espera.» / «Acércate a caja…»
//! - `Finalizada` → «Tu sesión ha finalizado.» / «Gracias por visitarnos…»
//! - `SinConexion`→ «Estamos restableciendo la conexión.» / «…asistencia…»
//!
//! No muestra datos de otros clientes, saldos, IP, credenciales ni detalles
//! internos: solo el nombre de estación (p. ej. PC-01) y el estado.
//!
//! Todo bajo `#[cfg(windows)]`; en Linux es un no-op para que compile.

/// Qué pantalla mostrar cuando el puesto está bloqueado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotivoPantalla {
    SinSesion,
    Finalizada,
    SinConexion,
}

/// Lo que el servicio comunica a la interfaz de puesto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VistaPuesto {
    /// Conexión real con el servidor (último heartbeat del servicio).
    pub conectado: bool,
    pub motivo: MotivoPantalla,
    /// Nombre público de la estación (p. ej. `PC-01`).
    pub estacion: String,
}

impl Default for VistaPuesto {
    fn default() -> Self {
        Self {
            conectado: false,
            motivo: MotivoPantalla::SinSesion,
            estacion: String::new(),
        }
    }
}

/// Texto que se muestra al cliente cuando no tiene sesión activa (modo
/// consola del agente, sin interfaz gráfica).
pub const MENSAJE_BLOQUEO: &str =
    "Sesión bloqueada.\n\nPaga y pide en administración que inicie tu sesión.";

#[cfg(windows)]
mod win {
    use super::{MotivoPantalla, VistaPuesto};
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;

    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateEllipticRgn,
        CreateFontW, CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse,
        EndPaint, FillRect, GetDC, GetStockObject, InvalidateRect, ReleaseDC, RoundRect, SelectClipRgn,
        SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
        DEFAULT_CHARSET, DEFAULT_PITCH, DT_CALCRECT, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
        DT_WORDBREAK, FF_DONTCARE, HDC, HFONT, HPEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID,
        SRCCOPY, TRANSPARENT, UpdateWindow,
    };
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetMessageW, GetSystemMetrics, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage,
        RegisterClassW, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
        CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, MSG, SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_SHOWWINDOW, SW_SHOW,
        WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_NCCREATE, WM_PAINT, WM_SYSCOMMAND, WM_TIMER,
        WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
    };

    // SetProcessDPIAware desde user32 (evita depender de la feature HiDpi).
    #[link(name = "user32")]
    extern "system" {
        fn SetProcessDPIAware() -> i32;
    }

    // ------------------------- paleta de marca -----------------------------
    const BG: (u8, u8, u8) = (9, 15, 28); // #090F1C
    const SURFACE: (u8, u8, u8) = (17, 29, 48); // #111D30
    const BORDE: (u8, u8, u8) = (34, 50, 82); // #223252
    const BLANCO: (u8, u8, u8) = (245, 247, 250); // #F5F7FA
    const SECUNDARIO: (u8, u8, u8) = (169, 183, 205); // #A9B7CD
    const APAGADO: (u8, u8, u8) = (102, 117, 140); // #66758C
    const NARANJA: (u8, u8, u8) = (255, 121, 25); // #FF7919
    const AZUL: (u8, u8, u8) = (22, 119, 255); // #1677FF
    const NULL_BRUSH: usize = 5;
    const NULL_PEN: usize = 8;

    fn color(rgb: (u8, u8, u8)) -> u32 {
        (rgb.0 as u32) | ((rgb.1 as u32) << 8) | ((rgb.2 as u32) << 16)
    }

    /// Mezcla lineal entre dos colores de la paleta (t en 0.0..=1.0).
    fn mezcla(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> u32 {
        let t = t.clamp(0.0, 1.0);
        let f = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
        color((f(a.0, b.0), f(a.1, b.1), f(a.2, b.2)))
    }

    /// Vista compartida entre el hilo que pide estados y la ventana.
    static VISTA: Mutex<VistaPuesto> = Mutex::new(VistaPuesto {
        conectado: false,
        motivo: MotivoPantalla::SinSesion,
        estacion: String::new(),
    });
    /// Fase de animación (incrementa cada tick del temporizador).
    static FASE: AtomicU32 = AtomicU32::new(0);

    /// Estado del bloqueo compartido entre el hilo del heartbeat y la ventana.
    #[derive(Default)]
    pub struct Bloqueo {
        visible: AtomicBool,
        hwnd: AtomicIsize,
    }

    impl Bloqueo {
        pub fn nuevo() -> Arc<Self> {
            unsafe {
                // Escalado DPI nítido en pantallas al 100/125/150 %.
                SetProcessDPIAware();
            }
            Arc::new(Self::default())
        }

        /// Compatibilidad con el modo consola: muestra la pantalla básica.
        pub fn mostrar(self: &Arc<Self>, _mensaje: &'static str) {
            self.mostrar_estado(VistaPuesto {
                conectado: true,
                motivo: MotivoPantalla::SinSesion,
                estacion: String::new(),
            });
        }

        /// Muestra o actualiza la pantalla con el estado indicado.
        pub fn mostrar_estado(self: &Arc<Self>, vista: VistaPuesto) {
            if let Ok(mut v) = VISTA.lock() {
                *v = vista;
            }
            if self.visible.swap(true, Ordering::SeqCst) {
                // Ya visible: solo repintar con el nuevo estado.
                let h = self.hwnd.load(Ordering::SeqCst);
                if h != 0 {
                    unsafe {
                        InvalidateRect(h as _, std::ptr::null(), 0);
                    }
                }
                return;
            }
            let estado = Arc::clone(self);
            thread::spawn(move || {
                let hwnd = crear_ventana();
                estado.hwnd.store(hwnd, Ordering::SeqCst);
                if hwnd != 0 {
                    if !estado.visible.load(Ordering::SeqCst) {
                        unsafe {
                            DestroyWindow(hwnd as _);
                        }
                    } else {
                        bucle_mensajes();
                        estado.hwnd.store(0, Ordering::SeqCst);
                    }
                }
            });
        }

        /// Oculta la pantalla de bloqueo (si está abierta).
        pub fn ocultar(&self) {
            self.visible.store(false, Ordering::SeqCst);
            let hwnd = self.hwnd.swap(0, Ordering::SeqCst);
            if hwnd != 0 {
                unsafe {
                    PostMessageW(hwnd as _, WM_CLOSE, 0, 0);
                }
            }
        }

        pub fn esta_visible(&self) -> bool {
            self.visible.load(Ordering::SeqCst)
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn crear_ventana() -> isize {
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let clase = wide("NicePanelPuestoUI");
            let titulo = wide("Nice Panel Control");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst,
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: CreateSolidBrush(color(BG)),
                lpszClassName: clase.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);

            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let ancho = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(640);
            let alto = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(480);

            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                clase.as_ptr(),
                titulo.as_ptr(),
                WS_POPUP | WS_VISIBLE,
                x,
                y,
                ancho,
                alto,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null_mut(),
            );
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_SHOW);
                SetTimer(hwnd, 1, 50, None);
                SetWindowPos(hwnd, HWND_TOPMOST, x, y, ancho, alto, SWP_SHOWWINDOW);
                SetForegroundWindow(hwnd);
                UpdateWindow(hwnd);
            }
            hwnd as isize
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: windows_sys::Win32::Foundation::HWND,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        match msg {
            WM_NCCREATE => DefWindowProcW(hwnd, msg, wparam, lparam),
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                pintar(hdc, (rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1));
                EndPaint(hwnd, &ps);
                0
            }
            WM_ERASEBKGND => 1,
            WM_TIMER => {
                FASE.fetch_add(1, Ordering::Relaxed);
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, 1);
                PostQuitMessage(0);
                0
            }
            // No permitir cerrar con Alt+F4 ni minimizar desde el teclado.
            WM_SYSCOMMAND => {
                let cmd = wparam & 0xFFF0;
                if cmd == 0xF060 || cmd == 0xF020 || cmd == 0xF030 {
                    0
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    fn bucle_mensajes() {
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    // --------------------------- dibujo ------------------------------------

    struct Pincel(windows_sys::Win32::Graphics::Gdi::HBRUSH);
    impl Pincel {
        fn nuevo(col: u32) -> Self {
            Self(unsafe { CreateSolidBrush(col) })
        }
    }
    impl Drop for Pincel {
        fn drop(&mut self) {
            unsafe {
                DeleteObject(self.0 as _);
            }
        }
    }
    struct Lapiz(HPEN);
    impl Drop for Lapiz {
        fn drop(&mut self) {
            unsafe {
                DeleteObject(self.0 as _);
            }
        }
    }
    struct Fuente(HFONT);
    impl Drop for Fuente {
        fn drop(&mut self) {
            unsafe {
                DeleteObject(self.0 as _);
            }
        }
    }

    fn fuente(px: i32, peso: u32) -> Fuente {
        let face = wide("Segoe UI");
        Fuente(unsafe {
            CreateFontW(
                -px.max(8),
                0,
                0,
                0,
                peso as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                (DEFAULT_PITCH | FF_DONTCARE) as u32,
                face.as_ptr(),
            )
        })
    }

    unsafe fn texto(hdc: HDC, s: &str, f: &Fuente, col: u32, rect: RECT, formato: u32) -> RECT {
        let mut rc = rect;
        let w: Vec<u16> = s.encode_utf16().collect();
        let prev = SelectObject(hdc, f.0 as _);
        SetTextColor(hdc, col);
        SetBkMode(hdc, TRANSPARENT as i32);
        DrawTextW(hdc, w.as_ptr(), w.len() as i32, &mut rc, formato);
        SelectObject(hdc, prev);
        rc
    }

    fn medir(px: i32, peso: u32, s: &str) -> i32 {
        unsafe {
            let hdc = GetDC(std::ptr::null_mut());
            let f = fuente(px, peso);
            let rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let r = texto(hdc, s, &f, 0xFFFFFF, rc, DT_CALCRECT | DT_SINGLELINE);
            ReleaseDC(std::ptr::null_mut(), hdc);
            r.right - r.left
        }
    }

    fn pintar(hdc: HDC, w: i32, h: i32) {
        unsafe {
            // Doble búfer para que la animación no parpadee.
            let mem = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, w, h);
            let prev = SelectObject(mem, bmp as _);
            let dc = mem;

            // Fondo #090F1C.
            let rc_todo = RECT { left: 0, top: 0, right: w, bottom: h };
            let fondo = Pincel::nuevo(color(BG));
            FillRect(dc, &rc_todo, fondo.0);

            let vista = VISTA.lock().map(|v| v.clone()).unwrap_or_default();
            let k = ((h as f32) / 768.0).min((w as f32) / 1100.0).max(0.6);
            let fase = (FASE.load(Ordering::Relaxed) as f32) * 0.055; // s
            let pulso = 0.5 + 0.5 * (fase * 2.2).sin(); // 0..1, ~2.9 s

            let i = |v: f32| -> i32 { (v * k).round() as i32 };
            let cx = w / 2;

            // --- Chip de conexión (arriba a la derecha) -------------------
            let chip_txt = if vista.conectado {
                "Conectado a Nice Panel Control"
            } else {
                "Sin conexión al servidor"
            };
            let f_chip = fuente(i(17.0), 600);
            let tw = medir(i(17.0), 600, chip_txt);
            let chip_h = i(40.0);
            let chip_x1 = w - i(40.0);
            let chip_x0 = chip_x1 - tw - i(58.0);
            let chip_y0 = i(30.0);
            let chip_y1 = chip_y0 + chip_h;
            let borde_chip = mezcla(SURFACE, if vista.conectado { BLANCO } else { NARANJA }, 0.10);
            let p_chip = Lapiz(CreatePen(PS_SOLID, 1.max(i(1.2)), borde_chip));
            let b_chip = Pincel::nuevo(color(SURFACE));
            let p_prev = SelectObject(dc, p_chip.0 as _);
            let b_prev = SelectObject(dc, b_chip.0 as _);
            RoundRect(dc, chip_x0, chip_y0, chip_x1, chip_y1, i(18.0), i(18.0));
            SelectObject(dc, p_prev);
            SelectObject(dc, b_prev);
            // Punto de conexión con pulso suave (azul conectado / naranja sin conexión).
            let base_dot = if vista.conectado { AZUL } else { NARANJA };
            let dot_col = mezcla(SURFACE, base_dot, 0.55 + 0.45 * pulso);
            let dot_r = (i(5.0) as f32 * (0.85 + 0.25 * pulso)).round() as i32;
            let dot_x = chip_x0 + i(22.0);
            let dot_y = (chip_y0 + chip_y1) / 2;
            let p_dot = Pincel::nuevo(dot_col);
            let pv = SelectObject(dc, p_dot.0 as _);
            let pn = SelectObject(dc, GetStockObject(NULL_PEN as i32) as _);
            Ellipse(dc, dot_x - dot_r, dot_y - dot_r, dot_x + dot_r, dot_y + dot_r);
            SelectObject(dc, pn);
            SelectObject(dc, pv);
            let col_chip_txt = if vista.conectado {
                SECUNDARIO
            } else {
                (232, 196, 168)
            };
            let r_txt = RECT {
                left: chip_x0 + i(38.0),
                top: chip_y0,
                right: chip_x1 - i(14.0),
                bottom: chip_y1,
            };
            texto(
                dc,
                chip_txt,
                &f_chip,
                color(col_chip_txt),
                r_txt,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            // --- Logo (esfera blanca con bandas naranja y azul) -----------
            let cy = (h as f32 * 0.30) as i32;
            let r = i(60.0);

            // Anillos orbitales con respiración (azul + naranja muy tenues).
            for (idx, (base, off, amp)) in [(AZUL, 12.0f32, 6.0f32), (NARANJA, 26.0, 9.0)]
                .iter()
                .enumerate()
            {
                let rr = r + i(off + amp * (if idx == 0 { pulso } else { 1.0 - pulso }));
                let col = mezcla(
                    BG,
                    *base,
                    if idx == 0 {
                        0.30 + 0.25 * pulso
                    } else {
                        0.14 + 0.14 * pulso
                    },
                );
                let lap = Lapiz(CreatePen(PS_SOLID, 1.max(i(2.0)), col));
                let p0 = SelectObject(dc, lap.0 as _);
                let b0 = SelectObject(dc, GetStockObject(NULL_BRUSH as i32) as _);
                Ellipse(dc, cx - rr, cy - rr, cx + rr, cy + rr);
                SelectObject(dc, b0);
                SelectObject(dc, p0);
            }

            // Esfera blanca + bandas recortadas al círculo.
            let esfera = Pincel::nuevo(color(BLANCO));
            let p_null = SelectObject(dc, GetStockObject(NULL_PEN as i32) as _);
            let b_prev2 = SelectObject(dc, esfera.0 as _);
            Ellipse(dc, cx - r, cy - r, cx + r, cy + r);
            SelectObject(dc, b_prev2);
            SelectObject(dc, p_null);

            let hrgn = CreateEllipticRgn(cx - r, cy - r, cx + r, cy + r);
            SelectClipRgn(dc, hrgn);
            let banda_n = Pincel::nuevo(color(NARANJA));
            let rc_n = RECT {
                left: cx - r,
                top: cy - (r * 56) / 100,
                right: cx + r,
                bottom: cy - (r * 26) / 100,
            };
            FillRect(dc, &rc_n, banda_n.0);
            let banda_a = Pincel::nuevo(color(AZUL));
            let rc_a = RECT {
                left: cx - r,
                top: cy + (r * 20) / 100,
                right: cx + r,
                bottom: cy + (r * 50) / 100,
            };
            FillRect(dc, &rc_a, banda_a.0);
            SelectClipRgn(dc, std::ptr::null_mut());
            DeleteObject(hrgn as _);
            // Aro azul de la esfera.
            let aro = Lapiz(CreatePen(PS_SOLID, 1.max(i(3.0)), color(AZUL)));
            let a0 = SelectObject(dc, aro.0 as _);
            let a1 = SelectObject(dc, GetStockObject(NULL_BRUSH as i32) as _);
            Ellipse(dc, cx - r, cy - r, cx + r, cy + r);
            SelectObject(dc, a1);
            SelectObject(dc, a0);

            // --- Nombre de la estación ------------------------------------
            let f_lbl = fuente(i(14.0), 600);
            let y_lbl = cy + r + i(46.0);
            let r_lbl = RECT {
                left: cx - i(220.0),
                top: y_lbl,
                right: cx + i(220.0),
                bottom: y_lbl + i(18.0),
            };
            texto(
                dc,
                "ESTACIÓN",
                &f_lbl,
                color(APAGADO),
                r_lbl,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            let est = if vista.estacion.trim().is_empty() {
                "PC"
            } else {
                vista.estacion.trim()
            };
            let f_est = fuente(i(22.0), 700);
            let ew = medir(i(22.0), 700, est);
            let pill_w = ew + i(44.0);
            let pill_h = i(40.0);
            let pill_x0 = cx - pill_w / 2;
            let pill_y0 = y_lbl + i(22.0);
            let p_pill = Lapiz(CreatePen(PS_SOLID, 1.max(i(1.2)), color(BORDE)));
            let b_pill = Pincel::nuevo(color(SURFACE));
            let q0 = SelectObject(dc, p_pill.0 as _);
            let q1 = SelectObject(dc, b_pill.0 as _);
            RoundRect(dc, pill_x0, pill_y0, pill_x0 + pill_w, pill_y0 + pill_h, i(18.0), i(18.0));
            SelectObject(dc, q1);
            SelectObject(dc, q0);
            let r_pill = RECT {
                left: pill_x0,
                top: pill_y0,
                right: pill_x0 + pill_w,
                bottom: pill_y0 + pill_h,
            };
            texto(dc, est, &f_est, color(BLANCO), r_pill, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

            // --- Mensaje principal y secundario ---------------------------
            let (titulo, subtitulo): (&str, &str) = match vista.motivo {
                MotivoPantalla::SinSesion => (
                    "Tu espacio digital te espera.",
                    "Acércate a caja para iniciar tu sesión.",
                ),
                MotivoPantalla::Finalizada => (
                    "Tu sesión ha finalizado.",
                    "Gracias por visitarnos. Si deseas continuar, solicita una nueva sesión en caja.",
                ),
                MotivoPantalla::SinConexion => (
                    "Estamos restableciendo la conexión.",
                    "Por favor, solicita asistencia al personal.",
                ),
            };

            let y_tit = pill_y0 + pill_h + i(56.0);
            let f_tit = fuente(i(48.0), 600);
            let r_tit = RECT {
                left: i(30.0),
                top: y_tit,
                right: w - i(30.0),
                bottom: y_tit + i(70.0),
            };
            texto(dc, titulo, &f_tit, color(BLANCO), r_tit, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

            let f_sub = fuente(i(25.0), 400);
            let ancho_sub = i(900.0).min(w - i(80.0));
            let r_sub = RECT {
                left: cx - ancho_sub / 2,
                top: y_tit + i(74.0),
                right: cx + ancho_sub / 2,
                bottom: y_tit + i(74.0) + i(130.0),
            };
            texto(dc, subtitulo, &f_sub, color(SECUNDARIO), r_sub, DT_CENTER | DT_WORDBREAK);

            // --- Pie discreto ---------------------------------------------
            let f_pie = fuente(i(16.0), 400);
            let r_pie = RECT {
                left: i(40.0),
                top: h - i(42.0),
                right: w - i(40.0),
                bottom: h - i(16.0),
            };
            texto(
                dc,
                "Nice Panel Control · by Nice Photo Store™",
                &f_pie,
                color(APAGADO),
                r_pie,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            // Volcar el búfer a la pantalla.
            BitBlt(hdc, 0, 0, w, h, dc, 0, 0, SRCCOPY);
            SelectObject(dc, prev);
            DeleteObject(bmp as _);
            DeleteDC(mem);
        }
    }
}

#[cfg(windows)]
pub use win::Bloqueo;

/// En plataformas no-Windows el bloqueo es un no-op (solo registro).
#[cfg(not(windows))]
#[derive(Default)]
pub struct Bloqueo;

#[cfg(not(windows))]
impl Bloqueo {
    pub fn nuevo() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self)
    }
    pub fn mostrar(self: &std::sync::Arc<Self>, _mensaje: &'static str) {}
    pub fn mostrar_estado(self: &std::sync::Arc<Self>, _vista: VistaPuesto) {}
    pub fn ocultar(&self) {}
    pub fn esta_visible(&self) -> bool {
        false
    }
}
