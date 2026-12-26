//! Modo servicio nativo de Windows (`NicePanelAgent`) y servidor del named
//! pipe para la interfaz de puesto (fase 9).
//!
//! - `service_dispatcher::start("NicePanelAgent", ...)` registra el servicio
//!   con el SCM. El heartbeat corre en el hilo del servicio con su runtime
//!   Tokio; nunca muestra ventanas (Session 0 no es interactiva).
//! - La ventana de bloqueo vive en `nice-panel-puesto.exe` (sesión del
//!   usuario estándar). El servicio le publica el estado deseado por el pipe
//!   `\\.\pipe\NicePanelAgentPuesto` (ACL limitada con el `ui_sid` de
//!   `agente.json`) y recibe ACKs; el heartbeat reporta `ui_activa` según haya
//!   o no una interfaz conectada.
//! - El pipe se sirve con CreateNamedPipeW en modo PIPE_NOWAIT y sondeo cada
//!   ~100 ms (ConnectNamedPipe / PeekNamedPipe) para poder atender la señal de
//!   parada del SCM sin hilos bloqueados.

use windows_sys::Win32::System::Pipes::DisconnectNamedPipe;
use crate::{log_archivo, un_heartbeat_con_estado, EstadoPuesto, MensajeAck, MensajeEstado, MotivoPuesto};
use crate::{
    a_instruccion, construir_cliente, siguiente_backoff, ConfigAgente, EstadoAgente, Instruccion,
    Nucleo, RUTA_CONFIG_SERVICIO, UiEstado,
};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_dispatcher;
use windows_service::define_windows_service;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PeekNamedPipe, PIPE_NOWAIT, PIPE_READMODE_BYTE,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
};

/// Nombre del named pipe local entre el servicio y la interfaz de puesto.
pub const NOMBRE_PIPE: &str = r"\\.\pipe\NicePanelAgentPuesto";

const NOMBRE_SERVICIO: &str = "NicePanelAgent";

const ERROR_PIPE_CONNECTED: u32 = 535;
/// Fase 11: rechaza clientes remotos aunque el pipe sea local por defecto.
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
/// Tamaño máximo aceptado de una línea JSON de la interfaz (ACK).
const MAX_MENSAJE_PIPE: usize = 1024;

/// SID de usuario local válido y sin caracteres que puedan alterar el SDDL.
fn sid_valido(s: &str) -> bool {
    s.starts_with("S-1-")
        && s.len() <= 128
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}
const ERROR_PIPE_LISTENING: u32 = 536;
const ERROR_NO_DATA: u32 = 232;

static CONFIG_PATH: OnceLock<String> = OnceLock::new();

define_windows_service!(ffi_service_main, service_main);

/// Enlaza con el SCM y despacha el servicio (llamado desde `main` cuando se
/// pasa `--service`).
pub fn despachar(config_path: String) -> Result<(), String> {
    let _ = CONFIG_PATH.set(config_path);
    service_dispatcher::start(NOMBRE_SERVICIO, ffi_service_main)
        .map_err(|e| format!("service_dispatcher::start: {e}"))
}

fn ruta_log_de_config(cfg_path: &str) -> PathBuf {
    Path::new(cfg_path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("logs")
        .join("agente.log")
}

fn log_svc(log: &Path, msg: &str) {
    log_archivo(log, msg);
}

fn service_main(_arguments: Vec<OsString>) {
    let cfg_path = CONFIG_PATH
        .get()
        .cloned()
        .unwrap_or_else(|| RUTA_CONFIG_SERVICIO.to_string());
    let log = ruta_log_de_config(&cfg_path);
    log_svc(&log, "service_main: arranque de NicePanelAgent");
    if let Err(e) = correr(&cfg_path, &log) {
        log_svc(&log, &format!("service_main: terminó con error: {e}"));
    }
}

fn estado_servicio(
    current_state: ServiceState,
    controls_accepted: ServiceControlAccept,
    exit_code: ServiceExitCode,
) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state,
        controls_accepted,
        exit_code,
        checkpoint: 0,
        wait_hint: Duration::from_secs(0),
        process_id: None,
    }
}

fn correr(cfg_path: &str, log: &Path) -> Result<(), String> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_h = Arc::clone(&stop);
    let status_handle = service_control_handler::register(NOMBRE_SERVICIO, move |ev| match ev {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            stop_h.store(true, Ordering::SeqCst);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })
    .map_err(|e| format!("registrar control handler: {e}"))?;

    let fallo = |log: &Path, msg: String| -> Result<(), String> {
        log_svc(log, &msg);
        let _ = status_handle.set_service_status(estado_servicio(
            ServiceState::Stopped,
            ServiceControlAccept::empty(),
            ServiceExitCode::Win32(1),
        ));
        Err(msg)
    };

    let cfg = match crate::leer_config(cfg_path) {
        Ok(c) => c,
        Err(e) => return fallo(log, format!("config: {e}")),
    };
    if cfg.token.is_empty() {
        return fallo(log, "config: falta el token del agente".into());
    }
    if cfg.dev_insecure && !crate::es_loopback(&cfg.servidor) {
        return fallo(
            log,
            "config: dev_insecure solo vale contra localhost".into(),
        );
    }
    // Fase 11: sin SID de la interfaz del puesto no se arranca el pipe (nada
    // de permisos generales «AU» como respaldo).
    let sid_ui = match cfg
        .ui_sid
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && sid_valido(s))
    {
        Some(s) => s.to_string(),
        None => {
            return fallo(
                log,
                "config: ui_sid inválido o ausente (S-1-5-21-…); el servicio no expone el pipe de puesto sin el SID del usuario estándar".into(),
            );
        }
    };
    log_svc(
        log,
        &format!(
            "servicio iniciando: pc_id={} servidor={} ui_sid={} ui_usuario={:?}",
            cfg.pc_id, cfg.servidor, sid_ui, cfg.ui_usuario
        ),
    );

    // Servidor del named pipe en su propio hilo.
    let ui = Arc::new(Mutex::new(UiEstado::default()));
    if let Ok(mut g) = ui.lock() {
        g.estacion = Some(cfg.pc_id.clone());
    }
    let stop_pipe = Arc::clone(&stop);
    let ui_pipe = Arc::clone(&ui);
    let log_pipe = log.to_path_buf();
    let hilo = std::thread::Builder::new()
        .name("nice-panel-pipe".into())
        .spawn(move || hilo_pipe(ui_pipe, stop_pipe, sid_ui, log_pipe))
        .map_err(|e| format!("spawn hilo pipe: {e}"))?;

    status_handle
        .set_service_status(estado_servicio(
            ServiceState::Running,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            ServiceExitCode::Win32(0),
        ))
        .map_err(|e| format!("declarar Running: {e}"))?;
    log_svc(log, "servicio en estado RUNNING");

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("runtime tokio: {e}"))?;

    let resultado = rt.block_on(bucle_heartbeat(cfg, ui, stop, log));
    // Esperar al hilo del pipe (sale en <=100 ms al ver stop).
    let _ = hilo.join();
    let _ = status_handle.set_service_status(estado_servicio(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        ServiceExitCode::Win32(0),
    ));
    log_svc(log, "servicio detenido");
    resultado
}

async fn bucle_heartbeat(
    cfg: ConfigAgente,
    ui: Arc<Mutex<UiEstado>>,
    stop: Arc<AtomicBool>,
    log: &Path,
) -> Result<(), String> {
    let cli = construir_cliente(&cfg)?;
    let mut nucleo = Nucleo::default();
    let intervalo = Duration::from_secs(cfg.intervalo_seg.max(1));
    let max = Duration::from_secs(cfg.backoff_max_seg.max(1));
    let mut backoff = intervalo;
    // Cuánto tiempo se muestra «Tu sesión ha finalizado» antes de volver al
    // mensaje de bienvenida (sin sesión).
    const FINALIZADA_SEG: u64 = 90;
    let mut finalizada_hasta: Option<std::time::Instant> = None;

    loop {
        if stop.load(Ordering::SeqCst) {
            log_svc(log, "bucle heartbeat: señal de parada recibida");
            break;
        }
        let (conectada, confirmado, deseado_ui) = match ui.lock() {
            Ok(g) => (g.conectada, g.confirmado, g.deseado),
            Err(_) => (false, None, None),
        };
        // Fase 11: «interfaz lista» = conectada Y con ACK confirmado del
        // estado deseado. Ella es la que habilita la PC en el servidor.
        let interfaz_lista = conectada && deseado_ui.is_some() && confirmado == deseado_ui;
        let usuario_int = usuario_interactivo(&cfg, conectada);
        let sesion_local = Some(format!(
            "ui={}",
            confirmado.map(|e| e.as_str()).unwrap_or("none")
        ));
        match un_heartbeat_con_estado(
            &cli,
            &cfg,
            Some(interfaz_lista),
            sesion_local,
            Some(usuario_int),
            Some(interfaz_lista),
        )
        .await
        {
            Ok(resp) => {
                let sesion = resp.sesion_activa.as_ref().map(|s| s.id.clone());
                let inicio = resp.sesion_activa.as_ref().map(|s| s.inicio.timestamp());
                let instr = a_instruccion(&resp.instruccion);
                nucleo.exito(sesion, instr);
                // Publicar el estado deseado en el pipe: solo `Bloquear`
                // bloquea; cualquier otra instrucción desbloquea. Si venimos de
                // una sesión activa (antes Desbloqueado), la pantalla muestra
                // «Tu sesión ha finalizado» durante FINALIZADA_SEG.
                let ahora = std::time::Instant::now();
                let previo = ui.lock().ok().and_then(|g| g.deseado);
                let (deseado, motivo) = match instr {
                    Instruccion::Bloquear => {
                        if previo == Some(EstadoPuesto::Desbloqueado) {
                            finalizada_hasta = Some(ahora + Duration::from_secs(FINALIZADA_SEG));
                        }
                        let motivo = match finalizada_hasta {
                            Some(h) if ahora < h => MotivoPuesto::Finalizada,
                            _ => {
                                finalizada_hasta = None;
                                MotivoPuesto::SinSesion
                            }
                        };
                        (EstadoPuesto::Bloqueado, Some(motivo))
                    }
                    _ => {
                        finalizada_hasta = None;
                        (EstadoPuesto::Desbloqueado, None)
                    }
                };
                if let Ok(mut g) = ui.lock() {
                    g.deseado = Some(deseado);
                    g.motivo = motivo;
                    g.conectado = Some(true);
                    g.sesion_inicio = inicio;
                }
                backoff = intervalo;
                log_svc(
                    log,
                    &format!(
                        "heartbeat {}: {:?} instruccion={:?} sesion={:?} ui_activa={} deseado={} confirmado={:?} usuario_int={}",
                        cfg.pc_id,
                        nucleo.estado,
                        nucleo.ultima_instruccion,
                        nucleo.sesion_confirmada,
                        conectada,
                        deseado.as_str(),
                        confirmado,
                        usuario_int
                    ),
                );
            }
            Err(e) => {
                nucleo.fallo();
                // Sin enlace con el servidor: la pantalla de bloqueo (si está
                // bloqueado) pasa a «Estamos restableciendo la conexión».
                if let Ok(mut g) = ui.lock() {
                    g.conectado = Some(false);
                    if g.deseado == Some(EstadoPuesto::Bloqueado) {
                        g.motivo = Some(MotivoPuesto::SinConexion);
                    }
                }
                log_svc(
                    log,
                    &format!(
                        "heartbeat {}: {:?} (fallo #{}: {e})",
                        cfg.pc_id, nucleo.estado, nucleo.fallos_consecutivos
                    ),
                );
            }
        }
        let espera = if nucleo.estado == EstadoAgente::EnLinea {
            backoff = intervalo;
            intervalo
        } else {
            let b = backoff;
            backoff = siguiente_backoff(backoff, max);
            b
        };
        // Espera troceada para atender la parada del SCM rapidamente.
        let mut restante = espera;
        while restante > Duration::ZERO && !stop.load(Ordering::SeqCst) {
            let paso = restante.min(Duration::from_millis(200));
            tokio::time::sleep(paso).await;
            restante = restante.saturating_sub(paso);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Named pipe server (Windows)
// ---------------------------------------------------------------------------

/// Fase 11: ¿hay una sesión interactiva (activa o desconectada) del usuario
/// estándar del puesto? Se consulta la API WTS de Windows.
fn usuario_interactivo(cfg: &ConfigAgente, ui_conectada: bool) -> bool {
    #[cfg(windows)]
    {
        let Some(nombre) = cfg.ui_usuario.as_deref() else {
            return false;
        };
        let nombre = nombre.trim();
        if nombre.is_empty() {
            return false;
        }
        use windows_sys::Win32::System::RemoteDesktop::{
            WTSEnumerateSessionsW, WTSFreeMemory, WTSQuerySessionInformationW, WTSActive,
            WTSDisconnected, WTSSessionInfoEx, WTSUserName, WTS_CURRENT_SERVER_HANDLE,
            WTS_SESSION_INFOW,
        };
        unsafe {
            let mut info: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
            let mut count: u32 = 0;
            if WTSEnumerateSessionsW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &mut info, &mut count) == 0 {
                // Cuenta de servicio con privilegios mínimos: WTS puede no
                // enumerar sesiones. Cae al estado del pipe (cliente del SID
                // autorizado) para no marcar inactivo un puesto con interfaz.
                return ui_conectada;
            }
            let mut encontrado = false;
            // Si el servicio (cuenta virtual) no tiene permiso para leer el
            // nombre de la sesión (WTSQuerySessionInformationW falla), basta
            // con que exista una sesión interactiva activa/desconectada: el
            // named pipe ya está restringido al SID del usuario estándar y
            // sin interfaz conectada el servidor no habilita la PC.
            let mut consulta_fallo = false;
            let mut algun_nombre_leido = false;
            for i in 0..count as usize {
                let ses = &*info.add(i);
                if ses.State != WTSActive && ses.State != WTSDisconnected {
                    continue;
                }
                if ses.SessionId == 0 {
                    continue;
                }
                let mut buf: *mut u16 = std::ptr::null_mut();
                let mut bytes: u32 = 0;
                if WTSQuerySessionInformationW(
                    WTS_CURRENT_SERVER_HANDLE,
                    ses.SessionId,
                    WTSUserName,
                    &mut buf,
                    &mut bytes,
                ) != 0
                    && !buf.is_null()
                {
                    let n = (bytes as usize / 2).saturating_sub(1);
                    let slice = std::slice::from_raw_parts(buf, n);
                    let user = String::from_utf16_lossy(slice);
                    WTSFreeMemory(buf as *mut core::ffi::c_void);
                    if !user.trim().is_empty() {
                        algun_nombre_leido = true;
                    }
                    if user.eq_ignore_ascii_case(nombre) {
                        encontrado = true;
                        break;
                    }
                } else {
                    consulta_fallo = true;
                }
            }
            WTSFreeMemory(info as *mut core::ffi::c_void);
            let _ = WTSSessionInfoEx;
            encontrado || (consulta_fallo && !algun_nombre_leido) || ui_conectada
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (cfg, ui_conectada);
        false
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Seguridad {
    psd: *mut core::ffi::c_void,
}

impl Seguridad {
    fn nuevo(sid_ui: &str) -> Option<Self> {
        let sid = sid_ui.trim();
        if !sid_valido(sid) {
            return None;
        }
        // DACL protegida: solo SYSTEM, Administradores y el SID del usuario
        // estándar del puesto (sin Authenticated Users ni herencia).
        let sddl = format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;{sid})");
        let w = wide(&sddl);
        let mut psd: *mut core::ffi::c_void = std::ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w.as_ptr(),
                SDDL_REVISION_1,
                &mut psd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || psd.is_null() {
            return None;
        }
        Some(Self { psd })
    }

    fn sa(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.psd,
            bInheritHandle: 0,
        }
    }
}

impl Drop for Seguridad {
    fn drop(&mut self) {
        if !self.psd.is_null() {
            unsafe {
                LocalFree(self.psd);
            }
        }
    }
}

fn crear_pipe(sa: Option<&SECURITY_ATTRIBUTES>) -> HANDLE {
    let nombre = wide(NOMBRE_PIPE);
    let sa_ptr = sa
        .map(|s| s as *const SECURITY_ATTRIBUTES)
        .unwrap_or(std::ptr::null());
    unsafe {
        CreateNamedPipeW(
            nombre.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            4096,
            4096,
            0,
            sa_ptr,
        )
    }
}

fn escribir_linea(handle: HANDLE, texto: &str) -> bool {
    let bytes = texto.as_bytes();
    let mut escrito: u32 = 0;
    let ok = unsafe {
        WriteFile(
            handle,
            bytes.as_ptr(),
            bytes.len() as u32,
            &mut escrito,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || escrito as usize != bytes.len() {
        return false;
    }
    unsafe {
        let _ = FlushFileBuffers(handle);
    }
    true
}

fn hilo_pipe(ui: Arc<Mutex<UiEstado>>, stop: Arc<AtomicBool>, sid_ui: String, log: PathBuf) {
    let seguridad = Seguridad::nuevo(&sid_ui);
    if seguridad.is_none() {
        // Fail-safe: sin DACL aplicable NO se crea el pipe (nunca permisos amplios).
        log_svc(
            &log,
            &format!(
                "pipe: no se pudo construir el SDDL/DACL para ui_sid={sid_ui}; el pipe NO se expone"
            ),
        );
        return;
    }
    log_svc(&log, &format!("pipe: escuchando en {NOMBRE_PIPE} (ui_sid={sid_ui}, solo local)"));
    let seguridad = seguridad.unwrap();

    while !stop.load(Ordering::SeqCst) {
        let sa = seguridad.sa();
        let handle = crear_pipe(Some(&sa));
        if handle.is_null() {
            log_svc(
                &log,
                &format!(
                    "pipe: CreateNamedPipeW falló (err={})",
                    unsafe { GetLastError() }
                ),
            );
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }

        // Polling de conexión (PIPE_NOWAIT + ConnectNamedPipe cada ~100 ms).
        let mut conectado = false;
        while !stop.load(Ordering::SeqCst) {
            let ok = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) };
            if ok != 0 {
                conectado = true;
                break;
            }
            let err = unsafe { GetLastError() };
            if err == ERROR_PIPE_CONNECTED {
                conectado = true;
                break;
            }
            if err == ERROR_NO_DATA {
                // Un cliente conectó y cerró antes de que lo atendiéramos.
                break;
            }
            if err != ERROR_PIPE_LISTENING {
                log_svc(&log, &format!("pipe: ConnectNamedPipe err={err}"));
                std::thread::sleep(Duration::from_millis(200));
            } else {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if !conectado {
            unsafe {
                CloseHandle(handle);
            }
            continue;
        }

        if let Ok(mut g) = ui.lock() {
            g.conectada = true;
            g.confirmado = None;
        }
        log_svc(&log, "pipe: interfaz de puesto conectada");

        let mut ultimo_linea = String::new();
        let mut recibido: Vec<u8> = Vec::new();

        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            // a) Enviar el estado completo cuando cambie o al conectar.
            let candidato = match ui.lock() {
                Ok(g) => g.deseado.map(|d| MensajeEstado {
                    estado: d,
                    motivo: if d == EstadoPuesto::Bloqueado { g.motivo } else { None },
                    conectado: g.conectado,
                    estacion: g.estacion.clone(),
                    sesion_inicio: g.sesion_inicio,
                }),
                Err(_) => None,
            };
            if let Some(m) = candidato {
                let linea = format!(
                    "{}\n",
                    serde_json::to_string(&m)
                        .unwrap_or_else(|_| "{\"estado\":\"bloqueado\"}".into())
                );
                if linea != ultimo_linea {
                    if escribir_linea(handle, &linea) {
                        ultimo_linea = linea;
                        log_svc(
                            &log,
                            &format!(
                                "pipe: estado enviado: {} motivo={:?} conectado={:?}",
                                m.estado.as_str(),
                                m.motivo,
                                m.conectado
                            ),
                        );
                    } else {
                        let err = unsafe { GetLastError() };
                        log_svc(&log, &format!("pipe: WriteFile falló (err={err}); desconectando"));
                        break;
                    }
                }
            }

            // b) Leer ACKs disponibles sin bloquear.
            let mut avail: u32 = 0;
            let pok = unsafe {
                PeekNamedPipe(
                    handle,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut avail,
                    std::ptr::null_mut(),
                )
            };
            if pok == 0 {
                let err = unsafe { GetLastError() };
                log_svc(
                    &log,
                    &format!("pipe: cliente desconectado (peek err={err})"),
                );
                break;
            }
            if avail > 0 {
                let mut buf = [0u8; 512];
                let mut leidos: u32 = 0;
                let n = avail.min(buf.len() as u32);
                let rok = unsafe {
                    ReadFile(
                        handle,
                        buf.as_mut_ptr(),
                        n,
                        &mut leidos,
                        std::ptr::null_mut(),
                    )
                };
                if rok == 0 {
                    let err = unsafe { GetLastError() };
                    log_svc(
                        &log,
                        &format!("pipe: ReadFile falló (err={err}); desconectando"),
                    );
                    break;
                }
                if leidos == 0 {
                    log_svc(&log, "pipe: EOF del cliente; desconectando");
                    break;
                }
                recibido.extend_from_slice(&buf[..leidos as usize]);
                while let Some(pos) = recibido.iter().position(|b| *b == b'\n') {
                    let mut linea: Vec<u8> = recibido.drain(..=pos).collect();
                    if linea.last() == Some(&b'\n') {
                        linea.pop();
                    }
                    let texto = String::from_utf8_lossy(&linea).trim().to_string();
                    if texto.is_empty() {
                        continue;
                    }
                    match serde_json::from_str::<MensajeAck>(&texto) {
                        Ok(ack) => {
                            // Fase 11: solo vale el ACK del estado DESEADO actual
                            // (no confirmaciones viejas ni estados inventados).
                            let deseado = match ui.lock() {
                                Ok(g) => g.deseado,
                                Err(_) => None,
                            };
                            if deseado == Some(ack.ack) {
                                if let Ok(mut g) = ui.lock() {
                                    g.confirmado = Some(ack.ack);
                                }
                                log_svc(
                                    &log,
                                    &format!("pipe: ACK verificado: {}", ack.ack.as_str()),
                                );
                            } else {
                                log_svc(
                                    &log,
                                    &format!(
                                        "pipe: ACK ignorado ({} no coincide con el estado deseado)",
                                        ack.ack.as_str()
                                    ),
                                );
                            }
                        }
                        Err(_) => {
                            log_svc(&log, "pipe: línea JSON inválida (descartada)");
                        }
                    }
                }
                if recibido.len() > MAX_MENSAJE_PIPE {
                    log_svc(
                        &log,
                        &format!(
                            "pipe: mensaje de la interfaz demasiado grande (> {MAX_MENSAJE_PIPE} bytes); desconectando"
                        ),
                    );
                    recibido.clear();
                    unsafe {
                        DisconnectNamedPipe(handle);
                    }
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        // Cliente desconectado: ui_activa=false hasta que reconecte.
        if let Ok(mut g) = ui.lock() {
            g.conectada = false;
            g.confirmado = None;
        }
        unsafe {
            CloseHandle(handle);
        }
        log_svc(&log, "pipe: interfaz de puesto desconectada");
    }
}

