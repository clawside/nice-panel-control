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
use chrono::{DateTime, Duration, Utc};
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
        .map(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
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

/// Hash ficticio (coste Argon2id real) para igualar tiempos cuando el usuario
/// no existe. Se calcula una sola vez.
pub fn hash_senuelo() -> &'static str {
    use std::sync::OnceLock;
    static H: OnceLock<String> = OnceLock::new();
    H.get_or_init(|| {
        hash_password("senuelo-sin-uso-para-tiempo-constante")
            .unwrap_or_else(|_| "$argon2id$v=19$m=19456,t=2,p=1$c2VudWVsb3Npbg$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into())
    })
}

/// Lee el hash y rol del usuario (paso 1 del login, bajo el mutex de SQLite).
pub fn buscar_credenciales(conn: &Connection, usuario: &str) -> Result<Option<(String, String)>> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT password, rol FROM usuarios WHERE usuario = ?1",
            params![usuario],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row)
}

/// Emite una sesión admin (paso 3 del login, bajo el mutex de SQLite). Antes
/// limpia sesiones vencidas.
pub fn emitir_sesion(conn: &Connection, usuario: &str, rol: &str) -> Result<SesionAdmin> {
    let _ = limpiar_sesiones_expiradas(conn);
    let token = token_aleatorio();
    let expira = ahora_epoch() + SESION_ADMIN_SEG as i64;
    conn.execute(
        "INSERT INTO sesiones_admin (token_hash, usuario, expira_en) VALUES (?1, ?2, ?3)",
        params![sha256_hex(&token), usuario, expira.to_string()],
    )?;
    Ok(SesionAdmin {
        token,
        usuario: usuario.to_string(),
        rol: rol.to_string(),
        expira_en_seg: SESION_ADMIN_SEG,
    })
}

/// Login completo síncrono (usado por pruebas/CLI). La API usa el login
/// troceado para ejecutar Argon2 fuera del mutex y de los workers (spawn_blocking).
pub fn login(conn: &Connection, usuario: &str, password: &str) -> Result<SesionAdmin> {
    let Some((hash, rol)) = buscar_credenciales(conn, usuario)? else {
        let _ = verificar_password(password, hash_senuelo());
        return Err(Error::NoAutorizado("credenciales inválidas".into()));
    };
    if !verificar_password(password, &hash) {
        return Err(Error::NoAutorizado("credenciales inválidas".into()));
    }
    emitir_sesion(conn, usuario, &rol)
}

/// Limpia sesiones admin vencidas. Devuelve cuántas eliminó.
pub fn limpiar_sesiones_expiradas(conn: &Connection) -> Result<usize> {
    let n = conn.execute(
        "DELETE FROM sesiones_admin WHERE CAST(expira_en AS INTEGER) < ?1",
        params![ahora_epoch()],
    )?;
    Ok(n)
}

/// Logout: invalida el token de inmediato (Fase 11). `true` si existía.
pub fn logout(conn: &Connection, token: &str) -> Result<bool> {
    if token.is_empty() {
        return Ok(false);
    }
    let n = conn.execute(
        "DELETE FROM sesiones_admin WHERE token_hash = ?1",
        params![sha256_hex(token)],
    )?;
    Ok(n > 0)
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
        conn.execute("DELETE FROM sesiones_admin WHERE token_hash = ?1", params![sha256_hex(token)])?;
        return Err(Error::NoAutorizado("token vencido".into()));
    }
    Ok((usuario, rol))
}

/// Registra un agente para una PC y devuelve su token en claro UNA vez
/// (en base se guarda solo el hash).
pub fn registrar_agente(conn: &Connection, pc_id: &str) -> Result<String> {
    let existe: Option<i64> = conn
        .query_row("SELECT 1 FROM pcs WHERE id = ?1", params![pc_id], |r| r.get(0))
        .optional()?;
    if existe.is_none() {
        return Err(Error::NoEncontrado(format!("PC {pc_id}")));
    }
    let token = token_aleatorio();
    conn.execute(
        "INSERT INTO agentes (pc_id, token_hash, version, revocado) VALUES (?1, ?2, NULL, 0)
         ON CONFLICT(pc_id) DO UPDATE SET token_hash = excluded.token_hash, revocado = 0,
             pendiente_hash = NULL, pendiente_expira = NULL",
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
    // 1) Token activo vigente.
    let activo: Option<(String, i64)> = conn
        .query_row(
            "SELECT pc_id, revocado FROM agentes WHERE token_hash = ?1",
            params![h],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match activo {
        Some((_, 1)) => return Err(Error::NoAutorizado("token de agente revocado".into())),
        Some((pc, _)) => return Ok(pc),
        None => {}
    }
    // 2) Token pendiente (nuevo enrolamiento): se activa en el primer uso
    //    correcto (el primer heartbeat exitoso) y solo entonces se invalida el
    //    token anterior que había en token_hash. Si la instalación nueva nunca
    //    llega a conectar, la credencial anterior sigue siendo válida.
    let pend: Option<(String, i64, Option<String>)> = conn
        .query_row(
            "SELECT pc_id, revocado, pendiente_expira FROM agentes WHERE pendiente_hash = ?1",
            params![h],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    match pend {
        Some((pc, 0, expira)) => {
            let vigente = expira
                .as_deref()
                .and_then(|e| DateTime::parse_from_rfc3339(e).ok())
                .map(|t| t.with_timezone(&Utc) > Utc::now())
                .unwrap_or(false);
            if !vigente {
                return Err(Error::NoAutorizado("token de agente pendiente vencido".into()));
            }
            conn.execute(
                "UPDATE agentes SET token_hash = ?2, pendiente_hash = NULL, pendiente_expira = NULL
                 WHERE pendiente_hash = ?1",
                params![h, h],
            )?;
            Ok(pc)
        }
        Some(_) => Err(Error::NoAutorizado("token de agente revocado".into())),
        None => Err(Error::NoAutorizado("token de agente inválido".into())),
    }
}

// ------------------------ Códigos de enrolamiento ---------------------------

/// Algoritmo de códigos: 8 caracteres Crockford base32 (40 bits, 8 sin 0/O/1/I/L/I).
const ALFABETO_CODIGO: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const CODIGO_ENROL_VALIDEZ_SEG: u64 = 15 * 60;
pub const PENDIENTE_VALIDEZ_DIAS: i64 = 7;

/// Normaliza un código escrito por el usuario (mayúsculas, sin guiones ni
/// espacios, caracteres permitidos). Vacío si no queda nada.
pub fn normalizar_codigo(codigo: &str) -> String {
    codigo
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn generar_codigo() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let mut s = String::with_capacity(8);
    for _ in 0..8 {
        let i = rng.gen_range(0..ALFABETO_CODIGO.len());
        s.push(ALFABETO_CODIGO[i] as char);
    }
    s
}

fn presentar_codigo(norm: &str) -> String {
    if norm.len() == 8 {
        format!("{}-{}", &norm[..4], &norm[4..])
    } else {
        norm.to_string()
    }
}

/// Crea un código de enrolamiento de un solo uso para una PC (solo admin).
/// Invalida los códigos anteriores sin usar de esa misma PC. Devuelve el
/// código en claro (formato XXXX-XXXX) y su expiración.
pub fn crear_codigo_enrolamiento(
    conn: &Connection,
    pc_id: &str,
    operador: &str,
    validez_seg: u64,
    ahora: DateTime<Utc>,
) -> Result<(String, DateTime<Utc>)> {
    let existe: Option<i64> = conn
        .query_row("SELECT 1 FROM pcs WHERE id = ?1", params![pc_id], |r| r.get(0))
        .optional()?;
    if existe.is_none() {
        return Err(Error::NoEncontrado(format!("PC {pc_id}")));
    }
    let validez = validez_seg.clamp(60, 3600);
    let expira = ahora + Duration::seconds(validez as i64);
    let norm = generar_codigo();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE codigos_enrolamiento SET revocado = 1 WHERE pc_id = ?1 AND usado_en IS NULL",
        params![pc_id],
    )?;
    tx.execute(
        "INSERT INTO codigos_enrolamiento (codigo_hash, pc_id, expira_en, usado_en, revocado, creado_por, creado_en)
         VALUES (?1, ?2, ?3, NULL, 0, ?4, ?5)",
        params![
            sha256_hex(&norm),
            pc_id,
            expira.to_rfc3339(),
            operador,
            ahora.to_rfc3339()
        ],
    )?;
    tx.commit()?;
    Ok((presentar_codigo(&norm), expira))
}

/// Revoca todos los códigos sin usar de una PC. Devuelve cuántos.
pub fn revocar_codigos(conn: &Connection, pc_id: &str) -> Result<usize> {
    let n = conn.execute(
        "UPDATE codigos_enrolamiento SET revocado = 1 WHERE pc_id = ?1 AND usado_en IS NULL",
        params![pc_id],
    )?;
    Ok(n)
}

fn codigo_motivo(conn: &Connection, pc_id: &str, norm: &str, ahora: DateTime<Utc>) -> Result<Option<DateTime<Utc>>> {
    let h = sha256_hex(norm);
    let row: Option<(String, Option<String>, i64, String)> = conn
        .query_row(
            "SELECT pc_id, usado_en, revocado, expira_en FROM codigos_enrolamiento WHERE codigo_hash = ?1",
            params![h],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((pc_del_codigo, usado, revocado, expira)) = row else {
        return Err(Error::NoAutorizado(
            "código de enrolamiento inválido. Genere uno nuevo en el panel (Configuración → Estaciones → Código de instalación).".into(),
        ));
    };
    if pc_del_codigo != pc_id {
        return Err(Error::NoAutorizado("el código de enrolamiento pertenece a otra estación".into()));
    }
    if revocado != 0 {
        return Err(Error::NoAutorizado("el código de enrolamiento fue revocado".into()));
    }
    if usado.is_some() {
        return Err(Error::NoAutorizado("el código de enrolamiento ya fue utilizado".into()));
    }
    let exp = DateTime::parse_from_rfc3339(&expira)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|_| Error::Base("expira_en inválido".into()))?;
    if exp <= ahora {
        return Err(Error::NoAutorizado("el código de enrolamiento venció; genere uno nuevo en el panel".into()));
    }
    Ok(Some(exp))
}

/// Verifica un código sin consumirlo (para la «Prueba de conexión» del instalador).
pub fn verificar_codigo_enrolamiento(
    conn: &Connection,
    pc_id: &str,
    codigo: &str,
    ahora: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>> {
    let norm = normalizar_codigo(codigo);
    if norm.len() != 8 {
        return Err(Error::NoAutorizado("el código de enrolamiento debe tener 8 caracteres (XXXX-XXXX)".into()));
    }
    codigo_motivo(conn, pc_id, &norm, ahora)
}

/// Consume el código y emite un token PENDIENTE (no revoca el anterior hasta
/// que el nuevo agente haga su primer heartbeat correcto).
pub fn consumir_codigo_y_crear_pendiente(
    conn: &Connection,
    pc_id: &str,
    codigo: &str,
    ahora: DateTime<Utc>,
) -> Result<String> {
    let norm = normalizar_codigo(codigo);
    if norm.len() != 8 {
        return Err(Error::NoAutorizado("el código de enrolamiento debe tener 8 caracteres (XXXX-XXXX)".into()));
    }
    let h_cod = sha256_hex(&norm);
    let token = token_aleatorio();
    let h_tok = sha256_hex(&token);
    let exp_pend = ahora + Duration::days(PENDIENTE_VALIDEZ_DIAS);
    let tx = conn.unchecked_transaction()?;
    // Rechequeo dentro de la transacción (consumo atómico del código).
    let row: Option<(String, Option<String>, i64, String)> = tx
        .query_row(
            "SELECT pc_id, usado_en, revocado, expira_en FROM codigos_enrolamiento WHERE codigo_hash = ?1",
            params![h_cod],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((pc_cod, usado, revocado, expira)) = row else {
        return Err(Error::NoAutorizado("código de enrolamiento inválido".into()));
    };
    if pc_cod != pc_id {
        return Err(Error::NoAutorizado("el código de enrolamiento pertenece a otra estación".into()));
    }
    if revocado != 0 || usado.is_some() {
        return Err(Error::NoAutorizado("el código de enrolamiento ya no está disponible".into()));
    }
    let exp = DateTime::parse_from_rfc3339(&expira).map(|t| t.with_timezone(&Utc)).ok();
    if exp.map(|e| e <= ahora).unwrap_or(true) {
        return Err(Error::NoAutorizado("el código de enrolamiento venció".into()));
    }
    let n = tx.execute(
        "UPDATE codigos_enrolamiento SET usado_en = ?2 WHERE codigo_hash = ?1 AND usado_en IS NULL AND revocado = 0",
        params![h_cod, ahora.to_rfc3339()],
    )?;
    if n != 1 {
        return Err(Error::Conflicto("el código de enrolamiento ya fue utilizado".into()));
    }
    tx.execute(
        "INSERT INTO agentes (pc_id, token_hash, version, revocado, pendiente_hash, pendiente_expira)
         VALUES (?1, '', NULL, 0, ?2, ?3)
         ON CONFLICT(pc_id) DO UPDATE SET pendiente_hash = excluded.pendiente_hash,
             pendiente_expira = excluded.pendiente_expira, revocado = 0",
        params![pc_id, h_tok, exp_pend.to_rfc3339()],
    )?;
    tx.execute(
        "INSERT INTO eventos (ts, actor, accion, detalle) VALUES (?1, ?2, 'agente_enrolado_pendiente', ?3)",
        params![ahora.to_rfc3339(), operador_desconocido(), format!("{{\"pc\":\"{pc_id}\"}}")],
    )?;
    tx.commit()?;
    Ok(token)
}

fn operador_desconocido() -> &'static str {
    "agente"
}

/// Revoca el token de un agente (la PC queda sin poder latir hasta re-enrolar).
pub fn revocar_agente(conn: &Connection, pc_id: &str) -> Result<()> {
    conn.execute("UPDATE agentes SET revocado = 1 WHERE pc_id = ?1", params![pc_id])?;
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
            .query_row("SELECT token_hash FROM sesiones_admin LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_ne!(guardado, s.token);
    }

    #[test]
    fn login_rechaza_mala_clave_y_usuario_inexistente() {
        let c = conn();
        crear_usuario(&c, "admin", "clave-fuerte-1", "admin").unwrap();
        assert!(matches!(login(&c, "admin", "mala"), Err(Error::NoAutorizado(_))));
        assert!(matches!(login(&c, "nadie", "clave-fuerte-1"), Err(Error::NoAutorizado(_))));
        // Mismo mensaje en ambos casos (no filtra si el usuario existe).
    }

    #[test]
    fn token_vencido_se_rechaza() {
        let c = conn();
        crear_usuario(&c, "admin", "clave-fuerte-1", "admin").unwrap();
        let s = login(&c, "admin", "clave-fuerte-1").unwrap();
        c.execute("UPDATE sesiones_admin SET expira_en = '1'", []).unwrap();
        assert!(matches!(validar_token_admin(&c, &s.token), Err(Error::NoAutorizado(_))));
    }

    #[test]
    fn agente_token_y_revocacion() {
        let c = conn();
        let tok = registrar_agente(&c, "PC-01").unwrap();
        assert_eq!(validar_token_agente(&c, &tok).unwrap(), "PC-01");
        revocar_agente(&c, "PC-01").unwrap();
        assert!(matches!(validar_token_agente(&c, &tok), Err(Error::NoAutorizado(_))));
        // Un token de otra PC no sirve.
        assert!(validar_token_agente(&c, "otro-token").is_err());
    }

    #[test]
    fn password_corta_se_rechaza() {
        let c = conn();
        assert!(crear_usuario(&c, "admin", "123", "admin").is_err());
    }
}
