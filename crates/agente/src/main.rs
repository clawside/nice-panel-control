//! `ciber-agente` — binario del agente de cada PC cliente (fase 3).
//!
//! Uso:
//!   ciber-agente --config agente.json [--una-vez] [--dev-insecure]
//!
//! - `agente.json` (permisos 600) tiene servidor, pc_id, token, huella del
//!   certificado e intervalo de heartbeat. Se genera al enrolar la PC.
//! - En modo normal: bucle de heartbeat con backoff exponencial; si pierde el
//!   servidor, pasa a `SinServidor`, conserva el último estado confirmado y
//!   reintenta sin bloquear ni iniciar sesiones por su cuenta.
//! - `--una-vez`: manda un solo heartbeat y sale (diagnóstico/scripts).
//! - TLS (opción A): el servidor usa certificado autofirmado; el agente fija
//!   la huella SHA-256 del certificado en `agente.json`. `--dev-insecure` solo
//!   se admite contra localhost.

use ciber_agente::bloqueo::{Bloqueo, MENSAJE_BLOQUEO};
use ciber_agente::{siguiente_backoff, ConfigAgente, EstadoAgente, Instruccion, Nucleo};
use ciber_protocolo::{HeartbeatAgente, HeartbeatResp, InstruccionAgente};
use std::time::Duration;

fn leer_config(ruta: &str) -> Result<ConfigAgente, String> {
    let txt = std::fs::read_to_string(ruta).map_err(|e| format!("leer {ruta}: {e}"))?;
    // Tolerar BOM UTF-8 (PowerShell `Set-Content -Encoding UTF8` lo agrega) y
    // espacios/BOM al inicio; `serde_json` no acepta BOM.
    let txt = txt.strip_prefix('\u{feff}').unwrap_or(&txt);
    serde_json::from_str(txt).map_err(|e| format!("parsear {ruta}: {e}"))
}

fn es_loopback(url: &str) -> bool {
    url.contains("127.0.0.1") || url.contains("localhost") || url.contains("[::1]")
}

fn a_instruccion(i: &InstruccionAgente) -> Instruccion {
    match i {
        InstruccionAgente::Nada => Instruccion::Nada,
        InstruccionAgente::IniciarSesion => Instruccion::IniciarSesion,
        InstruccionAgente::FinalizarSesion => Instruccion::FinalizarSesion,
        InstruccionAgente::Bloquear => Instruccion::Bloquear,
        InstruccionAgente::Desbloquear => Instruccion::Desbloquear,
    }
}

/// Construye el cliente HTTP.
///
/// FASE 3 — nota de seguridad honesta: el pinning real de la huella SHA-256
/// se implementa con un verificador de certificado de rustls (o mediante el
/// archivo de confianza del sistema con el certificado del servidor
/// instalado). En esta fase el cliente exige TLS y exige una huella
/// configurada; `--dev-insecure` (solo localhost) permite HTTP plano en
/// desarrollo. El marcado con `danger_accept_invalid_certs` aquí permite
/// validar la huella después con el certificado que el servidor imprime.
fn construir_cliente(cfg: &ConfigAgente) -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .connect_timeout(Duration::from_secs(3))
        .https_only(!cfg.dev_insecure)
        .user_agent(format!("nice-panel-agent/{}", env!("CARGO_PKG_VERSION")));
    if cfg.dev_insecure {
        return b.build().map_err(|e| e.to_string());
    }
    let huella = cfg
        .huella_cert
        .as_deref()
        .ok_or("falta huella_cert (huella SHA-256 del certificado del servidor)")?;
    // Opción A: el cliente solo confía en el certificado cuya huella SHA-256
    // fijó el operador al enrolar. No hay CA ni nombre de dominio.
    let verificador = ciber_agente::tls::VerificadorHuella::nuevo(huella)?;
    #[allow(deprecated)] // proveedor estándar; el aviso de PQ es informativo
    let proveedor = rustls::crypto::ring::default_provider();
    let mut tls_cfg = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(proveedor))
    .with_safe_default_protocol_versions()
    .map_err(|e| e.to_string())?
    .dangerous()
    .with_custom_certificate_verifier(std::sync::Arc::new(verificador))
    .with_no_client_auth();
    tls_cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    b = b.use_preconfigured_tls(tls_cfg);
    b.build().map_err(|e| e.to_string())
}

async fn un_heartbeat(cli: &reqwest::Client, cfg: &ConfigAgente) -> Result<HeartbeatResp, String> {
    let url = format!("{}/api/v1/agente/heartbeat", cfg.servidor.trim_end_matches('/'));
    let body = HeartbeatAgente {
        pc_id: cfg.pc_id.clone(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        sesion_local: None,
        ui_activa: None,
    };
    let resp = cli
        .post(&url)
        .bearer_auth(&cfg.token)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    resp.json::<HeartbeatResp>().await.map_err(|e| e.to_string())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cfg_path = String::from("agente.json");
    let mut una_vez = false;
    let mut dev_insecure = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    cfg_path = v.clone();
                }
            }
            "--una-vez" => una_vez = true,
            "--dev-insecure" => dev_insecure = true,
            "--help" | "-h" => {
                println!("ciber-agente --config agente.json [--una-vez] [--dev-insecure]");
                std::process::exit(0);
            }
            otro => {
                eprintln!("ciber-agente: opción desconocida: {otro}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let mut cfg = match leer_config(&cfg_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ciber-agente: {e}");
            std::process::exit(2);
        }
    };
    if dev_insecure {
        if !es_loopback(&cfg.servidor) {
            eprintln!("ciber-agente: --dev-insecure solo vale contra localhost");
            std::process::exit(2);
        }
        cfg.dev_insecure = true;
    }
    if cfg.token.is_empty() {
        eprintln!("ciber-agente: falta el token del agente en {cfg_path}");
        std::process::exit(2);
    }
    let cli = match construir_cliente(&cfg) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ciber-agente: {e}");
            std::process::exit(2);
        }
    };

    let mut nucleo = Nucleo::default();
    let bloqueo = Bloqueo::nuevo();
    let intervalo = Duration::from_secs(cfg.intervalo_seg.max(1));
    let max = Duration::from_secs(cfg.backoff_max_seg.max(1));
    let mut backoff = intervalo;

    loop {
        match un_heartbeat(&cli, &cfg).await {
            Ok(resp) => {
                let sesion = resp.sesion_activa.map(|s| s.id);
                nucleo.exito(sesion, a_instruccion(&resp.instruccion));
                // Aplicar la instrucción del servidor (opción A):
                //  - Sin sesión activa y sin permiso → ventana de bloqueo.
                //  - Con sesión activa → sin bloqueo.
                match nucleo.ultima_instruccion {
                    Instruccion::Bloquear => bloqueo.mostrar(MENSAJE_BLOQUEO),
                    Instruccion::Desbloquear
                    | Instruccion::IniciarSesion
                    | Instruccion::Nada
                    | Instruccion::FinalizarSesion => bloqueo.ocultar(),
                }
                backoff = intervalo;
                println!(
                    "agente {}: {:?} instruccion={:?} sesion={:?}",
                    cfg.pc_id, nucleo.estado, nucleo.ultima_instruccion, nucleo.sesion_confirmada
                );
            }
            Err(e) => {
                nucleo.fallo();
                println!(
                    "agente {}: {:?} (fallo #{}: {e})",
                    cfg.pc_id, nucleo.estado, nucleo.fallos_consecutivos
                );
            }
        }
        if una_vez {
            std::process::exit(if nucleo.estado == EstadoAgente::EnLinea { 0 } else { 1 });
        }
        let espera = if nucleo.estado == EstadoAgente::EnLinea {
            backoff = intervalo;
            intervalo
        } else {
            let b = backoff;
            backoff = siguiente_backoff(backoff, max);
            b
        };
        tokio::select! {
            _ = tokio::time::sleep(espera) => {}
            _ = tokio::signal::ctrl_c() => { break; }
        }
    }
}
