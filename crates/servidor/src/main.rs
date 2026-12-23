//! `ciber-servidor` — binario del servidor de Nice Panel Control (fase 2).
//!
//! Uso:
//!   ciber-servidor [--db RUTA] [--listen IP:PUERTO] [--tls-cert CERT] [--tls-key KEY]
//!                  [--dev-insecure]  (solo localhost)
//!
//! - Corre en la PC administrativa principal; no requiere abrir el panel.
//! - TLS: certificado autofirmado generado automáticamente si no se pasa uno;
//!   al arrancar imprime la huella SHA-256 que el panel/agente fijan al
//!   enrolarse (opción A).
//! - `--dev-insecure` (HTTP plano) se rechaza si el bind no es loopback.

use ciber_servidor::api::{router, AppState, SERVIDOR_VERSION};
use ciber_servidor::{auth, db};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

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

fn parsear() -> Result<Opts, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
                     --dev-insecure (HTTP plano; solo localhost)"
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

fn main() {
    let opts = match parsear() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("ciber-servidor: {e}");
            std::process::exit(2);
        }
    };
    if opts.dev_insecure && !es_loopback(&opts.listen) {
        eprintln!("ciber-servidor: --dev-insecure solo se permite en localhost (escucha: {})", opts.listen);
        std::process::exit(2);
    }

    // Base de datos + usuario inicial si se pide por entorno (sin credenciales
    // por defecto inseguras: el instalador pasa NICEPANEL_ADMIN_PASSWORD).
    let conn = match db::abrir(&opts.db) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ciber-servidor: no se pudo abrir la base {}: {e}", opts.db.display());
            std::process::exit(1);
        }
    };
    for n in 1..=4 {
        let id = format!("PC-0{n}");
        let _ = db::asegurar_pc(&conn, &id, &id);
    }
    if let Ok(pw) = std::env::var("NICEPANEL_ADMIN_PASSWORD") {
        let usuario = std::env::var("NICEPANEL_ADMIN_USER").unwrap_or_else(|_| "admin".into());
        if let Err(e) = auth::crear_usuario(&conn, &usuario, &pw, "admin") {
            eprintln!("ciber-servidor: no se pudo crear el admin inicial: {e}");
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
                    eprintln!("catalogo: plantilla de ejemplo creada en {}", p.display());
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
                    eprintln!(
                        "catalogo: importados {productos} productos ({errores} filas con problemas) desde {}",
                        p.display()
                    );
                }
                ciber_servidor::catalogo::ResultadoImport::SinCambios { productos, .. } => {
                    eprintln!("catalogo: {productos} productos ya importados");
                }
                ciber_servidor::catalogo::ResultadoImport::Rechazado { motivo, .. } => {
                    eprintln!("catalogo: no se importó ({}): {motivo}", p.display());
                }
            }
        } else {
            eprintln!("catalogo: no existe {} (se puede configurar luego)", p.display());
        }
    }

    let estado = Arc::new(AppState {
        db: Mutex::new(conn),
        reloj: Mutex::new(ciber_servidor::db::RelojSesiones::default()),
        modo_inseguro: opts.dev_insecure,
    });
    let app = router(estado.clone());

    let addr: SocketAddr = match opts.listen.parse() {
        Ok(a) => a,
        Err(_) => {
            eprintln!("ciber-servidor: dirección inválida: {}", opts.listen);
            std::process::exit(2);
        }
    };

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio");

    // Barrido periódico: acredita tiempo de sesiones con latido reciente y
    // marca interrumpidas las que perdieron el latido. Cada 5 s.
    let estado_barrido = estado.clone();
    rt.spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
        loop {
            tick.tick().await;
            let Ok(conn) = estado_barrido.db.lock() else { continue };
            let Ok(mut reloj) = estado_barrido.reloj.lock() else { continue };
            let ahora = chrono::Utc::now();
            let _ = ciber_servidor::db::acreditar_sesiones_vivas(&conn, &mut reloj, ahora, 5);
            let _ = ciber_servidor::db::marcar_interrumpidas_sin_latido(&conn, ahora);
        }
    });

    // Sondeo del catálogo: si el archivo cambió (se reemplazó), lo importa de
    // forma atómica tras validarlo. Si está dañado o bloqueado, conserva el
    // último catálogo válido y lo registra en el log.
    if opts.catalogo_sondeo_seg > 0 {
        let estado_cat = estado.clone();
        let seg = opts.catalogo_sondeo_seg;
        rt.spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(seg.max(1)));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let Ok(conn) = estado_cat.db.lock() else { continue };
                if let Some(r) = ciber_servidor::catalogo::reimportar_si_cambio(&conn) {
                    match &r.resultado {
                        ciber_servidor::catalogo::ResultadoImport::Importado { productos, errores, .. } => {
                            eprintln!("catalogo: archivo cambiado → {productos} productos ({errores} con problemas)");
                        }
                        ciber_servidor::catalogo::ResultadoImport::SinCambios { .. } => {}
                        ciber_servidor::catalogo::ResultadoImport::Rechazado { motivo, .. } => {
                            eprintln!("catalogo: archivo nuevo rechazado: {motivo}");
                        }
                    }
                }
            }
        });
    }

    // rustls en este crate no tiene un único proveedor por defecto: fijar ring.
    #[allow(deprecated)] // proveedor estándar; el aviso de PQ es informativo
    let _ = rustls::crypto::ring::default_provider().install_default();

    rt.block_on(async move {
        if opts.dev_insecure {
            eprintln!("ciber-servidor {SERVIDOR_VERSION} (DESARROLLO, HTTP plano) en http://{addr}");
            let listener = tokio::net::TcpListener::bind(addr).await.expect("bind");
            axum::serve(listener, app).await.expect("serve");
        } else {
            // Certificado: los archivos dados (--tls-cert/--tls-key) o, si no,
            // los persistentes junto a la base (`tls/cert.pem` y `tls/key.pem`).
            // Así la huella NO cambia entre reinicios: el panel y los agentes la
            // fijan una vez y siguen validando.
            let (cert_pem, key_pem) = match (&opts.tls_cert, &opts.tls_key) {
                (Some(c), Some(k)) => (
                    std::fs::read_to_string(c).expect("leer cert"),
                    std::fs::read_to_string(k).expect("leer key"),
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
                            std::fs::read_to_string(&cert_path).expect("leer cert"),
                            std::fs::read_to_string(&key_path).expect("leer key"),
                        )
                    } else {
                        let cert = rcgen::generate_simple_self_signed(vec![
                            "nice-panel.local".to_string(),
                            "localhost".to_string(),
                        ])
                        .expect("rcgen");
                        let (c, k) = (cert.cert.pem(), cert.signing_key.serialize_pem());
                        std::fs::create_dir_all(&dir).expect("crear tls/");
                        std::fs::write(&cert_path, &c).expect("guardar cert");
                        std::fs::write(&key_path, &k).expect("guardar key");
                        eprintln!("certificado TLS nuevo guardado en {}", cert_path.display());
                        (c, k)
                    }
                }
            };
            let huella = huella_sha256(&cert_pem);
            println!("ciber-servidor {SERVIDOR_VERSION} escuchando en https://{addr}");
            println!("huella SHA-256 del certificado (fijar al enrolar): {huella}");
            let cfg = axum_server::tls_rustls::RustlsConfig::from_pem(
                cert_pem.into_bytes(),
                key_pem.into_bytes(),
            )
            .await
            .expect("tls");
            axum_server::bind_rustls(addr, cfg)
                .serve(app.into_make_service())
                .await
                .expect("serve");
        }
    });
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
