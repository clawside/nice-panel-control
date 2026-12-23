//! Ventana de bloqueo nativa de Windows (opción A, sin WebView).
//!
//! - Se muestra a pantalla completa en la sesión del usuario cliente
//!   (cuenta `NICEPHOTO`) cuando el servidor manda `Bloquear` o `IniciarSesion`
//!   sin sesión activa.
//! - Se destruye cuando el servidor manda `Desbloquear`.
//! - No toca cuentas ni credenciales: es una ventana Win32 propia con el
//!   mensaje "Sesión bloqueada" (el operador inicia la sesión desde el panel).
//!
//! Todo bajo `#[cfg(windows)]`; en Linux (desarrollo) es un no-op para que el
//! crate compile y sus pruebas corran.

#[cfg(windows)]
mod win {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::Arc;
    use std::thread;

    /// Estado compartido entre el bucle de heartbeat y la ventana.
    #[derive(Default)]
    pub struct Bloqueo {
        visible: AtomicBool,
        hwnd: AtomicIsize,
    }

    impl Bloqueo {
        pub fn nuevo() -> Arc<Self> {
            Arc::new(Self::default())
        }

        /// Pide mostrar la ventana en su propio hilo (idempotente).
        pub fn mostrar(self: &Arc<Self>, mensaje: &'static str) {
            if self.visible.swap(true, Ordering::SeqCst) {
                return;
            }
            let estado = Arc::clone(self);
            thread::spawn(move || {
                eprintln!("[bloqueo] hilo: creando ventana");
                let hwnd = crear_ventana(mensaje);
                eprintln!("[bloqueo] hwnd={hwnd}");
                estado.hwnd.store(hwnd, Ordering::SeqCst);
                if hwnd != 0 {
                    // Si el servidor pidió desbloquear mientras se creaba,
                    // cerrarla ya.
                    if !estado.visible.load(Ordering::SeqCst) {
                        unsafe {
                            cerrar(hwnd);
                        }
                    } else {
                        bucle_mensajes();
                    }
                }
            });
        }

        /// Cierra la ventana de bloqueo (si está abierta).
        pub fn ocultar(&self) {
            self.visible.store(false, Ordering::SeqCst);
            let hwnd = self.hwnd.swap(0, Ordering::SeqCst);
            if hwnd != 0 {
                unsafe {
                    cerrar(hwnd as _);
                }
            }
        }

        pub fn esta_visible(&self) -> bool {
            self.visible.load(Ordering::SeqCst)
        }
    }

    unsafe fn cerrar(hwnd: isize) {
        use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
        // WM_CLOSE = 0x0010
        PostMessageW(hwnd as _, 0x0010, 0, 0);
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn crear_ventana(mensaje: &'static str) -> isize {
        use windows_sys::Win32::Graphics::Gdi::COLOR_WINDOW;
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        // Estilos de static (winuser.h).
        const SS_CENTER: u32 = 0x0000_0001;
        const SS_CENTERIMAGE: u32 = 0x0000_0200;

        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let clase = wide("NicePanelBloqueo");
            let titulo = wide("Nice Panel Control");

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst,
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_WINDOW + 1) as usize as _,
                lpszClassName: clase.as_ptr(),
                ..std::mem::zeroed()
            };
            // Ignora error si la clase ya existe (llamadas repetidas).
            RegisterClassW(&wc);

            let ancho = GetSystemMetrics(SM_CXSCREEN);
            let alto = GetSystemMetrics(SM_CYSCREEN);

            // Ventana topmost, borde simple, a pantalla completa.
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                clase.as_ptr(),
                titulo.as_ptr(),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                ancho,
                alto,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null_mut(),
            );

            // Pintar el texto directo como STATIC hijo con la fuente del sistema.
            if !hwnd.is_null() {
                let texto = wide(mensaje);
                let estatico = CreateWindowExW(
                    0,
                    wide("STATIC").as_ptr(),
                    texto.as_ptr(),
                    WS_CHILD | WS_VISIBLE | SS_CENTER | SS_CENTERIMAGE,
                    0,
                    alto / 2 - 60,
                    ancho,
                    120,
                    hwnd,
                    std::ptr::null_mut(),
                    hinst,
                    std::ptr::null_mut(),
                );
                let _ = estatico;
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
                SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, ancho, alto, SWP_SHOWWINDOW);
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
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        match msg {
            // WM_CLOSE / WM_DESTROY: destruir y salir del bucle.
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            // No permitir cerrar con Alt+F4 desde el teclado del cliente.
            WM_SYSCOMMAND => {
                // SC_CLOSE = 0xF060
                if (wparam & 0xFFF0) == 0xF060 {
                    0
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    fn bucle_mensajes() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, TranslateMessage, DispatchMessageW, MSG};
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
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
    pub fn ocultar(&self) {}
    pub fn esta_visible(&self) -> bool {
        false
    }
}

/// Texto que se muestra al cliente cuando no tiene sesión activa.
pub const MENSAJE_BLOQUEO: &str =
    "Sesión bloqueada.\n\nPaga y pide en administración que inicie tu sesión.";
