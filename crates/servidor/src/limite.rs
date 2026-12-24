//! Limitador en memoria de intentos de autenticación y de endpoints públicos
//! (Fase 11).
//!
//! Límites (ventana deslizante de 15 minutos):
//! - 5 fallos por cuenta (`usuario`).
//! - 10 fallos por IP.
//! - 50 fallos globales.
//! - Endpoints públicos de enrolamiento: 30 peticiones por IP y 300 globales.
//!
//! No guarda contraseñas ni datos personales: solo claves de usuario/IP con
//! marcas de tiempo monotónicas en memoria del proceso.

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const MAX_FALLOS_USUARIO: usize = 5;
pub const MAX_FALLOS_IP: usize = 10;
pub const MAX_FALLOS_GLOBAL: usize = 50;
pub const VENTANA: Duration = Duration::from_secs(15 * 60);
pub const MAX_PUBLICO_IP: usize = 30;
pub const MAX_PUBLICO_GLOBAL: usize = 300;

#[derive(Default)]
pub struct Limitador {
    fallos_usuario: HashMap<String, Vec<Instant>>,
    fallos_ip: HashMap<String, Vec<Instant>>,
    fallos_global: Vec<Instant>,
    publico_ip: HashMap<String, Vec<Instant>>,
    publico_global: Vec<Instant>,
}

fn podar(v: &mut Vec<Instant>, ahora: Instant) {
    v.retain(|t| ahora.saturating_duration_since(*t) < VENTANA);
}

fn espera(v: &[Instant], ahora: Instant) -> u64 {
    v.first()
        .map(|t| {
            let pas = ahora.saturating_duration_since(*t);
            VENTANA.saturating_sub(pas).as_secs().max(1)
        })
        .unwrap_or(1)
}

impl Limitador {
    pub fn nuevo() -> Self {
        Self::default()
    }

    /// ¿Se permite intentar login ahora? `Err(segundos)` si está limitado.
    pub fn permitir_login(&mut self, usuario: &str, ip: &str, ahora: Instant) -> Result<(), u64> {
        self.limpiar(ahora);
        if self.fallos_global.len() >= MAX_FALLOS_GLOBAL {
            return Err(espera(&self.fallos_global, ahora));
        }
        if let Some(v) = self.fallos_usuario.get(usuario) {
            if v.len() >= MAX_FALLOS_USUARIO {
                return Err(espera(v, ahora));
            }
        }
        if let Some(v) = self.fallos_ip.get(ip) {
            if v.len() >= MAX_FALLOS_IP {
                return Err(espera(v, ahora));
            }
        }
        Ok(())
    }

    /// Registra un login fallido.
    pub fn fallo_login(&mut self, usuario: &str, ip: &str, ahora: Instant) {
        self.limpiar(ahora);
        self.fallos_usuario.entry(usuario.to_string()).or_default().push(ahora);
        self.fallos_ip.entry(ip.to_string()).or_default().push(ahora);
        self.fallos_global.push(ahora);
    }

    /// Login correcto: limpia los fallos de esa cuenta y esa IP.
    pub fn exito_login(&mut self, usuario: &str, ip: &str) {
        self.fallos_usuario.remove(usuario);
        self.fallos_ip.remove(ip);
    }

    /// ¿Se permite una petición a un endpoint público (código/verificación)?
    pub fn permitir_publico(&mut self, ip: &str, ahora: Instant) -> Result<(), u64> {
        self.limpiar(ahora);
        if self.publico_global.len() >= MAX_PUBLICO_GLOBAL {
            return Err(espera(&self.publico_global, ahora));
        }
        if let Some(v) = self.publico_ip.get(ip) {
            if v.len() >= MAX_PUBLICO_IP {
                return Err(espera(v, ahora));
            }
        }
        Ok(())
    }

    /// Registra una petición pública (cuenta igual si acierta o falla).
    pub fn registrar_publico(&mut self, ip: &str, ahora: Instant) {
        self.limpiar(ahora);
        self.publico_ip.entry(ip.to_string()).or_default().push(ahora);
        self.publico_global.push(ahora);
    }

    /// Purga entradas vencidas para que la memoria no crezca sin límite.
    pub fn limpiar(&mut self, ahora: Instant) {
        self.fallos_usuario.retain(|_, v| {
            podar(v, ahora);
            !v.is_empty()
        });
        self.fallos_ip.retain(|_, v| {
            podar(v, ahora);
            !v.is_empty()
        });
        podar(&mut self.fallos_global, ahora);
        self.publico_ip.retain(|_, v| {
            podar(v, ahora);
            !v.is_empty()
        });
        podar(&mut self.publico_global, ahora);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bloquea_usuario_tras_cinco_fallos_y_limpia_al_exito() {
        let mut l = Limitador::nuevo();
        let t0 = Instant::now();
        for i in 0..MAX_FALLOS_USUARIO {
            assert!(l.permitir_login("admin", "10.0.0.2", t0 + Duration::from_secs(i as u64)).is_ok());
            l.fallo_login("admin", "10.0.0.2", t0 + Duration::from_secs(i as u64));
        }
        assert!(l.permitir_login("admin", "10.0.0.3", t0 + Duration::from_secs(10)).is_err());
        // Otra cuenta desde otra IP sigue permitida (límite por cuenta/IP).
        assert!(l.permitir_login("operador", "10.0.0.9", t0 + Duration::from_secs(10)).is_ok());
        // Pasada la ventana se desbloquea.
        assert!(l.permitir_login("admin", "10.0.0.2", t0 + VENTANA + Duration::from_secs(1)).is_ok());
    }

    #[test]
    fn limite_global_bloquea_todos() {
        let mut l = Limitador::nuevo();
        let t0 = Instant::now();
        for i in 0..MAX_FALLOS_GLOBAL {
            l.fallo_login(&format!("u{i}"), &format!("10.0.0.{}", i % 200), t0);
        }
        assert!(l.permitir_login("nuevo", "10.9.9.9", t0 + Duration::from_secs(5)).is_err());
        assert!(l.permitir_login("nuevo", "10.9.9.9", t0 + VENTANA + Duration::from_secs(1)).is_ok());
    }

    #[test]
    fn exito_limpia_fallos_y_publico_tiene_tope() {
        let mut l = Limitador::nuevo();
        let t0 = Instant::now();
        l.fallo_login("admin", "10.0.0.2", t0);
        l.exito_login("admin", "10.0.0.2");
        assert!(l.fallos_usuario.is_empty());
        for i in 0..MAX_PUBLICO_IP {
            assert!(l.permitir_publico("10.0.0.5", t0 + Duration::from_secs(i as u64)).is_ok());
            l.registrar_publico("10.0.0.5", t0 + Duration::from_secs(i as u64));
        }
        assert!(l.permitir_publico("10.0.0.5", t0 + Duration::from_secs(100)).is_err());
        assert!(l.permitir_publico("10.0.0.6", t0 + Duration::from_secs(100)).is_ok());
    }
}
