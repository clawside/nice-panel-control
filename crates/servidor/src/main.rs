//! `ciber-servidor` — binario del servidor de Nice Panel Control (fase 2).
//!
//! Uso:
//!   ciber-servidor [--db RUTA] [--listen IP:PUERTO] [--tls-cert CERT] [--tls-key KEY]
//!                  [--dev-insecure]  (solo localhost)
//!   ciber-servidor --service ... (servicio nativo de Windows, gestionado por el SCM)
//!
//! - Corre en la PC administrativa principal; no requiere abrir el panel.
//! - TLS: certificado autofirmado generado automáticamente si no se pasa uno;
//!   al arrancar imprime la huella SHA-256 que el panel/agente fijan al
//!   enrolarse (opción A).
//! - `--dev-insecure` (HTTP plano) se rechaza si el bind no es loopback.
//! - En modo servicio (`--service`), los registros van a
//!   `<carpeta padre de la BD>/logs/servidor.log` y el apagado hace
//!   `PRAGMA wal_checkpoint(TRUNCATE)` antes de cerrar la base.

use ciber_servidor::api::{router, AppState, SERVIDOR_VERSION};
use ciber_servidor::{auth, db};
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Indica si el proceso corre como servicio de Windows (afecta el log a archivo).
static MODO_SERVICIO: AtomicBool = AtomicBool::new(false);
/// Canal de un solo uso para avisar al arranque del SCM que el listener ya escucha.
static LISTO_TX: Mutex<Option<tokio::sync::oneshot::Sender<()>>> = Mutex::new(None);

fn modo_servicio() -> bool {
    MODO_SERVICIO.load(Ordering::SeqCst)
}

/// Señala que el listener ya está enlazado (solo tiene efecto en modo servicio).
fn marcar_listo() {
    if let Ok(mut g) = LISTO_TX.lock() {
        if let Some(tx) = g.take() {
            let _ = tx.send(());
        }
    }
}

/// Carpeta de logs del servicio: hermana de la carpeta `data` que contiene la BD.
/// Ej.: `C:\ProgramData\NicePanel\data\nice-panel.db` -> `C:\ProgramData\NicePanel\logs`.
fn carpeta_logs(db: &Path) -> PathBuf {
    let dir = db
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if dir.file_name().and_then(|s| s.to_str()) == Some("data") {
        if let Some(padre) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
            return padre.join("logs");
        }
    }
    dir.join("logs")
}

/// Registro de eventos: consola siempre (println/eprintln) y, en modo servicio,
/// también archivo `<logs>/servidor.log` en anexo con fecha UTC.
struct Registro {
    archivo: Option<std::fs::File>,
}

impl Registro {
    fn nuevo(db: &Path) -> Self {
        if !modo_servicio() {
            return Self { archivo: None };
        }
        let dir = carpeta_logs(db);
        let _ = std::fs::create_dir_all(&dir);
        let archivo = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("servidor.log"))
            .ok();
        Self { archivo }
    }

    fn escribir_archivo(&mut self, nivel: &str, msg: &str) {
        if let Some(f) = self.archivo.as_mut() {
            let ts = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
            let _ = writeln!(f, "[{ts}] {nivel} {msg}");
            let _ = f.flush();
        }
    }

    fn info(&mut self, msg: &str) {
        println!("{msg}");
        self.escribir_archivo("INFO", msg);
    }

    fn aviso(&mut self, msg: &str) {
        eprintln!("{msg}");
        self.escribir_archivo("WARN", msg);
    }

    fn error(&mut self, msg: &str) {
        eprintln!("{msg}");
        self.escribir_archivo("ERROR", msg);
    }
}

struct Opts {
    db: PathBuf,
    listen: String,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
    dev_insecure: bool,
    /// Ruta del `catalogo.xlsx` (opcional; por defecto junto a la BD).
    catalogo: Option<PathBuf>,
    /// Intervalo del sondeo de cambios del catálogo (segundos; 0 = apagado).
    catalogo_sondeo_seg: u64,
}

/// Parseo síncrono de los argumentos (sin `--service`, que ya se consumió).
fn parsear(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        db: PathBuf::from("nice-panel.db"),
        listen: "0.0.0.0:8787".into(),
        tls_cert: None,
        tls_key: None,
        dev_insecure: false,
        catalogo: None,
        catalogo_sondeo_seg: 10,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--service" => {}
            "--db" => {
                i += 1;
                o.db = PathBuf::from(args.get(i).ok_or("falta valor para --db")?);
            }
            "--listen" => {
                i += 1;
                o.listen = args.get(i).ok_or("falta valor para --listen")?.clone();
            }
            "--tls-cert" => {
                i += 1;
                o.tls_cert = Some(PathBuf::from(args.get(i).ok_or("falta valor para --tls-cert")?));
            }
            "--tls-key" => {
                i += 1;
                o.tls_key = Some(PathBuf::from(args.get(i).ok_or("falta valor para --tls-key")?));
            }
            "--dev-insecure" => o.dev_insecure = true,
            "--catalogo" => {
                i += 1;
                o.catalogo = Some(PathBuf::from(args.get(i).ok_or("falta valor para --catalogo")?));
            }
            "--catalogo-sondeo-seg" => {
                i += 1;
                o.catalogo_sondeo_seg = args
                    .get(i)
                    .ok_or("falta valor para --catalogo-sondeo-seg")?
                    .parse()
                    .map_err(|_| "valor inválido para --catalogo-sondeo-seg".to_string())?;
            }
            "--help" | "-h" => {
                println!(
                    "ciber-servidor {SERVIDOR_VERSION}\n\
                     --db RUTA (por defecto nice-panel.db)\n\
                     --listen IP:PUERTO (por defecto 0.0.0.0:8787)\n\
                     --tls-cert / --tls-key (por defecto autofirmado)\n\
                     --catalogo RUTA (catalogo.xlsx; por defecto junto a la BD)\n\
                     --catalogo-sondeo-seg N (cada cuántos segundos revisar el archivo)\n\
                     --dev-insecure (HTTP plano; solo localhost)\n\
                     --service (uso interno del SCM de Windows)"
                );
                std::process::exit(0);
            }
            otro => return Err(format!("opción desconocida: {otro}")),
        }
        i += 1;
    }
    Ok(o)
}

fn es_loopback(addr: &str) -> bool {
    let host = addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(addr);
    host == "127.0.0.1" || host == "localhost" || host == "[::1]" || host == "::1"
}

/// Espera hasta que el canal de apagado pase a `true` (o se cierre).
async fn esperar_apagado(mut rx: tokio::sync::watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    loop {
        if rx.changed().await.is_err() {
            return;
        }
        if *rx.borrow() {
            return;
        }
    }
}

/// Ejecuta el servidor completo y, al terminar (apagado ordenado o error),
/// detiene las tareas periódicas, hace checkpoint WAL y suelta la BD.
async fn correr(opts: Opts, shutdown: tokio::sync::watch::Receiver<bool>) -> Result<(), String> {
    let mut log = Registro::nuevo(&opts.db);
    log.info(&format!(
        "arranque: ciber-servidor {SERVIDOR_VERSION} (PID {}) base={}",
        std::process::id(),
        opts.db.display()
    ));

    let addr: SocketAddr = match opts.listen.parse() {
        Ok(a) => a,
        Err(_) => {
            let m = format!("ciber-servidor: dirección inválida: {}", opts.listen);
            log.error(&m);
            return Err(m);
        }
    };

    // Base de datos + usuario inicial si se pide por entorno (sin credenciales
    // por defecto inseguras: el instalador pasa NICEPANEL_ADMIN_PASSWORD).
    let conn = match db::abrir(&opts.db) {
        Ok(c) => c,
        Err(e) => {
            let m = format!(
                "ciber-servidor: no se pudo abrir la base {}: {e}",
                opts.db.display()
            );
            log.error(&m);
            return Err(m);
        }
    };
    for n in 1..=4 {
        let id = format!("PC-0{n}");
        let _ = db::asegurar_pc(&conn, &id, &id);
    }
    if let Ok(pw) = std::env::var("NICEPANEL_ADMIN_PASSWORD") {
        let usuario = std::env::var("NICEPANEL_ADMIN_USER").unwrap_or_else(|_| "admin".into());
        if let Err(e) = auth::crear_usuario(&conn, &usuario, &pw, "admin") {
            log.aviso(&format!("ciber-servidor: no se pudo crear el admin inicial: {e}"));
        }
    }

    // Catálogo (fase 7): ruta configurada por --catalogo (se guarda en config)
    // y plantilla de ejemplo junto a la BD si no existe ni hay ninguno.
    if let Some(ruta_cat) = &opts.catalogo {
        let r = ruta_cat.display().to_string();
        let _ = conn.execute(
            "INSERT INTO config (clave, valor) VALUES ('catalogo.ruta', ?1)
             ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
            rusqlite::params![r],
        );
    }
    let ruta_cat_ef = ciber_servidor::catalogo::ruta_efectiva(&conn);
    if let Some(p) = &ruta_cat_ef {
        if !p.exists() {
            if let Ok(bytes) = ciber_servidor::catalogo::generar_plantilla() {
                if std::fs::write(p, bytes).is_ok() {
                    log.aviso(&format!("catalogo: plantilla de ejemplo creada en {}", p.display()));
                }
            }
        }
    }
    // Primera importación si hay archivo (no fatal si falla).
    if let Some(p) = &ruta_cat_ef {
        if p.exists() {
            let r = ciber_servidor::catalogo::actualizar_catalogo(&conn, Some(p), None, "servidor", true);
            match &r.resultado {
                ciber_servidor::catalogo::ResultadoImport::Importado { productos, errores, .. } => {
                    log.aviso(&format!(
                        "catalogo: importados {productos} productos ({errores} filas con problemas) desde {}",
                        p.display()
                    ));
                }
                ciber_servidor::catalogo::ResultadoImport::SinCambios { productos, .. } => {
                    log.aviso(&format!("catalogo: {productos} productos ya importados"));
                }
                ciber_servidor::catalogo::ResultadoImport::Rechazado { motivo, .. } => {
                    log.aviso(&format!(
                        "catalogo: no se importó ({}): {motivo}",
                        p.display()
                    ));
                }
            }
        } else {
            log.aviso(&format!(
                "catalogo: no existe {} (se puede configurar luego)",
                p.display()
            ));
        }
    }

    let estado = Arc::new(AppState {
        db: Mutex::new(conn),
        reloj: Mutex::new(ciber_servidor::db::RelojSesiones::default()),
        modo_inseguro: opts.dev_insecure,
        limite: Mutex::new(ciber_servidor::limite::Limitador::nuevo()),
    });
    let app = router(estado.clone());

    // Barrido periódico: acredita tiempo de sesiones con latido reciente y
    // marca interrumpidas las que perdieron el latido. Cada 5 s.
    let mut tareas: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    let estado_barrido = estado.clone();
    tareas.push(tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tick.tick().await;
            let Ok(conn) = estado_barrido.db.lock() else { continue };
            let Ok(mut reloj) = estado_barrido.reloj.lock() else { continue };
            let ahora = chrono::Utc::now();
            let _ = ciber_servidor::db::acreditar_sesiones_vivas(&conn, &mut reloj, ahora, 5);
            let _ = ciber_servidor::db::marcar_interrumpidas_sin_latido(&conn, ahora);
        }
    }));

    // Sondeo del catálogo: si el archivo cambió (se reemplazó), lo importa de
    // forma atómica tras validarlo. Si está dañado o bloqueado, conserva el
    // último catálogo válido y lo registra en el log.
    if opts.catalogo_sondeo_seg > 0 {
        let estado_cat = estado.clone();
        let seg = opts.catalogo_sondeo_seg;
        let mut log_cat = Registro::nuevo(&opts.db);
        tareas.push(tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(seg.max(1)));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let Ok(conn) = estado_cat.db.lock() else { continue };
                if let Some(r) = ciber_servidor::catalogo::reimportar_si_cambio(&conn) {
                    match &r.resultado {
                        ciber_servidor::catalogo::ResultadoImport::Importado { productos, errores, .. } => {
                            log_cat.aviso(&format!(
                                "catalogo: archivo cambiado → {productos} productos ({errores} con problemas)"
                            ));
                        }
                        ciber_servidor::catalogo::ResultadoImport::SinCambios { .. } => {}
                        ciber_servidor::catalogo::ResultadoImport::Rechazado { motivo, .. } => {
                            log_cat.aviso(&format!("catalogo: archivo nuevo rechazado: {motivo}"));
                        }
                    }
                }
            }
        }));
    }

    // rustls en este crate no tiene un único proveedor por defecto: fijar ring.
    #[allow(deprecated)] // proveedor estándar; el aviso de PQ es informativo
    let _ = rustls::crypto::ring::default_provider().install_default();

    let resultado = ejecutar_servidor(&mut log, &opts, addr, app, shutdown).await;

    // Apagado ordenado: cancelar tareas periódicas y hacer checkpoint WAL.
    for t in &tareas {
        t.abort();
    }
    for t in tareas {
        let _ = t.await;
    }
    {
        if let Ok(conn) = estado.db.lock() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }
    drop(estado);
    log.info("apagado ordenado: checkpoint WAL (TRUNCATE) y base cerrada");
    resultado
}

/// Levanta el listener (HTTP de desarrollo o TLS) con apagado ordenado y
/// avisa `marcar_listo()` cuando el socket ya está enlazado.
async fn ejecutar_servidor(
    log: &mut Registro,
    opts: &Opts,
    addr: SocketAddr,
    app: axum::Router,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> Result<(), String> {
    if opts.dev_insecure {
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|e| format!("no se pudo enlazar http://{addr}: {e}"))?;
        log.info(&format!(
            "ciber-servidor {SERVIDOR_VERSION} (DESARROLLO, HTTP plano) en http://{addr}"
        ));
        marcar_listo();
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
            .with_graceful_shutdown(esperar_apagado(shutdown))
            .await
            .map_err(|e| format!("servidor HTTP: {e}"))?;
        return Ok(());
    }

    // Certificado: los archivos dados (--tls-cert/--tls-key) o, si no,
    // los persistentes junto a la base (`tls/cert.pem` y `tls/key.pem`).
    // Así la huella NO cambia entre reinicios: el panel y los agentes la
    // fijan una vez y siguen validando.
    let (cert_pem, key_pem) = match (&opts.tls_cert, &opts.tls_key) {
        (Some(c), Some(k)) => (
            std::fs::read_to_string(c)
                .map_err(|e| format!("no se pudo leer el certificado {}: {e}", c.display()))?,
            std::fs::read_to_string(k)
                .map_err(|e| format!("no se pudo leer la clave {}: {e}", k.display()))?,
        ),
        _ => {
            let dir = opts
                .db
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."))
                .join("tls");
            let cert_path = dir.join("cert.pem");
            let key_path = dir.join("key.pem");
            if cert_path.is_file() && key_path.is_file() {
                (
                    std::fs::read_to_string(&cert_path)
                        .map_err(|e| format!("no se pudo leer {}: {e}", cert_path.display()))?,
                    std::fs::read_to_string(&key_path)
                        .map_err(|e| format!("no se pudo leer {}: {e}", key_path.display()))?,
                )
            } else {
                let cert = rcgen::generate_simple_self_signed(vec![
                    "nice-panel.local".to_string(),
                    "localhost".to_string(),
                ])
                .map_err(|e| format!("no se pudo generar el certificado TLS: {e}"))?;
                let (c, k) = (cert.cert.pem(), cert.signing_key.serialize_pem());
                std::fs::create_dir_all(&dir)
                    .map_err(|e| format!("no se pudo crear {}: {e}", dir.display()))?;
                std::fs::write(&cert_path, &c)
                    .map_err(|e| format!("no se pudo guardar {}: {e}", cert_path.display()))?;
                std::fs::write(&key_path, &k)
                    .map_err(|e| format!("no se pudo guardar {}: {e}", key_path.display()))?;
                log.aviso(&format!(
                    "certificado TLS nuevo guardado en {}",
                    cert_path.display()
                ));
                (c, k)
            }
        }
    };
    let huella = huella_sha256(&cert_pem);
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem(
        cert_pem.into_bytes(),
        key_pem.into_bytes(),
    )
    .await
    .map_err(|e| format!("config TLS inválida: {e}"))?;

    let std_listener = std::net::TcpListener::bind(addr)
        .map_err(|e| format!("no se pudo enlazar https://{addr}: {e}"))?;
    std_listener
        .set_nonblocking(true)
        .map_err(|e| format!("listener no bloqueante: {e}"))?;

    log.info(&format!(
        "ciber-servidor {SERVIDOR_VERSION} escuchando en https://{addr}"
    ));
    log.info(&format!(
        "huella SHA-256 del certificado (fijar al enrolar): {huella}"
    ));

    let handle = axum_server::Handle::new();
    let handle_parada = handle.clone();
    tokio::spawn(async move {
        esperar_apagado(shutdown).await;
        handle_parada.graceful_shutdown(Some(Duration::from_secs(10)));
    });
    let servidor = axum_server::tls_rustls::from_tcp_rustls(std_listener, tls)
        .map_err(|e| format!("servidor TLS: {e}"))?;
    marcar_listo();
    servidor
        .handle(handle)
        .serve(app.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .await
        .map_err(|e| format!("servidor TLS: {e}"))?;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--service") {
        MODO_SERVICIO.store(true, Ordering::SeqCst);
        iniciar_modo_servicio();
    }

    let opts = match parsear(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("ciber-servidor: {e}");
            std::process::exit(2);
        }
    };
    if opts.dev_insecure && !es_loopback(&opts.listen) {
        eprintln!(
            "ciber-servidor: --dev-insecure solo se permite en localhost (escucha: {})",
            opts.listen
        );
        std::process::exit(2);
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio");
    let (tx_apagado, rx_apagado) = tokio::sync::watch::channel(false);
    rt.spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            let _ = tx_apagado.send(true);
        }
    });
    if let Err(e) = rt.block_on(correr(opts, rx_apagado)) {
        eprintln!("ciber-servidor: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn iniciar_modo_servicio() -> ! {
    eprintln!("ciber-servidor: --service solo está disponible en Windows");
    std::process::exit(2);
}

// ---------------------------------------------------------------------------
// Servicio nativo de Windows (SCM)
// ---------------------------------------------------------------------------

#[cfg(windows)]
windows_service::define_windows_service!(ffi_service_main, servicio_main);

#[cfg(windows)]
fn servicio_main(_arguments: Vec<std::ffi::OsString>) {
    if let Err(e) = servicio::correr_servicio() {
        eprintln!("ciber-servidor: error del servicio: {e}");
    }
}

#[cfg(windows)]
fn iniciar_modo_servicio() -> ! {
    servicio::iniciar()
}

#[cfg(windows)]
mod servicio {
    use super::*;
    use windows_service::service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::service_dispatcher;

    pub fn iniciar() -> ! {
        if let Err(e) = service_dispatcher::start("NicePanelServer", crate::ffi_service_main) {
            eprintln!("ciber-servidor: no se pudo iniciar el despachador del servicio: {e}");
            std::process::exit(1);
        }
        std::process::exit(0);
    }

    fn estado(
        current_state: ServiceState,
        controls_accepted: ServiceControlAccept,
        exit_code: ServiceExitCode,
        checkpoint: u32,
        wait_hint: Duration,
    ) -> ServiceStatus {
        ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state,
            controls_accepted,
            exit_code,
            checkpoint,
            wait_hint,
            process_id: None,
        }
    }

    fn status_stop_pending() -> ServiceStatus {
        estado(
            ServiceState::StopPending,
            ServiceControlAccept::empty(),
            ServiceExitCode::NO_ERROR,
            1,
            Duration::from_secs(30),
        )
    }

    fn status_running() -> ServiceStatus {
        estado(
            ServiceState::Running,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            ServiceExitCode::NO_ERROR,
            0,
            Duration::default(),
        )
    }

    pub fn correr_servicio() -> Result<(), String> {
        let args: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| a != "--service")
            .collect();

        let (tx_apagado, rx_apagado) = tokio::sync::watch::channel(false);

        // El handler necesita el handle de estado para reportar StopPending;
        // se comparte mediante un Arc rellenado justo tras registrar.
        let handle_slot: Arc<Mutex<Option<Arc<service_control_handler::ServiceStatusHandle>>>> =
            Arc::new(Mutex::new(None));
        let slot_handler = handle_slot.clone();
        let tx_handler = tx_apagado.clone();
        let event_handler = move |control: ServiceControl| -> ServiceControlHandlerResult {
            match control {
                ServiceControl::Stop | ServiceControl::Shutdown => {
                    if let Ok(g) = slot_handler.lock() {
                        if let Some(h) = g.as_ref() {
                            let _ = h.set_service_status(status_stop_pending());
                        }
                    }
                    let _ = tx_handler.send(true);
                    ServiceControlHandlerResult::NoError
                }
                ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
                _ => ServiceControlHandlerResult::NotImplemented,
            }
        };
        let status_handle = Arc::new(
            service_control_handler::register("NicePanelServer", event_handler)
                .map_err(|e| format!("registrar control handler: {e}"))?,
        );
        if let Ok(mut g) = handle_slot.lock() {
            *g = Some(status_handle.clone());
        }

        status_handle
            .set_service_status(estado(
                ServiceState::StartPending,
                ServiceControlAccept::empty(),
                ServiceExitCode::NO_ERROR,
                1,
                Duration::from_secs(30),
            ))
            .map_err(|e| format!("reportar StartPending: {e}"))?;

        let opts = match parsear(&args) {
            Ok(o) => o,
            Err(e) => {
                let _ = status_handle.set_service_status(estado(
                    ServiceState::Stopped,
                    ServiceControlAccept::empty(),
                    ServiceExitCode::Win32(1),
                    0,
                    Duration::default(),
                ));
                return Err(format!("argumentos inválidos: {e}"));
            }
        };
        if opts.dev_insecure && !es_loopback(&opts.listen) {
            let _ = status_handle.set_service_status(estado(
                ServiceState::Stopped,
                ServiceControlAccept::empty(),
                ServiceExitCode::Win32(1),
                0,
                Duration::default(),
            ));
            return Err(format!(
                "--dev-insecure solo se permite en localhost (escucha: {})",
                opts.listen
            ));
        }

        let (tx_listo, mut rx_listo) = tokio::sync::oneshot::channel::<()>();
        if let Ok(mut g) = LISTO_TX.lock() {
            *g = Some(tx_listo);
        }

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("runtime tokio: {e}"))?;

        let status_async = status_handle.clone();
        let resultado: Result<(), String> = rt.block_on(async move {
            let mut tarea = tokio::spawn(correr(opts, rx_apagado));
            tokio::select! {
                r = &mut tarea => match r {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(e)) => Err(e),
                    Err(je) => Err(format!("tarea principal: {je}")),
                },
                listo = &mut rx_listo => {
                    if listo.is_ok() {
                        let _ = status_async.set_service_status(status_running());
                    }
                    match tarea.await {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(e)) => Err(e),
                        Err(je) => Err(format!("tarea principal: {je}")),
                    }
                }
            }
        });

        let exit_code = match &resultado {
            Ok(()) => ServiceExitCode::NO_ERROR,
            Err(_) => ServiceExitCode::Win32(1),
        };
        let _ = status_handle.set_service_status(estado(
            ServiceState::Stopped,
            ServiceControlAccept::empty(),
            exit_code,
            0,
            Duration::default(),
        ));
        resultado
    }
}

/// SHA-256 del certificado DER (lo que el cliente compara al fijar la huella).
fn huella_sha256(cert_pem: &str) -> String {
    use sha2::{Digest, Sha256};
    let b64: String = cert_pem
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .collect::<Vec<_>>()
        .join("");
    let der = base64_decode(&b64).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(&der);
    format!("{:x}", h.finalize())
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u32;
    for c in s.bytes() {
        if c == b'=' || c == b'\n' || c == b'\r' {
            continue;
        }
        let v = T.iter().position(|&x| x == c)? as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}
