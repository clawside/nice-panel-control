//! `ciber-agente` — agente nativo de cada PC cliente (fase 3).
//!
//! Líneas de diseño (fase 3, sin WebView permanente):
//! - Proceso headless pequeño: heartbeat periódico al servidor LAN, con
//!   reconexión y backoff exponencial.
//! - Identidad: `pc_id` + token propio de agente (emitido por el servidor al
//!   enrolar). El token va en `Authorization: Bearer`.
//! - El agente **reporta** y **obedece**: el servidor decide sesión (iniciar/
//!   finalizar/bloquear/desbloquear). El agente nunca calcula dinero.
//! - Si pierde contacto, mantiene el último estado confirmado y reintenta;
//!   no inicia sesiones por su cuenta ni bloquea indefinidamente.
//! - TLS: fija la huella SHA-256 del certificado del servidor al enrolar
//!   (opción A). Para pruebas locales existe `--dev-insecure` (solo localhost).
//! - El bloqueo de la sesión de usuario de Windows (ventana de espera ligera,
//!   sin interceptar credenciales ni eludir el inicio seguro) se documenta en
//!   `DOCS/AGENTE-WINDOWS.md` y se activa por configuración; en Linux (desarrollo)
//!   el "bloqueo" es un estado lógico que se registra en log.
//!
//! FASE 9: el binario corre como servicio nativo de Windows (`NicePanelAgent`)
//! y la interfaz de bloqueo vive en `nice-panel-puesto.exe` (sesión interactiva
//! del usuario estándar) comunicada por named pipe local autenticado.

pub mod bloqueo;
pub mod tls;

#[cfg(windows)]
pub mod servicio;

use ciber_protocolo::{HeartbeatAgente, HeartbeatResp, InstruccionAgente};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

/// Ruta por defecto de la configuración cuando `ciber-agente` corre como
/// servicio de Windows (si no se pasa `--config`).
pub const RUTA_CONFIG_SERVICIO: &str = r"C:\ProgramData\NicePanel\agente\agente.json";

/// Estado operativo que el agente mantiene localmente.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum EstadoAgente {
    /// Arrancando / sin primer contacto.
    #[default]
    Iniciando,
    /// Conectado: manda heartbeat.
    EnLinea,
    /// Perdió el servidor; conserva el último estado confirmado.
    SinServidor,
    /// Detenido por configuración (p. ej. revocado).
    Detenido,
}

/// Última instrucción confirmada del servidor.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Instruccion {
    #[default]
    Nada,
    IniciarSesion,
    FinalizarSesion,
    Bloquear,
    Desbloquear,
}

/// Configuración local del agente. Se guarda en un archivo de configuración
/// (ruta `--config`), sin secretos en logs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigAgente {
    /// URL base del servidor, p. ej. `https://192.168.1.10:8787`.
    pub servidor: String,
    /// Identificador de la PC (`PC-01`..`PC-04`).
    pub pc_id: String,
    /// Token del agente (secreto; archivo con permisos 600).
    pub token: String,
    /// Huella SHA-256 (hex) del certificado autofirmado del servidor.
    /// `None` solo con `dev_insecure`.
    pub huella_cert: Option<String>,
    /// Intervalo de heartbeat en segundos (def. 10).
    pub intervalo_seg: u64,
    /// Backoff máximo en segundos (def. 60).
    pub backoff_max_seg: u64,
    /// `true` solo para desarrollo en localhost.
    pub dev_insecure: bool,
    /// FASE 9: SID del usuario estándar (p. ej. `S-1-5-21-...`) que puede
    /// conectarse al named pipe de la interfaz de puesto. Lo escribe el
    /// instalador. Si falta, el servicio usa `AU` como fallback.
    #[serde(default)]
    pub ui_sid: Option<String>,
    /// Fase 11: nombre de usuario estándar del puesto (p. ej. "Cyber"). Se usa
    /// para informar al servidor si hay una sesión interactiva de ese usuario.
    #[serde(default)]
    pub ui_usuario: Option<String>,
}

impl Default for ConfigAgente {
    fn default() -> Self {
        ConfigAgente {
            servidor: "https://127.0.0.1:8787".into(),
            pc_id: "PC-01".into(),
            token: String::new(),
            huella_cert: None,
            intervalo_seg: 10,
            backoff_max_seg: 60,
            dev_insecure: false,
            ui_sid: None,
            ui_usuario: None,
        }
    }
}

/// Estado de bloqueo que el servicio desea comunicar a la interfaz de puesto
/// y que la interfaz confirma por el named pipe (fase 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EstadoPuesto {
    Bloqueado,
    Desbloqueado,
}

impl EstadoPuesto {
    pub fn as_str(&self) -> &'static str {
        match self {
            EstadoPuesto::Bloqueado => "bloqueado",
            EstadoPuesto::Desbloqueado => "desbloqueado",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bloqueado" => Some(EstadoPuesto::Bloqueado),
            "desbloqueado" => Some(EstadoPuesto::Desbloqueado),
            _ => None,
        }
    }
}

/// Motivo de la pantalla cuando el puesto está bloqueado (fase 9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotivoPuesto {
    /// Sin sesión iniciada.
    SinSesion,
    /// La sesión acaba de terminar (agradecimiento y vuelta a caja).
    Finalizada,
    /// El servicio no logra hablar con el servidor (reconectando).
    SinConexion,
}

impl MotivoPuesto {
    pub fn as_str(&self) -> &'static str {
        match self {
            MotivoPuesto::SinSesion => "sin_sesion",
            MotivoPuesto::Finalizada => "finalizada",
            MotivoPuesto::SinConexion => "sin_conexion",
        }
    }
}

/// Línea servicio → interfaz de puesto:
/// `{"estado":"bloqueado","motivo":"sin_sesion","conectado":true,"estacion":"PC-01"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MensajeEstado {
    pub estado: EstadoPuesto,
    /// Solo aplica a `bloqueado` (qué pantalla mostrar).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motivo: Option<MotivoPuesto>,
    /// Conexión real con el servidor (último heartbeat).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conectado: Option<bool>,
    /// Nombre público de la estación (p. ej. PC-01).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estacion: Option<String>,
    /// Fase 12: inicio de la sesión activa (segundos UNIX UTC) para el reloj
    /// del puesto; `None` si no hay sesión.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sesion_inicio: Option<i64>,
}

/// Línea interfaz de puesto → servicio: `{"ack":"bloqueado"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MensajeAck {
    pub ack: EstadoPuesto,
}

/// Estado compartido entre el heartbeat del servicio y el hilo del named pipe.
#[derive(Debug, Default)]
pub struct UiEstado {
    /// Hay una interfaz de puesto conectada al pipe.
    pub conectada: bool,
    /// Último estado que el servicio pidió mostrar.
    pub deseado: Option<EstadoPuesto>,
    /// Último estado que la interfaz confirmó con ACK.
    pub confirmado: Option<EstadoPuesto>,
    /// Motivo a mostrar cuando `deseado == Bloqueado`.
    pub motivo: Option<MotivoPuesto>,
    /// Inicio UTC (segundos UNIX) de la sesión activa según el servidor.
    pub sesion_inicio: Option<i64>,
    /// Conexión real con el servidor (según el último heartbeat).
    pub conectado: Option<bool>,
    /// Nombre de la estación para la pantalla.
    pub estacion: Option<String>,
}

/// Calcula el siguiente backoff (duplica, tope `max`, mínimo 1 s).
pub fn siguiente_backoff(actual: Duration, max: Duration) -> Duration {
    let n = actual.max(Duration::from_secs(1)).saturating_mul(2);
    n.min(max)
}

/// Lee `agente.json`, tolerando BOM UTF-8 (PowerShell `Set-Content -Encoding UTF8`).
pub fn leer_config(ruta: &str) -> Result<ConfigAgente, String> {
    let txt = std::fs::read_to_string(ruta).map_err(|e| format!("leer {ruta}: {e}"))?;
    let txt = txt.strip_prefix('\u{feff}').unwrap_or(&txt);
    serde_json::from_str(txt).map_err(|e| format!("parsear {ruta}: {e}"))
}

/// `true` si la URL apunta a loopback (único lugar donde vale `--dev-insecure`).
pub fn es_loopback(url: &str) -> bool {
    url.contains("127.0.0.1") || url.contains("localhost") || url.contains("[::1]")
}

pub fn a_instruccion(i: &InstruccionAgente) -> Instruccion {
    match i {
        InstruccionAgente::Nada => Instruccion::Nada,
        InstruccionAgente::IniciarSesion => Instruccion::IniciarSesion,
        InstruccionAgente::FinalizarSesion => Instruccion::FinalizarSesion,
        InstruccionAgente::Bloquear => Instruccion::Bloquear,
        InstruccionAgente::Desbloquear => Instruccion::Desbloquear,
    }
}

/// Construye el cliente HTTP con TLS y fijado de huella SHA-256 (opción A).
///
/// `--dev-insecure` (solo localhost) permite HTTP plano en desarrollo.
pub fn construir_cliente(cfg: &ConfigAgente) -> Result<reqwest::Client, String> {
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
    let verificador = crate::tls::VerificadorHuella::nuevo(huella)?;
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

/// Manda un heartbeat al servidor (modo consola: `ui_activa`/`sesion_local`
/// no informados).
pub async fn un_heartbeat(
    cli: &reqwest::Client,
    cfg: &ConfigAgente,
    ui_activa: Option<bool>,
) -> Result<HeartbeatResp, String> {
    un_heartbeat_con_estado(cli, cfg, ui_activa, None, None, None).await
}

/// Manda un heartbeat con estado local opcional (`sesion_local` informativo).
pub async fn un_heartbeat_con_estado(
    cli: &reqwest::Client,
    cfg: &ConfigAgente,
    ui_activa: Option<bool>,
    sesion_local: Option<String>,
    usuario_interactivo: Option<bool>,
    interfaz_lista: Option<bool>,
) -> Result<HeartbeatResp, String> {
    let url = format!(
        "{}/api/v1/agente/heartbeat",
        cfg.servidor.trim_end_matches('/')
    );
    let body = HeartbeatAgente {
        pc_id: cfg.pc_id.clone(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        sesion_local,
        ui_activa,
        usuario_interactivo,
        interfaz_lista,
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

/// Añade una línea con fecha UTC a un log de archivo (append, crea directorio).
pub fn log_archivo(ruta: &Path, msg: &str) {
    if let Some(dir) = ruta.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let ts = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(ruta)
    {
        let _ = writeln!(f, "{ts} {msg}");
    }
}

/// Estado interno del agente (testeable sin red).
#[derive(Debug, Default)]
pub struct Nucleo {
    pub estado: EstadoAgente,
    pub ultima_instruccion: Instruccion,
    pub sesion_confirmada: Option<String>,
    pub fallos_consecutivos: u32,
}

impl Nucleo {
    /// Procesa una respuesta exitosa del heartbeat.
    pub fn exito(&mut self, sesion: Option<String>, instruccion: Instruccion) {
        self.estado = EstadoAgente::EnLinea;
        self.fallos_consecutivos = 0;
        self.sesion_confirmada = sesion;
        self.ultima_instruccion = instruccion;
    }

    /// Procesa un fallo de conexión: pasa a SinServidor y conserva el último
    /// estado confirmado (no borra la sesión confirmada ni inventa nada).
    pub fn fallo(&mut self) {
        self.estado = EstadoAgente::SinServidor;
        self.fallos_consecutivos = self.fallos_consecutivos.saturating_add(1);
    }

    /// ¿Se puede iniciar sesión? Solo si estamos en línea (o si el servidor
    /// lo ordena explícitamente tras reconectar). El agente nunca inicia por
    /// su cuenta: solo obedece instrucciones.
    pub fn debe_bloquear(&self) -> bool {
        matches!(
            self.ultima_instruccion,
            Instruccion::IniciarSesion | Instruccion::Bloquear
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_duplica_y_tope() {
        let b1 = siguiente_backoff(Duration::from_secs(0), Duration::from_secs(60));
        assert_eq!(b1, Duration::from_secs(2));
        let b2 = siguiente_backoff(b1, Duration::from_secs(60));
        assert_eq!(b2, Duration::from_secs(4));
        let b3 = siguiente_backoff(Duration::from_secs(40), Duration::from_secs(60));
        assert_eq!(b3, Duration::from_secs(60));
    }

    #[test]
    fn exito_y_fallo_conservan_ultimo_estado() {
        let mut n = Nucleo::default();
        assert_eq!(n.estado, EstadoAgente::Iniciando);
        n.exito(Some("ses-1".into()), Instruccion::IniciarSesion);
        assert_eq!(n.estado, EstadoAgente::EnLinea);
        assert!(n.debe_bloquear());
        n.fallo();
        assert_eq!(n.estado, EstadoAgente::SinServidor);
        assert_eq!(n.sesion_confirmada.as_deref(), Some("ses-1"));
        assert_eq!(n.fallos_consecutivos, 1);
    }

    #[test]
    fn exito_resetea_fallos() {
        let mut n = Nucleo::default();
        n.fallo();
        n.fallo();
        assert_eq!(n.fallos_consecutivos, 2);
        n.exito(None, Instruccion::Desbloquear);
        assert_eq!(n.fallos_consecutivos, 0);
        assert!(!n.debe_bloquear());
    }

    #[test]
    fn config_por_defecto_sin_token() {
        let c = ConfigAgente::default();
        assert!(c.token.is_empty());
        assert_eq!(c.intervalo_seg, 10);
        assert_eq!(c.pc_id, "PC-01");
        assert!(c.ui_sid.is_none());
    }

    #[test]
    fn config_tolera_bom_y_ui_sid_opcional() {
        let dir = std::env::temp_dir().join(format!("np-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("agente.json");
        let txt = format!(
            "\u{feff}{{\"servidor\":\"https://x\",\"pc_id\":\"PC-01\",\"token\":\"t\",\"huella_cert\":null,\"intervalo_seg\":10,\"backoff_max_seg\":60,\"dev_insecure\":false}}"
        );
        std::fs::write(&p, txt).unwrap();
        let c = leer_config(p.to_str().unwrap()).unwrap();
        assert!(c.ui_sid.is_none());
        // Con ui_sid presente se conserva.
        std::fs::write(
            &p,
            "{\"servidor\":\"https://x\",\"pc_id\":\"PC-01\",\"token\":\"t\",\"huella_cert\":null,\"intervalo_seg\":10,\"backoff_max_seg\":60,\"dev_insecure\":false,\"ui_sid\":\"S-1-5-21-1-2-3-1000\"}",
        )
        .unwrap();
        let c = leer_config(p.to_str().unwrap()).unwrap();
        assert_eq!(c.ui_sid.as_deref(), Some("S-1-5-21-1-2-3-1000"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn protocolo_pipe_serializa_y_parsea() {
        let e = MensajeEstado {
            estado: EstadoPuesto::Bloqueado,
            motivo: Some(MotivoPuesto::SinSesion),
            conectado: Some(true),
            estacion: Some("PC-01".into()),
            sesion_inicio: None,
        };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            "{\"estado\":\"bloqueado\",\"motivo\":\"sin_sesion\",\"conectado\":true,\"estacion\":\"PC-01\"}"
        );
        // Compatibilidad: un mensaje antiguo sin campos nuevos sigue parseando.
        let viejo: MensajeEstado = serde_json::from_str("{\"estado\":\"bloqueado\"}").unwrap();
        assert_eq!(viejo.motivo, None);
        assert_eq!(viejo.conectado, None);
        let a: MensajeAck = serde_json::from_str("{\"ack\":\"desbloqueado\"}").unwrap();
        assert_eq!(a.ack, EstadoPuesto::Desbloqueado);
        assert_eq!(EstadoPuesto::parse("bloqueado"), Some(EstadoPuesto::Bloqueado));
        assert_eq!(EstadoPuesto::parse("otro"), None);
    }
}
