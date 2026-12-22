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

pub mod tls;

use serde::{Deserialize, Serialize};
use std::time::Duration;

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
        }
    }
}

/// Calcula el siguiente backoff (duplica, tope `max`, mínimo 1 s).
pub fn siguiente_backoff(actual: Duration, max: Duration) -> Duration {
    let n = actual.max(Duration::from_secs(1)).saturating_mul(2);
    n.min(max)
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
    }
}
