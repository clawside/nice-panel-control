//! `ciber-servidor` — autenticación de administradores y agentes.
//!
//! FASE 2. Reglas de seguridad:
//! - Contraseñas con Argon2id (hash PHC en `usuarios.password`); nunca en
//!   claro ni en logs.
//! - Tokens de sesión admin: aleatorios (CSPRNG), se guarda solo su SHA-256,
//!   con expiración.
//! - Tokens de agente: idem, por PC, revocables.

use crate::db::Error;
use argon2::password_hash::{rand_core::OsRng, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Argon2, PasswordHash};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, Error>;

/// Duración de una sesión admin (12 h).
pub const SESION_ADMIN_SEG: u64 = 12 * 3600;

/// Hashea una contraseña con Argon2id (formato PHC).
pub fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| Error::Base(format!("argon2: {e}")))
}

/// Verifica una contraseña contra su hash PHC. Nunca propaga el error de
/// parseo (si el hash está corrupto, simplemente no valida).
pub fn verificar_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| {
            Argon2::default()
                .verify_password(password.as_bytes(), &h)
                .is_ok()
        })
        .unwrap_or(false)
}

fn sha256_hex(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    format!("{:x}", h.finalize())
}

fn token_aleatorio() -> String {
    use rand::RngCore;
    let mut b = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut b);
    format!("{}{}", hex::encode(&b[..16]), hex::encode(&b[16..]))
}

fn ahora_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Crea un usuario admin si no existe. La contraseña inicial la provee el
/// instalador (nunca hay credenciales por defecto).
pub fn crear_usuario(conn: &Connection, usuario: &str, password: &str, rol: &str) -> Result<()> {
    if usuario.trim().is_empty() || password.len() < 8 {
        return Err(Error::Invalido(
            "usuario no vacío y contraseña de al menos 8 caracteres".into(),
        ));
    }
    let hash = hash_password(password)?;
    let id = format!("usr-{}", &sha256_hex(usuario)[..12]);
    conn.execute(
        "INSERT INTO usuarios (id, usuario, password, rol) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(usuario) DO NOTHING",
        params![id, usuario, hash, rol],
    )?;
    Ok(())
}

/// Resultado de login.
pub struct SesionAdmin {
    pub token: String,
    pub usuario: String,
    pub rol: String,
    pub expira_en_seg: u64,
}

/// Verifica credenciales y emite un token de sesión (se guarda solo su hash).
pub fn login(conn: &Connection, usuario: &str, password: &str) -> Result<SesionAdmin> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT password, rol FROM usuarios WHERE usuario = ?1",
            params![usuario],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    // Mismo mensaje si el usuario no existe o la contraseña falla.
    let Some((hash, rol)) = row else {
        return Err(Error::NoAutorizado("credenciales inválidas".into()));
    };
    if !verificar_password(password, &hash) {
        return Err(Error::NoAutorizado("credenciales inválidas".into()));
    }
    let token = token_aleatorio();
    let expira = ahora_epoch() + SESION_ADMIN_SEG as i64;
    conn.execute(
        "INSERT INTO sesiones_admin (token_hash, usuario, expira_en) VALUES (?1, ?2, ?3)",
        params![sha256_hex(&token), usuario, expira.to_string()],
    )?;
    Ok(SesionAdmin {
        token,
        usuario: usuario.to_string(),
        rol,
        expira_en_seg: SESION_ADMIN_SEG,
    })
}

/// Valida un token admin vigente y devuelve `(usuario, rol)`.
pub fn validar_token_admin(conn: &Connection, token: &str) -> Result<(String, String)> {
    if token.is_empty() {
        return Err(Error::NoAutorizado("token ausente".into()));
    }
    let h = sha256_hex(token);
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT usuario, expira_en, (SELECT rol FROM usuarios u WHERE u.usuario = sesiones_admin.usuario)
             FROM sesiones_admin WHERE token_hash = ?1",
            params![h],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((usuario, expira, rol)) = row else {
        return Err(Error::NoAutorizado("token inválido".into()));
    };
    let expira_epoch: i64 = expira.parse().unwrap_or(0);
    if expira_epoch < ahora_epoch() {
        conn.execute(
            "DELETE FROM sesiones_admin WHERE token_hash = ?1",
            params![sha256_hex(token)],
        )?;
        return Err(Error::NoAutorizado("token vencido".into()));
    }
    Ok((usuario, rol))
}

/// Registra un agente para una PC y devuelve su token en claro UNA vez
/// (en base se guarda solo el hash).
pub fn registrar_agente(conn: &Connection, pc_id: &str) -> Result<String> {
    let existe: Option<i64> = conn
        .query_row("SELECT 1 FROM pcs WHERE id = ?1", params![pc_id], |r| {
            r.get(0)
        })
        .optional()?;
    if existe.is_none() {
        return Err(Error::NoEncontrado(format!("PC {pc_id}")));
    }
    let token = token_aleatorio();
    conn.execute(
        "INSERT INTO agentes (pc_id, token_hash, version, revocado) VALUES (?1, ?2, NULL, 0)
         ON CONFLICT(pc_id) DO UPDATE SET token_hash = excluded.token_hash, revocado = 0",
        params![pc_id, sha256_hex(&token)],
    )?;
    Ok(token)
}

/// Valida el token de un agente y devuelve su `pc_id`.
pub fn validar_token_agente(conn: &Connection, token: &str) -> Result<String> {
    if token.is_empty() {
        return Err(Error::NoAutorizado("token de agente ausente".into()));
    }
    let h = sha256_hex(token);
    let row: Option<(String, i64)> = conn
        .query_row(
            "SELECT pc_id, revocado FROM agentes WHERE token_hash = ?1",
            params![h],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        Some((pc, 0)) => Ok(pc),
        Some(_) => Err(Error::NoAutorizado("token de agente revocado".into())),
        None => Err(Error::NoAutorizado("token de agente inválido".into())),
    }
}

/// Revoca el token de un agente (la PC queda sin poder latir hasta re-enrolar).
pub fn revocar_agente(conn: &Connection, pc_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE agentes SET revocado = 1 WHERE pc_id = ?1",
        params![pc_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::abrir_memoria;

    fn conn() -> Connection {
        let c = abrir_memoria().unwrap();
        crate::db::asegurar_pc(&c, "PC-01", "PC-01").unwrap();
        c
    }

    #[test]
    fn hash_no_es_texto_plano_y_verifica() {
        let h = hash_password("secreto-123").unwrap();
        assert!(!h.contains("secreto-123"));
        assert!(h.starts_with("$argon2"));
        assert!(verificar_password("secreto-123", &h));
        assert!(!verificar_password("otra", &h));
    }

    #[test]
    fn login_emite_token_y_valida() {
        let c = conn();
        crear_usuario(&c, "admin", "clave-fuerte-1", "admin").unwrap();
        let s = login(&c, "admin", "clave-fuerte-1").unwrap();
        assert_eq!(s.rol, "admin");
        let (u, r) = validar_token_admin(&c, &s.token).unwrap();
        assert_eq!(u, "admin");
        assert_eq!(r, "admin");
        // El token no se guarda en claro.
        let guardado: String = c
            .query_row("SELECT token_hash FROM sesiones_admin LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_ne!(guardado, s.token);
    }

    #[test]
    fn login_rechaza_mala_clave_y_usuario_inexistente() {
        let c = conn();
        crear_usuario(&c, "admin", "clave-fuerte-1", "admin").unwrap();
        assert!(matches!(
            login(&c, "admin", "mala"),
            Err(Error::NoAutorizado(_))
        ));
        assert!(matches!(
            login(&c, "nadie", "clave-fuerte-1"),
            Err(Error::NoAutorizado(_))
        ));
        // Mismo mensaje en ambos casos (no filtra si el usuario existe).
    }

    #[test]
    fn token_vencido_se_rechaza() {
        let c = conn();
        crear_usuario(&c, "admin", "clave-fuerte-1", "admin").unwrap();
        let s = login(&c, "admin", "clave-fuerte-1").unwrap();
        c.execute("UPDATE sesiones_admin SET expira_en = '1'", [])
            .unwrap();
        assert!(matches!(
            validar_token_admin(&c, &s.token),
            Err(Error::NoAutorizado(_))
        ));
    }

    #[test]
    fn agente_token_y_revocacion() {
        let c = conn();
        let tok = registrar_agente(&c, "PC-01").unwrap();
        assert_eq!(validar_token_agente(&c, &tok).unwrap(), "PC-01");
        revocar_agente(&c, "PC-01").unwrap();
        assert!(matches!(
            validar_token_agente(&c, &tok),
            Err(Error::NoAutorizado(_))
        ));
        // Un token de otra PC no sirve.
        assert!(validar_token_agente(&c, "otro-token").is_err());
    }

    #[test]
    fn password_corta_se_rechaza() {
        let c = conn();
        assert!(crear_usuario(&c, "admin", "123", "admin").is_err());
    }
}
