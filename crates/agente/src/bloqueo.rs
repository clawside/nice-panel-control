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
//! FASE 12: mientras la sesión está activa (`Desbloqueado`) no se oculta del
//! todo: queda una franja publicitaria estrecha pegada al borde derecho,
//! reservando su espacio en el área de trabajo de Windows (AppBar) para no
//! tapar ningún programa ni robar el foco. Es GDI puro, sin animación ni
//! temporizador en ese modo, pensada para equipos de 4 GB de RAM.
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

/// Promoción que se muestra en la franja derecha mientras hay sesión activa.
/// (Fase 12: primer ejemplo; los textos se cambian aquí sin tocar el diseño.)
pub const PROMO_TITULO_A: &str = "PANQUE";
pub const PROMO_TITULO_B: &str = "+ NESCAFÉ";
pub const PROMO_PRECIO: &str = "Bs. 4.290,00";
pub const PROMO_ETIQUETA: &str = "PROMO DEL DÍA";
pub const PROMO_PIE: &str = "Nice Photo Store";

/// Ancho de la franja publicitaria para un ancho de pantalla dado.
/// Estrecha a propósito (entre 104 y 150 px) para no quitar espacio útil.
pub fn ancho_publicidad(ancho_pantalla: i32) -> i32 {
    (((ancho_pantalla.max(640) as f32) * 0.085).round() as i32).clamp(104, 150)
}

/// Formato compacto del contador de sesión: `MM:SS` o `HH:MM:SS` si pasa de 1 h.
pub fn formatear_tiempo(seg: u64) -> String {
    let (h, m, s) = (seg / 3600, (seg % 3600) / 60, seg % 60);
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod pruebas_publicidad {
    use super::*;

    #[test]
    fn franja_angosta_y_proporcional() {
        assert_eq!(ancho_publicidad(1024), 104);
        assert_eq!(ancho_publicidad(1366), 116);
        assert_eq!(ancho_publicidad(1920), 150);
        assert_eq!(ancho_publicidad(3840), 150);
        assert!(ancho_publicidad(1366) * 100 / 1366 <= 9);
        assert_eq!(formatear_tiempo(0), "00:00");
        assert_eq!(formatear_tiempo(65), "01:05");
        assert_eq!(formatear_tiempo(59 * 60 + 59), "59:59");
        assert_eq!(formatear_tiempo(3600), "01:00:00");
        assert_eq!(formatear_tiempo(3661), "01:01:01");
    }
}

#[cfg(windows)]
mod win {
    use super::{MotivoPantalla, VistaPuesto};
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, AtomicU32, AtomicU8, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;

    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateEllipticRgn,
        CreateFontW, CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse,
        EndPaint, FillRect, GetDC, GetStockObject, InvalidateRect, LineTo, MoveToEx, ReleaseDC,
        RoundRect, SelectClipRgn, SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
        CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CALCRECT, DT_CENTER, DT_SINGLELINE,
        DT_VCENTER, DT_WORDBREAK, FF_DONTCARE, HDC, HFONT, HPEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
        PS_SOLID, SRCCOPY, TRANSPARENT, UpdateWindow,
    };
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        SHAppBarMessage, APPBARDATA, ABE_RIGHT, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetMessageW, GetSystemMetrics, GetWindowLongPtrW, KillTimer, LoadCursorW, PostMessageW,
        PostQuitMessage, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE,
        HWND_TOPMOST, IDC_ARROW, MSG, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_NCCREATE, WM_PAINT, WM_SYSCOMMAND,
        WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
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
    /// Modo de la ventana: 0 = oculta, 1 = bloqueo a pantalla completa,
    /// 2 = franja publicitaria lateral (sesión activa).
    static MODO: AtomicU8 = AtomicU8::new(0);
    /// Registro activo de la ventana como AppBar (reserva el borde derecho).
    static APPBAR: AtomicBool = AtomicBool::new(false);
    /// Inicio UTC (segundos UNIX) de la sesión activa; 0 = sin dato.
    static INICIO_SESION: AtomicI64 = AtomicI64::new(0);
    /// Mensaje privado: aplicar el modo/geometría actual a la ventana viva.
    const WM_APLICAR: u32 = 0x8000 + 1;
    /// Mensaje privado de notificación AppBar (ABN_POSCHANGED = 1).
    const WM_APPBAR_NOTIFY: u32 = 0x8000 + 2;
    /// Cambio de resolución/área de escritorio (p. ej. al redimensionar la VM).
    const WM_DISPLAYCHANGE: u32 = 0x007E;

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

        /// Muestra o actualiza la pantalla de bloqueo con el estado indicado.
        pub fn mostrar_estado(self: &Arc<Self>, vista: VistaPuesto) {
            if let Ok(mut v) = VISTA.lock() {
                *v = vista;
            }
            MODO.store(1, Ordering::SeqCst);
            self.aplicar();
        }

        /// Sesión activa: muestra la franja publicitaria del borde derecho.
        pub fn mostrar_publicidad(self: &Arc<Self>, vista: VistaPuesto, inicio_unix: Option<i64>) {
            if let Ok(mut v) = VISTA.lock() {
                *v = vista;
            }
            INICIO_SESION.store(inicio_unix.unwrap_or(0), Ordering::SeqCst);
            MODO.store(2, Ordering::SeqCst);
            self.aplicar();
        }

        /// Crea la ventana si hace falta o pide al hilo de ventana que se
        /// reposicione/repinte en el modo actual.
        fn aplicar(self: &Arc<Self>) {
            if self.visible.swap(true, Ordering::SeqCst) {
                let h = self.hwnd.load(Ordering::SeqCst);
                if h != 0 {
                    unsafe {
                        PostMessageW(h as _, WM_APLICAR, 0, 0);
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
                        unsafe {
                            configurar_layout(hwnd as _);
                        }
                        bucle_mensajes();
                        estado.hwnd.store(0, Ordering::SeqCst);
                    }
                }
            });
        }

        /// Oculta la ventana (si está abierta).
        pub fn ocultar(&self) {
            MODO.store(0, Ordering::SeqCst);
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

            // Se crea oculta y con tamaño mínimo; `configurar_layout` decide
            // si es pantalla completa (bloqueo) o franja derecha (publicidad).
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                clase.as_ptr(),
                titulo.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null_mut(),
            );
            if !hwnd.is_null() {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    1,
                    1,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            hwnd as isize
        }
    }

    /// Retira el registro AppBar si estaba activo (devuelve el área de trabajo).
    unsafe fn quitar_appbar(hwnd: HWND) {
        if APPBAR.swap(false, Ordering::SeqCst) {
            let mut abd: APPBARDATA = std::mem::zeroed();
            abd.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
            abd.hWnd = hwnd;
            SHAppBarMessage(ABM_REMOVE, &mut abd);
        }
    }

    /// Aplica la geometría según el modo actual:
    /// - 2 (publicidad): franja estrecha pegada al borde derecho, registrada
    ///   como AppBar para reservar espacio y no tapar programas, sin foco.
    /// - 1 (bloqueo): pantalla completa sobre todos los monitores, con foco.
    unsafe fn configurar_layout(hwnd: HWND) {
        let modo = MODO.load(Ordering::SeqCst);
        if modo == 2 {
            let sw = GetSystemMetrics(SM_CXSCREEN).max(640);
            let sh = GetSystemMetrics(SM_CYSCREEN).max(480);
            let ancho = super::ancho_publicidad(sw).min(sw / 3);

            let mut abd: APPBARDATA = std::mem::zeroed();
            abd.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
            abd.hWnd = hwnd;
            abd.uEdge = ABE_RIGHT;
            abd.rc = RECT {
                left: sw - ancho,
                top: 0,
                right: sw,
                bottom: sh,
            };
            if !APPBAR.load(Ordering::SeqCst) {
                let mut nuevo: APPBARDATA = std::mem::zeroed();
                nuevo.cbSize = abd.cbSize;
                nuevo.hWnd = hwnd as _;
                nuevo.uCallbackMessage = WM_APPBAR_NOTIFY;
                if SHAppBarMessage(ABM_NEW, &mut nuevo) != 0 {
                    APPBAR.store(true, Ordering::SeqCst);
                }
            }
            let mut rc = abd.rc;
            if APPBAR.load(Ordering::SeqCst) {
                SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                rc = abd.rc;
                // Forzamos el ancho exacto de la franja tras la consulta.
                rc.left = rc.right - ancho;
                abd.rc = rc;
                SHAppBarMessage(ABM_SETPOS, &mut abd);
                rc = abd.rc;
            }
            if rc.right - rc.left <= 0 || rc.bottom - rc.top <= 0 {
                rc = RECT {
                    left: sw - ancho,
                    top: 0,
                    right: sw,
                    bottom: sh,
                };
            }
            // Si venía de pantalla completa, ocultar una vez para soltar el
            // foco; en cambios de resolución con la franja ya visible NO se
            // oculta, para que Explorer reacomode las ventanas maximizadas.
            let ex_antes = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let ya_promo = (ex_antes & (WS_EX_NOACTIVATE as isize)) != 0;
            if !ya_promo {
                ShowWindow(hwnd, SW_HIDE);
            }
            // No robar foco ni activarse al aparecer.
            let ex = ex_antes | (WS_EX_NOACTIVATE as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
            // En la franja el temporizador solo refresca el contador (1 s).
            KillTimer(hwnd, 1);
            SetTimer(hwnd, 1, 1000, None);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                rc.left,
                rc.top,
                rc.right - rc.left,
                rc.bottom - rc.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            );
            InvalidateRect(hwnd, std::ptr::null(), 0);
        } else {
            quitar_appbar(hwnd);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !(WS_EX_NOACTIVATE as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let ancho = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(640);
            let alto = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(480);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                ancho,
                alto,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            );
            ShowWindow(hwnd, SW_SHOW);
            SetTimer(hwnd, 1, 50, None);
            SetForegroundWindow(hwnd);
            UpdateWindow(hwnd);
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
            WM_APLICAR => {
                configurar_layout(hwnd);
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_DISPLAYCHANGE => {
                // La VM cambió de resolución (redimensión de vmconnect/RDP):
                // recalcular ancho, AppBar y posición sin esperar otro evento.
                if MODO.load(Ordering::SeqCst) != 0 {
                    configurar_layout(hwnd);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_APPBAR_NOTIFY => {
                // ABN_POSCHANGED (1): cambió el área de trabajo/barra de tareas.
                if wparam == 1 && MODO.load(Ordering::SeqCst) == 2 {
                    configurar_layout(hwnd);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_TIMER => {
                match MODO.load(Ordering::SeqCst) {
                    // Pantalla de bloqueo: animación a 20 fps.
                    1 => {
                        FASE.fetch_add(1, Ordering::Relaxed);
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    // Franja publicitaria: solo cambia el reloj de sesión (1 s).
                    2 => {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, 1);
                quitar_appbar(hwnd);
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
            if MODO.load(Ordering::SeqCst) == 2 {
                pintar_publicidad(hdc, w, h);
                return;
            }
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

    /// Franja publicitaria lateral que se muestra durante la sesión activa.
    /// Estática (sin temporizador ni animación), GDI puro, ~1 repintado al abrir.
    fn pintar_publicidad(hdc: HDC, w: i32, h: i32) {
        unsafe {
            let mem = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, w, h);
            let prev = SelectObject(mem, bmp as _);
            let dc = mem;

            let rc_todo = RECT { left: 0, top: 0, right: w, bottom: h };
            let fondo = Pincel::nuevo(color(BG));
            FillRect(dc, &rc_todo, fondo.0);

            let k = (w as f32 / 112.0).clamp(0.82, 1.35);
            let i = |v: f32| -> i32 { (v * k).round() as i32 };
            let cx = w / 2;

            // Borde izquierdo y acento superior de marca.
            let borde = Pincel::nuevo(color(BORDE));
            FillRect(dc, &RECT { left: 0, top: 0, right: i(2.0).max(1), bottom: h }, borde.0);
            let acento = Pincel::nuevo(color(NARANJA));
            FillRect(dc, &RECT { left: 0, top: 0, right: w, bottom: i(3.0).max(2) }, acento.0);
            let acento_azul = Pincel::nuevo(color(AZUL));
            FillRect(dc, &RECT { left: 0, top: i(3.0).max(2), right: w, bottom: i(5.0).max(3) }, acento_azul.0);

            let top = ((h - i(262.0)) / 2).max(i(20.0));

            // Logo: esfera blanca con bandas naranja y azul.
            let ly = top + i(16.0);
            let r = i(14.0).max(8);
            let old_pen = SelectObject(dc, GetStockObject(NULL_PEN as i32) as _);
            let esfera = Pincel::nuevo(color(BLANCO));
            let b0 = SelectObject(dc, esfera.0 as _);
            Ellipse(dc, cx - r, ly - r, cx + r, ly + r);
            SelectObject(dc, b0);
            let hrgn = CreateEllipticRgn(cx - r, ly - r, cx + r, ly + r);
            SelectClipRgn(dc, hrgn);
            let band_n = Pincel::nuevo(color(NARANJA));
            FillRect(
                dc,
                &RECT {
                    left: cx - r,
                    top: ly - (r * 60) / 100,
                    right: cx + r,
                    bottom: ly - (r * 22) / 100,
                },
                band_n.0,
            );
            let band_a = Pincel::nuevo(color(AZUL));
            FillRect(
                dc,
                &RECT {
                    left: cx - r,
                    top: ly + (r * 14) / 100,
                    right: cx + r,
                    bottom: ly + (r * 52) / 100,
                },
                band_a.0,
            );
            SelectClipRgn(dc, std::ptr::null_mut());
            DeleteObject(hrgn as _);
            let aro = Lapiz(CreatePen(PS_SOLID, i(1.3).max(1), color(AZUL)));
            let p_prev = SelectObject(dc, aro.0 as _);
            let old_br = SelectObject(dc, GetStockObject(NULL_BRUSH as i32) as _);
            Ellipse(dc, cx - r, ly - r, cx + r, ly + r);
            SelectObject(dc, old_br);
            SelectObject(dc, p_prev);
            SelectObject(dc, old_pen);

            // Etiqueta.
            let f_eti = fuente(i(8.8).max(8), 700);
            let r_eti = RECT {
                left: i(6.0),
                top: top + i(38.0),
                right: w - i(6.0),
                bottom: top + i(52.0),
            };
            texto(
                dc,
                super::PROMO_ETIQUETA,
                &f_eti,
                color(NARANJA),
                r_eti,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            // --- Iconos: panque apilado + taza de café (formas simples) ---
            let pen_null = SelectObject(dc, GetStockObject(NULL_PEN as i32) as _);
            let py = top + i(72.0);
            let px = cx - i(19.0);
            let pw = i(42.0);
            let ph = i(10.0);
            let plato = Pincel::nuevo(color(BORDE));
            let bp = SelectObject(dc, plato.0 as _);
            Ellipse(dc, px - pw / 2 - i(4.0), py + i(20.0), px + pw / 2 + i(4.0), py + i(28.0));
            SelectObject(dc, bp);
            for n in 0..3 {
                let col = match n {
                    0 => mezcla(NARANJA, BLANCO, 0.22),
                    1 => color(NARANJA),
                    _ => mezcla(NARANJA, (110, 55, 15), 0.25),
                };
                let panc = Pincel::nuevo(col);
                let b = SelectObject(dc, panc.0 as _);
                let y = py + i(3.0) + i(6.0 * n as f32);
                Ellipse(dc, px - pw / 2, y, px + pw / 2, y + ph);
                SelectObject(dc, b);
            }
            // Mantequilla.
            let mantequilla = Pincel::nuevo(color((255, 220, 130)));
            let bm = SelectObject(dc, mantequilla.0 as _);
            let mw = i(10.0);
            let mh = i(5.0);
            let my = py + i(1.0);
            RoundRect(dc, px - mw / 2, my, px + mw / 2, my + mh, i(2.0), i(2.0));
            SelectObject(dc, bm);

            // Taza de café con vapor y asa.
            let tx = cx + i(15.0);
            let ty = py + i(2.0);
            let tw = i(26.0);
            let th = i(24.0);
            let vapor = Lapiz(CreatePen(PS_SOLID, i(1.5).max(1), color(SECUNDARIO)));
            let pv = SelectObject(dc, vapor.0 as _);
            MoveToEx(dc, tx + i(7.0), ty - i(9.0), std::ptr::null_mut());
            LineTo(dc, tx + i(9.0), ty - i(4.0));
            MoveToEx(dc, tx + i(15.0), ty - i(11.0), std::ptr::null_mut());
            LineTo(dc, tx + i(17.0), ty - i(5.0));
            SelectObject(dc, pv);
            let asa = Lapiz(CreatePen(PS_SOLID, i(2.2).max(1), color(BLANCO)));
            let pa = SelectObject(dc, asa.0 as _);
            let ba = SelectObject(dc, GetStockObject(NULL_BRUSH as i32) as _);
            Ellipse(dc, tx + tw - i(3.0), ty + i(6.0), tx + tw + i(9.0), ty + i(18.0));
            SelectObject(dc, ba);
            SelectObject(dc, pa);
            let taza = Pincel::nuevo(color(BLANCO));
            let bt = SelectObject(dc, taza.0 as _);
            RoundRect(dc, tx, ty, tx + tw, ty + th, i(5.0), i(5.0));
            let franja = Pincel::nuevo(color(NARANJA));
            FillRect(
                dc,
                &RECT {
                    left: tx + i(2.0),
                    top: ty + th - i(6.0),
                    right: tx + tw - i(2.0),
                    bottom: ty + th - i(3.0),
                },
                franja.0,
            );
            let cafe = Pincel::nuevo(color((92, 54, 28)));
            let bc = SelectObject(dc, cafe.0 as _);
            Ellipse(dc, tx + i(2.0), ty + i(1.0), tx + tw - i(2.0), ty + i(6.0));
            SelectObject(dc, bc);
            SelectObject(dc, bt);
            SelectObject(dc, pen_null);

            // --- Textos de la promoción ---------------------------------
            let f_t1 = fuente(i(14.5).max(11), 700);
            let r_t1 = RECT {
                left: i(4.0),
                top: top + i(126.0),
                right: w - i(4.0),
                bottom: top + i(146.0),
            };
            texto(
                dc,
                super::PROMO_TITULO_A,
                &f_t1,
                color(BLANCO),
                r_t1,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            let f_t2 = fuente(i(11.0).max(9), 700);
            let r_t2 = RECT {
                left: i(4.0),
                top: top + i(146.0),
                right: w - i(4.0),
                bottom: top + i(162.0),
            };
            texto(
                dc,
                super::PROMO_TITULO_B,
                &f_t2,
                color(NARANJA),
                r_t2,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            let sep = Pincel::nuevo(color(NARANJA));
            FillRect(
                dc,
                &RECT {
                    left: cx - i(16.0),
                    top: top + i(172.0),
                    right: cx + i(16.0),
                    bottom: top + i(174.5),
                },
                sep.0,
            );

            // Precio autoajustado al ancho de la franja.
            let maxw = w - i(12.0);
            let mut ppx = i(15.0).max(11);
            while ppx > 9 && medir(ppx, 700, super::PROMO_PRECIO) > maxw {
                ppx -= 1;
            }
            let f_pre = fuente(ppx, 700);
            let r_pre = RECT {
                left: i(2.0),
                top: top + i(180.0),
                right: w - i(2.0),
                bottom: top + i(206.0),
            };
            texto(
                dc,
                super::PROMO_PRECIO,
                &f_pre,
                color(BLANCO),
                r_pre,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            // Contador de tiempo de la sesión activa (caja redondeada).
            let inicio = INICIO_SESION.load(Ordering::SeqCst);
            let ahora = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let seg = if inicio > 0 { (ahora - inicio).max(0) as u64 } else { 0 };
            let reloj = super::formatear_tiempo(seg);
            let t_top = top + i(214.0);
            let t_bot = top + i(262.0);
            let pen_t = Lapiz(CreatePen(PS_SOLID, i(1.2).max(1), color(BORDE)));
            let p_t = SelectObject(dc, pen_t.0 as _);
            let br_t = Pincel::nuevo(color(SURFACE));
            let b_t = SelectObject(dc, br_t.0 as _);
            RoundRect(dc, i(9.0), t_top, w - i(9.0), t_bot, i(8.0), i(8.0));
            SelectObject(dc, b_t);
            SelectObject(dc, p_t);
            let f_tl = fuente(i(6.8).max(7), 700);
            let r_tl = RECT {
                left: i(10.0),
                top: t_top + i(5.0),
                right: w - i(10.0),
                bottom: t_top + i(15.0),
            };
            texto(
                dc,
                "TIEMPO DE SESIÓN",
                &f_tl,
                color(NARANJA),
                r_tl,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            let f_tv = fuente(i(17.0).max(12), 700);
            let r_tv = RECT {
                left: i(8.0),
                top: t_top + i(15.0),
                right: w - i(8.0),
                bottom: t_bot - i(4.0),
            };
            texto(
                dc,
                &reloj,
                &f_tv,
                color(BLANCO),
                r_tv,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            let f_pie = fuente(i(8.5).max(8), 500);
            let r_pie = RECT {
                left: i(3.0),
                top: h - i(30.0),
                right: w - i(3.0),
                bottom: h - i(16.0),
            };
            texto(
                dc,
                super::PROMO_PIE,
                &f_pie,
                color(APAGADO),
                r_pie,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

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
    pub fn mostrar_publicidad(self: &std::sync::Arc<Self>, _vista: VistaPuesto, _inicio_unix: Option<i64>) {}
    pub fn ocultar(&self) {}
    pub fn esta_visible(&self) -> bool {
        false
    }
}
