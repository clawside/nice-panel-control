//! `ciber-agente` — binario del agente de cada PC cliente (fase 3, servicio
//! nativo de Windows en fase 9).
//!
//! Uso:
//!   ciber-agente --config agente.json [--una-vez] [--dev-insecure]
//!   ciber-agente --service [--config agente.json]
//!
//! - `agente.json` tiene servidor, pc_id, token, huella del certificado,
//!   intervalo de heartbeat y (opcional) `ui_sid` del usuario del puesto.
//! - Modo consola (desarrollo/diagnóstico): bucle de heartbeat con backoff;
//!   aplica el bloqueo en el mismo proceso.
//! - `--service`: corre bajo el SCM de Windows como `NicePanelAgent` (sin
//!   consola visible), escribe logs en `<dir config>\logs\agente.log` y
//!   delega la ventana de bloqueo a `nice-panel-puesto.exe` vía named pipe.
//! - `--una-vez`: manda un solo heartbeat y sale (diagnóstico/scripts).
//! - TLS (opción A): el agente fija la huella SHA-256 del certificado en
//!   `agente.json`. `--dev-insecure` solo se admite contra localhost.

use ciber_agente::bloqueo::{Bloqueo, MENSAJE_BLOQUEO};
use ciber_agente::{
    a_instruccion, construir_cliente, es_loopback, leer_config, siguiente_backoff, un_heartbeat,
    ConfigAgente, EstadoAgente, Instruccion, Nucleo,
};
#[cfg(windows)]
use ciber_agente::RUTA_CONFIG_SERVICIO;
use std::time::Duration;

struct Args {
    cfg_path: Option<String>,
    una_vez: bool,
    dev_insecure: bool,
    service: bool,
}

fn parsear_args() -> Result<Args, i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut a = Args {
        cfg_path: None,
        una_vez: false,
        dev_insecure: false,
        service: false,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    a.cfg_path = Some(v.clone());
                } else {
                    eprintln!("ciber-agente: --config requiere una ruta");
                    return Err(2);
                }
            }
            "--una-vez" => a.una_vez = true,
            "--dev-insecure" => a.dev_insecure = true,
            "--service" => a.service = true,
            "--help" | "-h" => {
                println!(
                    "ciber-agente --config agente.json [--una-vez] [--dev-insecure]\n\
                     ciber-agente --service [--config agente.json]"
                );
                return Err(0);
            }
            otro => {
                eprintln!("ciber-agente: opción desconocida: {otro}");
                return Err(2);
            }
        }
        i += 1;
    }
    Ok(a)
}

fn preparar_config(
    cfg_path: &str,
    dev_insecure_flag: bool,
) -> Result<(ConfigAgente, reqwest::Client), i32> {
    let mut cfg = match leer_config(cfg_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ciber-agente: {e}");
            return Err(2);
        }
    };
    if dev_insecure_flag {
        if !es_loopback(&cfg.servidor) {
            eprintln!("ciber-agente: --dev-insecure solo vale contra localhost");
            return Err(2);
        }
        cfg.dev_insecure = true;
    }
    if cfg.dev_insecure && !es_loopback(&cfg.servidor) {
        eprintln!("ciber-agente: dev_insecure solo vale contra localhost");
        return Err(2);
    }
    if cfg.token.is_empty() {
        eprintln!("ciber-agente: falta el token del agente en {cfg_path}");
        return Err(2);
    }
    let cli = match construir_cliente(&cfg) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ciber-agente: {e}");
            return Err(2);
        }
    };
    Ok((cfg, cli))
}

async fn run_consola(args: Args) -> i32 {
    let cfg_path = args.cfg_path.unwrap_or_else(|| "agente.json".into());
    let (cfg, cli) = match preparar_config(&cfg_path, args.dev_insecure) {
        Ok(x) => x,
        Err(cod) => return cod,
    };
    let mut nucleo = Nucleo::default();
    let bloqueo = Bloqueo::nuevo();
    let intervalo = Duration::from_secs(cfg.intervalo_seg.max(1));
    let max = Duration::from_secs(cfg.backoff_max_seg.max(1));
    let mut backoff = intervalo;

    loop {
        match un_heartbeat(&cli, &cfg, None).await {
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
        if args.una_vez {
            return if nucleo.estado == EstadoAgente::EnLinea {
                0
            } else {
                1
            };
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
    0
}

fn main() {
    let args = match parsear_args() {
        Ok(a) => a,
        Err(cod) => std::process::exit(cod),
    };
    if args.service {
        #[cfg(windows)]
        {
            let cfg_path = args
                .cfg_path
                .unwrap_or_else(|| RUTA_CONFIG_SERVICIO.to_string());
            if let Err(e) = ciber_agente::servicio::despachar(cfg_path) {
                eprintln!("ciber-agente: no se pudo iniciar el servicio: {e}");
                std::process::exit(1);
            }
        }
        #[cfg(not(windows))]
        {
            eprintln!("ciber-agente: --service solo está disponible en Windows");
            std::process::exit(2);
        }
    } else {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(e) => {
                eprintln!("ciber-agente: no se pudo crear runtime: {e}");
                std::process::exit(1);
            }
        };
        let cod = rt.block_on(run_consola(args));
        std::process::exit(cod);
    }
}
