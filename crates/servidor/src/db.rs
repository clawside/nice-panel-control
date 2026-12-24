//! `ciber-servidor` — capa de datos (SQLite) de Nice Panel Control.
//!
//! FASE 2. Pieza por pieza: primero el esquema + acceso; después la API HTTP.
//! El servidor es la autoridad única: sesiones, dinero y auditoría se deciden
//! aquí. La tarifa se delega a `ciber-tarifa` (nunca se recalcula en la UI).

use chrono::{DateTime, Utc};
use ciber_protocolo::{
    EstadoPc, EstadoSesion, InstruccionAgente, Pc, SesionHistorial, SesionResumen, TarifaDto,
};
use ciber_tarifa::{calcular_segundos, Tarifa};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

/// Errores de dominio del servidor. Los códigos HTTP los traduce la API.
#[derive(Debug)]
pub enum Error {
    Base(String),
    NoEncontrado(String),
    Conflicto(String),
    NoAutorizado(String),
    Invalido(String),
    DemasiadosIntentos(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Base(s) => write!(f, "error de base de datos: {s}"),
            Error::NoEncontrado(s) => write!(f, "no encontrado: {s}"),
            Error::Conflicto(s) => write!(f, "conflicto: {s}"),
            Error::NoAutorizado(s) => write!(f, "no autorizado: {s}"),
            Error::Invalido(s) => write!(f, "inválido: {s}"),
            Error::DemasiadosIntentos(s) => write!(f, "demasiados intentos: {s}"),
        }
    }
}
impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Base(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Esquema lineal de migraciones. `user_version` de SQLite guarda el índice
/// aplicado; cada migración es una transacción.
const MIGRACIONES: &[&str] = &[
    // 1 — esquema inicial
    r#"
    CREATE TABLE pcs (
        id            TEXT PRIMARY KEY,
        nombre        TEXT NOT NULL,
        ultimo_latido TEXT,
        creado_en     TEXT NOT NULL
    );
    CREATE TABLE tarifas (
        id                  INTEGER PRIMARY KEY AUTOINCREMENT,
        precio_bloque_ves   INTEGER NOT NULL CHECK (precio_bloque_ves > 0),
        minutos_bloque      INTEGER NOT NULL CHECK (minutos_bloque > 0),
        tolerancia_min      INTEGER NOT NULL CHECK (tolerancia_min >= 0),
        minimo_ves          INTEGER NOT NULL CHECK (minimo_ves >= 0),
        creado_en           TEXT NOT NULL
    );
    CREATE TABLE sesiones (
        id                        TEXT PRIMARY KEY,
        pc_id                     TEXT NOT NULL REFERENCES pcs(id),
        inicio                    TEXT NOT NULL,
        fin                       TEXT,
        duracion_acreditada_seg   INTEGER NOT NULL DEFAULT 0 CHECK (duracion_acreditada_seg >= 0),
        duracion_final_seg        INTEGER,
        bloques                   INTEGER,
        importe_ves               INTEGER,
        tarifa_precio             INTEGER NOT NULL,
        tarifa_bloque             INTEGER NOT NULL,
        tarifa_tolerancia         INTEGER NOT NULL,
        tarifa_minimo             INTEGER NOT NULL,
        estado                    TEXT NOT NULL,
        operador_inicio           TEXT,
        operador_fin              TEXT,
        idempotencia_inicio       TEXT,
        idempotencia_fin          TEXT,
        actualizado_en            TEXT NOT NULL
    );
    -- Una sola sesión activa/interrumpida por PC (constraint clave de negocio).
    CREATE UNIQUE INDEX una_sesion_abierta_por_pc
        ON sesiones(pc_id) WHERE estado IN ('activa', 'interrumpida');
    CREATE INDEX sesiones_pc_inicio ON sesiones(pc_id, inicio);

    CREATE TABLE eventos (
        id      INTEGER PRIMARY KEY AUTOINCREMENT,
        ts      TEXT NOT NULL,
        actor   TEXT NOT NULL,
        accion  TEXT NOT NULL,
        detalle TEXT
    );

    CREATE TABLE usuarios (
        id        TEXT PRIMARY KEY,
        usuario   TEXT NOT NULL UNIQUE,
        password  TEXT NOT NULL,
        rol       TEXT NOT NULL
    );

    CREATE TABLE sesiones_admin (
        token_hash TEXT PRIMARY KEY,
        usuario    TEXT NOT NULL REFERENCES usuarios(usuario) ON DELETE CASCADE,
        expira_en  TEXT NOT NULL
    );

    CREATE TABLE agentes (
        pc_id       TEXT PRIMARY KEY REFERENCES pcs(id) ON DELETE CASCADE,
        token_hash  TEXT NOT NULL,
        version     TEXT,
        revocado    INTEGER NOT NULL DEFAULT 0
    );

    CREATE TABLE config (
        clave  TEXT PRIMARY KEY,
        valor  TEXT NOT NULL
    );
    "#,
    // 2 — cuenta de consumo por sesión (productos/servicios, pagos en Saint y
    //     auditoría de correcciones). Ligado al ID único de sesión (`sesiones.id`).
    r#"
    CREATE TABLE consumos (
        id                    TEXT PRIMARY KEY,
        sesion_id             TEXT NOT NULL REFERENCES sesiones(id) ON DELETE CASCADE,
        nombre                TEXT NOT NULL,
        cantidad              INTEGER NOT NULL CHECK (cantidad > 0),
        precio_unitario_ves   INTEGER NOT NULL CHECK (precio_unitario_ves >= 0),
        importe_ves           INTEGER NOT NULL CHECK (importe_ves >= 0),
        estado                TEXT NOT NULL DEFAULT 'pendiente'
                              CHECK (estado IN ('pendiente', 'pagado', 'anulado')),
        -- Pagado en Saint (cobro manual fuera del sistema; aquí solo consta).
        pagado_en             TEXT,
        pagado_por            TEXT,
        referencia            TEXT,
        -- El operador que agregó la línea y su hora.
        agregado_por          TEXT NOT NULL,
        agregado_en           TEXT NOT NULL,
        actualizado_en        TEXT NOT NULL,
        version               INTEGER NOT NULL DEFAULT 1,
        -- Clave de idempotencia del alta (evita duplicados por reintento).
        idempotencia          TEXT UNIQUE,
        -- "anulado" guarda fecha/operador/motivo; las correcciones no borran.
        anulado_en            TEXT,
        anulado_por           TEXT,
        motivo_anulacion      TEXT
    );
    CREATE INDEX consumos_sesion ON consumos(sesion_id, agregado_en);

    -- Historial de cambios de cada línea (corrección de cantidad/precio,
    -- anulación, pago). Nunca se borra: es la auditoría de la cuenta.
    CREATE TABLE consumos_cambios (
        id             INTEGER PRIMARY KEY AUTOINCREMENT,
        consumo_id     TEXT NOT NULL REFERENCES consumos(id) ON DELETE CASCADE,
        sesion_id      TEXT NOT NULL REFERENCES sesiones(id) ON DELETE CASCADE,
        ts             TEXT NOT NULL,
        operador       TEXT NOT NULL,
        acción         TEXT NOT NULL,
        antes          TEXT,
        despues        TEXT,
        detalle        TEXT
    );
    CREATE INDEX consumos_cambios_sesion ON consumos_cambios(sesion_id, id);

    -- Pagos registrados sobre la cuenta de la sesión (cobro manual en Saint;
    -- el sistema no procesa pagos). Un pago puede cubrir varios productos o
    -- todo el saldo; el saldo pendiente se calcula en el servidor.
    CREATE TABLE pagos_sesion (
        id              TEXT PRIMARY KEY,
        sesion_id       TEXT NOT NULL REFERENCES sesiones(id) ON DELETE CASCADE,
        importe_ves     INTEGER NOT NULL CHECK (importe_ves > 0),
        referencia      TEXT,
        registrado_por  TEXT NOT NULL,
        registrado_en   TEXT NOT NULL,
        idempotencia    TEXT UNIQUE,
        -- Si el pago cubre la cuenta completa o productos seleccionados.
        tipo            TEXT NOT NULL DEFAULT 'cuenta'
                        CHECK (tipo IN ('cuenta', 'productos'))
    );
    CREATE INDEX pagos_sesion_sesion ON pagos_sesion(sesion_id, registrado_en);
    "#,
    // 3 — catálogo local de productos (XLSX importado en la PC principal) y
    //     código de barras en las líneas de consumo. Los consumos guardan su
    //     propio nombre/precio: el catálogo no reescribe el pasado.
    r#"
    CREATE TABLE catalogo (
        codigo          TEXT PRIMARY KEY,
        descripcion     TEXT NOT NULL,
        precio_ves      INTEGER NOT NULL CHECK (precio_ves > 0),
        actualizado_en  TEXT NOT NULL
    );
    CREATE INDEX catalogo_descripcion ON catalogo(descripcion);

    -- Fila única con el estado de la última importación válida.
    CREATE TABLE catalogo_estado (
        id              INTEGER PRIMARY KEY CHECK (id = 1),
        ruta            TEXT NOT NULL,
        archivo_sha     TEXT NOT NULL,
        importado_en    TEXT NOT NULL,
        productos       INTEGER NOT NULL DEFAULT 0,
        errores         INTEGER NOT NULL DEFAULT 0,
        ignorados       INTEGER NOT NULL DEFAULT 0,
        actualizado_en  TEXT NOT NULL
    );

    -- Código de catálogo en la línea (opcional: los productos manuales no tienen).
    ALTER TABLE consumos ADD COLUMN codigo TEXT;
    CREATE INDEX consumos_codigo ON consumos(sesion_id, codigo);

    -- Claves de idempotencia de escaneos (incluye los que sólo incrementan
    -- una línea existente, que no crean fila en `consumos`).
    CREATE TABLE escaneos (
        idempotencia  TEXT PRIMARY KEY,
        sesion_id     TEXT NOT NULL REFERENCES sesiones(id) ON DELETE CASCADE,
        consumo_id    TEXT NOT NULL,
        codigo        TEXT NOT NULL,
        ts            TEXT NOT NULL
    );
    CREATE INDEX escaneos_sesion ON escaneos(sesion_id, ts);
    "#,
    // 4 — Fase 11: disponibilidad real (usuario interactivo / interfaz lista),
    //     códigos de enrolamiento de un solo uso y token pendiente para
    //     reenrolamiento transaccional.
    r#"
    ALTER TABLE pcs ADD COLUMN usuario_interactivo INTEGER;
    ALTER TABLE pcs ADD COLUMN interfaz_lista INTEGER;
    CREATE TABLE codigos_enrolamiento (
        codigo_hash  TEXT PRIMARY KEY,
        pc_id        TEXT NOT NULL REFERENCES pcs(id) ON DELETE CASCADE,
        expira_en    TEXT NOT NULL,
        usado_en     TEXT,
        revocado     INTEGER NOT NULL DEFAULT 0,
        creado_por   TEXT NOT NULL,
        creado_en    TEXT NOT NULL
    );
    CREATE INDEX codigos_enrol_pc ON codigos_enrolamiento(pc_id);
    ALTER TABLE agentes ADD COLUMN pendiente_hash TEXT;
    ALTER TABLE agentes ADD COLUMN pendiente_expira TEXT;
    "#,
    // 5 — Fase 11: dinero en céntimos (enteros, sin float), recibos Saint
    //     normalizados con unicidad en pagos y correcciones auditadas.
    r#"
    CREATE TABLE catalogo_nueva (
        codigo          TEXT PRIMARY KEY,
        descripcion     TEXT NOT NULL,
        precio_centavos INTEGER NOT NULL CHECK (precio_centavos > 0),
        actualizado_en  TEXT NOT NULL
    );
    INSERT INTO catalogo_nueva (codigo, descripcion, precio_centavos, actualizado_en)
        SELECT codigo, descripcion, precio_ves * 100, actualizado_en FROM catalogo;
    DROP TABLE catalogo;
    ALTER TABLE catalogo_nueva RENAME TO catalogo;
    CREATE INDEX catalogo_descripcion ON catalogo(descripcion);

    CREATE TABLE consumos_nueva (
        id                        TEXT PRIMARY KEY,
        sesion_id                 TEXT NOT NULL REFERENCES sesiones(id) ON DELETE CASCADE,
        nombre                    TEXT NOT NULL,
        cantidad                  INTEGER NOT NULL CHECK (cantidad > 0),
        precio_unitario_centavos  INTEGER NOT NULL CHECK (precio_unitario_centavos >= 0),
        importe_centavos          INTEGER NOT NULL CHECK (importe_centavos >= 0),
        estado                    TEXT NOT NULL DEFAULT 'pendiente'
                                  CHECK (estado IN ('pendiente', 'pagado', 'anulado')),
        pagado_en                 TEXT,
        pagado_por                TEXT,
        referencia                TEXT,
        referencia_norm           TEXT,
        agregado_por              TEXT NOT NULL,
        agregado_en               TEXT NOT NULL,
        actualizado_en            TEXT NOT NULL,
        version                   INTEGER NOT NULL DEFAULT 1,
        idempotencia              TEXT UNIQUE,
        anulado_en                TEXT,
        anulado_por               TEXT,
        motivo_anulacion          TEXT,
        codigo                    TEXT
    );
    INSERT INTO consumos_nueva (id, sesion_id, nombre, cantidad, precio_unitario_centavos, importe_centavos,
        estado, pagado_en, pagado_por, referencia, referencia_norm, agregado_por, agregado_en,
        actualizado_en, version, idempotencia, anulado_en, anulado_por, motivo_anulacion, codigo)
        SELECT id, sesion_id, nombre, cantidad, precio_unitario_ves * 100, importe_ves * 100,
        estado, pagado_en, pagado_por, referencia, NULL, agregado_por, agregado_en,
        actualizado_en, version, idempotencia, anulado_en, anulado_por, motivo_anulacion, codigo
        FROM consumos;
    DROP TABLE consumos;
    ALTER TABLE consumos_nueva RENAME TO consumos;
    CREATE INDEX consumos_sesion ON consumos(sesion_id, agregado_en);
    CREATE INDEX consumos_codigo ON consumos(sesion_id, codigo);
    CREATE INDEX consumos_referencia_norm ON consumos(referencia_norm);

    CREATE TABLE pagos_sesion_nueva (
        id              TEXT PRIMARY KEY,
        sesion_id       TEXT NOT NULL REFERENCES sesiones(id) ON DELETE CASCADE,
        importe_centavos INTEGER NOT NULL CHECK (importe_centavos > 0),
        referencia      TEXT,
        referencia_norm TEXT,
        registrado_por  TEXT NOT NULL,
        registrado_en   TEXT NOT NULL,
        idempotencia    TEXT UNIQUE,
        tipo            TEXT NOT NULL DEFAULT 'cuenta' CHECK (tipo IN ('cuenta', 'productos'))
    );
    INSERT INTO pagos_sesion_nueva (id, sesion_id, importe_centavos, referencia, referencia_norm,
        registrado_por, registrado_en, idempotencia, tipo)
        SELECT id, sesion_id, importe_ves * 100, referencia, NULL, registrado_por, registrado_en,
        idempotencia, tipo FROM pagos_sesion;
    DROP TABLE pagos_sesion;
    ALTER TABLE pagos_sesion_nueva RENAME TO pagos_sesion;
    CREATE INDEX pagos_sesion_sesion ON pagos_sesion(sesion_id, registrado_en);
    -- Un recibo normalizado de Saint solo puede registrar UN pago (cualquier caja/sesión).
    CREATE UNIQUE INDEX pagos_sesion_recibo_unico ON pagos_sesion(referencia_norm)
        WHERE referencia_norm IS NOT NULL;
    "#,
];

/// Abre (o crea) la base y aplica migraciones pendientes. WAL + FK +
/// busy_timeout. Devuelve la conexión lista.
pub fn abrir(ruta: impl AsRef<Path>) -> Result<Connection> {
    let conn = Connection::open(ruta)?;
    configurar(&conn)?;
    migrar(&conn)?;
    Ok(conn)
}

/// Conexión en memoria (tests).
pub fn abrir_memoria() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    configurar(&conn)?;
    migrar(&conn)?;
    Ok(conn)
}

fn configurar(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(())
}

fn migrar(conn: &Connection) -> Result<()> {
    let actual: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let pendientes = MIGRACIONES.iter().enumerate().any(|(i, _)| (i as i64) + 1 > actual);
    if !pendientes {
        return Ok(());
    }
    // Algunas migraciones reconstruyen tablas con hijos ON DELETE CASCADE:
    // con foreign_keys=OFF el DROP TABLE no borra las filas hijas (auditoría,
    // escaneos). Al final se reactiva y se comprueba la integridad.
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let resultado = (|| -> Result<()> {
        for (i, sql) in MIGRACIONES.iter().enumerate() {
            let version = (i + 1) as i64;
            if version > actual {
                let tx = conn.unchecked_transaction()?;
                tx.execute_batch(sql)?;
                tx.pragma_update(None, "user_version", version)?;
                tx.commit()?;
            }
        }
        Ok(())
    })();
    conn.pragma_update(None, "foreign_keys", "ON")?;
    resultado?;
    let violaciones: i64 = conn.query_row(
        "SELECT COUNT(*) FROM pragma_foreign_key_check",
        [],
        |r| r.get(0),
    )?;
    if violaciones > 0 {
        return Err(Error::Base(format!(
            "la migración dejó {violaciones} referencias foráneas inválidas"
        )));
    }
    Ok(())
}

// --- Utilidades de mapeo ------------------------------------------------

fn ts_a_texto(ts: &DateTime<Utc>) -> String {
    ts.to_rfc3339()
}

fn texto_a_ts(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

fn tarifa_de_columnas(precio: u32, bloque: u32, tol: u32, minimo: u32) -> Tarifa {
    Tarifa {
        precio_bloque_ves: precio,
        minutos_bloque: bloque,
        tolerancia_min: tol,
        minimo_ves: minimo,
    }
}

fn tarifa_a_dto(t: &Tarifa) -> TarifaDto {
    TarifaDto {
        precio_bloque_ves: t.precio_bloque_ves,
        minutos_bloque: t.minutos_bloque,
        tolerancia_min: t.tolerancia_min,
        minimo_ves: t.minimo_ves,
    }
}

/// Ventana de "latido reciente" antes de considerar una PC desconectada.
pub const LATIDO_MAX_SEG: i64 = 45;

/// Registra una PC si no existe. Devuelve `true` si la creó.
pub fn asegurar_pc(conn: &Connection, id: &str, nombre: &str) -> Result<bool> {
    let existe: Option<i64> = conn
        .query_row("SELECT 1 FROM pcs WHERE id = ?1", params![id], |r| r.get(0))
        .optional()?;
    if existe.is_some() {
        return Ok(false);
    }
    conn.execute(
        "INSERT INTO pcs (id, nombre, ultimo_latido, creado_en) VALUES (?1, ?2, NULL, ?3)",
        params![id, nombre, ts_a_texto(&Utc::now())],
    )?;
    Ok(true)
}

/// Guarda la tarifa vigente (primera si no hay ninguna) y la devuelve.
pub fn tarifa_vigente(conn: &Connection) -> Result<Tarifa> {
    let row: Option<(u32, u32, u32, u32)> = conn
        .query_row(
            "SELECT precio_bloque_ves, minutos_bloque, tolerancia_min, minimo_ves
             FROM tarifas ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    match row {
        Some((p, b, t, m)) => Ok(tarifa_de_columnas(p, b, t, m)),
        None => {
            let d = Tarifa::default();
            conn.execute(
                "INSERT INTO tarifas (precio_bloque_ves, minutos_bloque, tolerancia_min, minimo_ves, creado_en)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![d.precio_bloque_ves, d.minutos_bloque, d.tolerancia_min, d.minimo_ves, ts_a_texto(&Utc::now())],
            )?;
            Ok(d)
        }
    }
}

/// Valida y guarda una tarifa nueva (solo afecta sesiones futuras).
pub fn cambiar_tarifa(conn: &Connection, nueva: &Tarifa, actor: &str) -> Result<Tarifa> {
    nueva
        .validar()
        .map_err(|e| Error::Invalido(e.to_string()))?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO tarifas (precio_bloque_ves, minutos_bloque, tolerancia_min, minimo_ves, creado_en)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            nueva.precio_bloque_ves,
            nueva.minutos_bloque,
            nueva.tolerancia_min,
            nueva.minimo_ves,
            ts_a_texto(&Utc::now())
        ],
    )?;
    registrar_evento_tx(&tx, actor, "tarifa_cambiada", Some(&serde_json::to_string(&tarifa_a_dto(nueva)).unwrap()))?;
    tx.commit()?;
    Ok(*nueva)
}

/// Acredita tiempo de todas las sesiones activas cuya PC tiene latido
/// reciente, usando el reloj monotónico del servidor. Devuelve cuántas
/// sesiones se actualizaron. No acredita a PCs sin latido (esas las marca
/// `marcar_interrumpidas_sin_latido`).
pub fn acreditar_sesiones_vivas(
    conn: &Connection,
    reloj: &mut RelojSesiones,
    ahora: DateTime<Utc>,
    intervalo_seg: u64,
) -> Result<usize> {
    let mut stmt = conn.prepare(
        "SELECT s.id, p.ultimo_latido FROM sesiones s JOIN pcs p ON p.id = s.pc_id
         WHERE s.estado = 'activa'",
    )?;
    let filas: Vec<(String, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut n = 0;
    for (id, latido) in filas {
        let vivo = latido
            .as_deref()
            .map(|l| (ahora - texto_a_ts(l)).num_seconds() <= LATIDO_MAX_SEG)
            .unwrap_or(false);
        if !vivo {
            continue;
        }
        if let Some(total) = reloj.avanzar(&id, intervalo_seg) {
            acreditar_tiempo(conn, &id, total)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Respaldo consistente de la base a un archivo nuevo (`VACUUM INTO`).
/// No usar copias de sqlite a mitad de escritura. El archivo de destino no
/// debe existir (VACUUM INTO falla si existe): se borra antes solo si está
/// dentro del directorio permitido y el operador lo confirmó en el panel.
pub fn respaldar(conn: &Connection, destino: &str) -> Result<()> {
    if destino.trim().is_empty() {
        return Err(Error::Invalido("destino de respaldo vacío".into()));
    }
    // Solo dentro de un directorio existente; nunca sobre la propia base.
    let p = std::path::Path::new(destino);
    if !p.is_absolute() {
        return Err(Error::Invalido("la ruta de respaldo debe ser absoluta".into()));
    }
    if let Some(dir) = p.parent() {
        if !dir.is_dir() {
            return Err(Error::Invalido(format!("directorio de respaldo inexistente: {}", dir.display())));
        }
    }
    if p.exists() {
        return Err(Error::Conflicto(format!(
            "el archivo de respaldo ya existe: {destino}"
        )));
    }
    conn.execute("VACUUM INTO ?1", params![destino])
        .map_err(|e| Error::Base(format!("respaldo: {e}")))?;
    registrar_evento(conn, "servidor", "respaldo", Some(destino))?;
    Ok(())
}

/// Restaura un respaldo sobre una base nueva: copia el archivo a `destino`
/// verificando con `PRAGMA integrity_check` que se puede abrir. No sobrescribe
/// una base abierta: se hace con el servidor detenido (documentado).
pub fn verificar_respaldo(ruta: &str) -> Result<i64> {
    let conn = Connection::open(ruta)?;
    let integridad: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integridad != "ok" {
        return Err(Error::Base(format!("respaldo corrupto: {integridad}")));
    }
    let filas: i64 = conn.query_row("SELECT COUNT(*) FROM sesiones", [], |r| r.get(0))?;
    Ok(filas)
}

/// Reconcilia una sesión interrumpida: el operador fija el fin (hora UTC) y
/// se recalcula la duración acreditada con la tarifa CONGELADA de la sesión.
/// Guarda importe final, estado `reconciliada` y auditoría. Es explícita y
/// solo desde admin; nunca automática.
pub fn reconciliar_sesion(
    conn: &Connection,
    sesion_id: &str,
    operador: &str,
    fin_utc: DateTime<Utc>,
    duracion_seg: u64,
) -> Result<FinSesion> {
    let (estado, pc, tarifa): (String, String, Tarifa) = conn
        .query_row(
            "SELECT s.estado, s.pc_id, s.tarifa_precio, s.tarifa_bloque, s.tarifa_tolerancia,
                    s.tarifa_minimo
             FROM sesiones s WHERE s.id = ?1",
            params![sesion_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    tarifa_de_columnas(
                        r.get::<_, i64>(2)? as u32,
                        r.get::<_, i64>(3)? as u32,
                        r.get::<_, i64>(4)? as u32,
                        r.get::<_, i64>(5)? as u32,
                    ),
                ))
            },
        )
        .map_err(|_| Error::NoEncontrado(format!("sesión {sesion_id}")))?;
    if estado != "interrumpida" {
        return Err(Error::Conflicto(format!(
            "sesión {sesion_id} no está interrumpida (estado: {estado})"
        )));
    }
    let consumo = calcular_segundos(&tarifa, true, duracion_seg);
    let tx = conn.unchecked_transaction()?;
    let n = tx.execute(
        "UPDATE sesiones SET estado = 'reconciliada', fin = ?2, duracion_final_seg = ?3,
             duracion_acreditada_seg = ?3, bloques = ?4, importe_ves = ?5, operador_fin = ?6,
             actualizado_en = ?7
         WHERE id = ?1 AND estado = 'interrumpida'",
        params![
            sesion_id,
            ts_a_texto(&fin_utc),
            duracion_seg as i64,
            consumo.bloques as i64,
            consumo.importe_ves as i64,
            operador,
            ts_a_texto(&Utc::now())
        ],
    )?;
    if n == 0 {
        return Err(Error::Conflicto("la sesión cambió de estado mientras se reconciliaba".into()));
    }
    registrar_evento_tx(
        &tx,
        operador,
        "sesion_reconciliada",
        Some(&format!(
            "{{\"sesion\":\"{sesion_id}\",\"pc\":\"{pc}\",\"duracion_seg\":{duracion_seg},\"importe_ves\":{}}}",
            consumo.importe_ves
        )),
    )?;
    tx.commit()?;
    let s = sesion_por_id(conn, sesion_id)?.ok_or_else(|| Error::NoEncontrado(sesion_id.into()))?;
    Ok(FinSesion {
        sesion: s,
        importe_final_ves: consumo.importe_ves,
        bloques: consumo.bloques,
        duracion_seg,
        repetida: false,
    })
}

/// Lista las sesiones interrumpidas pendientes de reconciliación.
pub fn interrumpidas(conn: &Connection) -> Result<Vec<SesionHistorial>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.pc_id, COALESCE(p.nombre, s.pc_id), s.inicio, COALESCE(s.fin, s.inicio),
                COALESCE(s.duracion_final_seg, s.duracion_acreditada_seg), s.bloques,
                COALESCE(s.importe_ves, 0), s.tarifa_precio, s.tarifa_bloque,
                s.tarifa_tolerancia, s.tarifa_minimo, s.operador_inicio, s.operador_fin, s.estado
         FROM sesiones s LEFT JOIN pcs p ON p.id = s.pc_id
         WHERE s.estado = 'interrumpida' ORDER BY s.inicio DESC",
    )?;
    let filas = stmt
        .query_map([], |r| {
            Ok(SesionHistorial {
                id: r.get(0)?,
                pc_id: r.get(1)?,
                pc_nombre: r.get(2)?,
                inicio: texto_a_ts(&r.get::<_, String>(3)?),
                fin: texto_a_ts(&r.get::<_, String>(4)?),
                duracion_seg: r.get::<_, i64>(5)? as u64,
                bloques: r.get::<_, Option<i64>>(6)?.unwrap_or(0) as u32,
                importe_ves: r.get::<_, Option<i64>>(7)?.unwrap_or(0) as u32,
                tarifa: tarifa_a_dto(&tarifa_de_columnas(
                    r.get::<_, i64>(8)? as u32,
                    r.get::<_, i64>(9)? as u32,
                    r.get::<_, i64>(10)? as u32,
                    r.get::<_, i64>(11)? as u32,
                )),
                operador_inicio: r.get(12)?,
                operador_fin: r.get(13)?,
                estado: EstadoSesion::Interrumpida,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(filas)
}

/// Lista eventos de auditoría recientes (máx. 100).
pub fn eventos_recientes(conn: &Connection) -> Result<Vec<ciber_protocolo::EventoAuditoria>> {
    let mut stmt = conn.prepare(
        "SELECT id, ts, actor, accion, detalle FROM eventos ORDER BY id DESC LIMIT 100",
    )?;
    let filas = stmt
        .query_map([], |r| {
            Ok(ciber_protocolo::EventoAuditoria {
                id: r.get(0)?,
                ts: texto_a_ts(&r.get::<_, String>(1)?),
                actor: r.get(2)?,
                accion: r.get(3)?,
                detalle: r.get(4)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(filas)
}

/// Actualiza el nombre visible de una PC (admin). No cambia el id.
pub fn renombrar_pc(conn: &Connection, pc_id: &str, nombre: &str, actor: &str) -> Result<()> {
    let nombre = nombre.trim();
    if nombre.is_empty() || nombre.chars().count() > 60 {
        return Err(Error::Invalido(
            "nombre de PC vacío o mayor de 60 caracteres".into(),
        ));
    }
    let n = conn.execute(
        "UPDATE pcs SET nombre = ?2 WHERE id = ?1",
        params![pc_id, nombre],
    )?;
    if n == 0 {
        return Err(Error::NoEncontrado(format!("PC {pc_id}")));
    }
    registrar_evento(
        conn,
        actor,
        "pc_renombrada",
        Some(&format!("{{\"pc\":\"{pc_id}\",\"nombre\":\"{}\"}}", nombre.replace('"', "'"))),
    )?;
    Ok(())
}

/// Revoca el token del agente de una PC (admin): la PC deja de poder latir
/// hasta re-enrolar. No borra la PC ni sus sesiones.
pub fn revocar_token_pc(conn: &Connection, pc_id: &str, actor: &str) -> Result<()> {
    let n = conn.execute("UPDATE agentes SET revocado = 1 WHERE pc_id = ?1", params![pc_id])?;
    if n == 0 {
        return Err(Error::NoEncontrado(format!("sin agente enrolado para {pc_id}")));
    }
    registrar_evento(conn, actor, "agente_revocado", Some(pc_id))?;
    Ok(())
}

/// Registra un evento de auditoría.
pub fn registrar_evento(conn: &Connection, actor: &str, accion: &str, detalle: Option<&str>) -> Result<()> {
    conn.execute(
        "INSERT INTO eventos (ts, actor, accion, detalle) VALUES (?1, ?2, ?3, ?4)",
        params![ts_a_texto(&Utc::now()), actor, accion, detalle],
    )?;
    Ok(())
}

fn registrar_evento_tx(tx: &rusqlite::Transaction<'_>, actor: &str, accion: &str, detalle: Option<&str>) -> Result<()> {
    tx.execute(
        "INSERT INTO eventos (ts, actor, accion, detalle) VALUES (?1, ?2, ?3, ?4)",
        params![ts_a_texto(&Utc::now()), actor, accion, detalle],
    )?;
    Ok(())
}

/// Carga la sesión abierta (activa o interrumpida) de una PC, si hay.
fn sesion_abierta(conn: &Connection, pc_id: &str) -> Result<Option<SesionResumen>> {
    struct Fila {
        id: String,
        pc_id: String,
        inicio: DateTime<Utc>,
        acreditada: u64,
        tarifa: Tarifa,
        interrumpida: bool,
    }
    let f: Option<Fila> = conn
        .query_row(
            "SELECT id, pc_id, inicio, duracion_acreditada_seg, tarifa_precio, tarifa_bloque,
                    tarifa_tolerancia, tarifa_minimo, estado
             FROM sesiones WHERE pc_id = ?1 AND estado IN ('activa','interrumpida') LIMIT 1",
            params![pc_id],
            |r| {
                Ok(Fila {
                    id: r.get(0)?,
                    pc_id: r.get(1)?,
                    inicio: texto_a_ts(&r.get::<_, String>(2)?),
                    acreditada: r.get::<_, i64>(3)? as u64,
                    tarifa: tarifa_de_columnas(
                        r.get::<_, i64>(4)? as u32,
                        r.get::<_, i64>(5)? as u32,
                        r.get::<_, i64>(6)? as u32,
                        r.get::<_, i64>(7)? as u32,
                    ),
                    interrumpida: r.get::<_, String>(8)? == "interrumpida",
                })
            },
        )
        .optional()?;
    let Some(f) = f else { return Ok(None) };
    let consumo = calcular_segundos(&f.tarifa, true, f.acreditada);
    Ok(Some(SesionResumen {
        id: f.id,
        pc_id: f.pc_id,
        inicio: f.inicio,
        duracion_acreditada_seg: f.acreditada,
        bloques: consumo.bloques,
        importe_ves: consumo.importe_ves,
        tarifa: tarifa_a_dto(&f.tarifa),
        interrumpida: f.interrumpida,
    }))
}

/// Estado actual de todas las PCs (ordenadas por id).
///
/// Regla: si hay sesión abierta → EnUso/Interrumpida. Si no, Disponible solo
/// si el último latido es reciente; si no, Desconectada.
pub fn listar_pcs(conn: &Connection, ahora: DateTime<Utc>) -> Result<Vec<Pc>> {
    let mut stmt = conn.prepare(
        "SELECT id, nombre, ultimo_latido, usuario_interactivo, interfaz_lista FROM pcs ORDER BY id",
    )?;
    let filas: Vec<(String, String, Option<String>, Option<i64>, Option<i64>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut out = Vec::with_capacity(filas.len());
    for (id, nombre, latido, usuario_int, interfaz) in filas {
        let latido_ts = latido.as_deref().map(texto_a_ts);
        let sesion = sesion_abierta(conn, &id)?;
        let reciente = latido_ts
            .map(|t| (ahora - t).num_seconds() <= LATIDO_MAX_SEG)
            .unwrap_or(false);
        let servicio_conectado = reciente;
        let usuario_interactivo = reciente && usuario_int == Some(1);
        let interfaz_lista = reciente && interfaz == Some(1);
        let estado = match &sesion {
            Some(s) if s.interrumpida => EstadoPc::Interrumpida,
            Some(_) => EstadoPc::EnUso,
            None => {
                if !reciente {
                    EstadoPc::Desconectada
                } else if interfaz_lista && usuario_interactivo {
                    EstadoPc::Disponible
                } else {
                    // El servicio late pero el puesto no está listo (sin
                    // usuario interactivo o sin interfaz confirmada).
                    EstadoPc::SinInterfaz
                }
            }
        };
        out.push(Pc {
            id,
            nombre,
            estado,
            ultimo_latido: latido_ts,
            sesion_activa: sesion,
            servicio_conectado,
            usuario_interactivo,
            interfaz_lista,
        });
    }
    Ok(out)
}

/// Resultado de iniciar sesión.
pub struct InicioSesion {
    pub sesion: SesionResumen,
    pub repetida: bool,
}

/// Inicia una sesión para una PC. Idempotente por `idempotency_key`.
pub fn iniciar_sesion(
    conn: &Connection,
    pc_id: &str,
    operador: &str,
    idempotency_key: &str,
    ahora: DateTime<Utc>,
) -> Result<InicioSesion> {
    // 1) ¿Ya se procesó esta clave? Devuelve la sesión correspondiente.
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM sesiones WHERE idempotencia_inicio = ?1",
            params![idempotency_key],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        let s = sesion_por_id(conn, &id)?.ok_or(Error::NoEncontrado(id.clone()))?;
        return Ok(InicioSesion { sesion: s, repetida: true });
    }

    // 2) PC existente.
    let existe: Option<i64> = conn
        .query_row("SELECT 1 FROM pcs WHERE id = ?1", params![pc_id], |r| r.get(0))
        .optional()?;
    if existe.is_none() {
        return Err(Error::NoEncontrado(format!("PC {pc_id}")));
    }

    // 2b) Fase 11: la PC debe estar realmente LISTA (servicio con latido
    // reciente + usuario interactivo + interfaz de puesto confirmada). No basta
    // con que el servicio del agente esté conectado.
    let (latido, usuario_int, interfaz): (Option<String>, Option<i64>, Option<i64>) = conn
        .query_row(
            "SELECT ultimo_latido, usuario_interactivo, interfaz_lista FROM pcs WHERE id = ?1",
            params![pc_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .unwrap_or((None, None, None));
    let reciente = latido
        .as_deref()
        .map(texto_a_ts)
        .map(|t| (ahora - t).num_seconds() <= LATIDO_MAX_SEG)
        .unwrap_or(false);
    if !(reciente && usuario_int == Some(1) && interfaz == Some(1)) {
        return Err(Error::Conflicto(format!(
            "la PC {pc_id} no está lista: se requiere servicio conectado, usuario interactivo e interfaz de puesto confirmada"
        )));
    }

    // 3) Una sola sesión abierta por PC (además del índice único parcial).
    if sesion_abierta(conn, pc_id)?.is_some() {
        return Err(Error::Conflicto(format!("la PC {pc_id} ya tiene una sesión abierta")));
    }

    // 4) Tarifa vigente congelada al iniciar.
    let tarifa = tarifa_vigente(conn)?;
    let id = format!("ses-{}", nuevo_id());
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO sesiones (id, pc_id, inicio, duracion_acreditada_seg, tarifa_precio,
             tarifa_bloque, tarifa_tolerancia, tarifa_minimo, estado, operador_inicio,
             idempotencia_inicio, actualizado_en)
         VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?7, 'activa', ?8, ?9, ?3)",
        params![
            id,
            pc_id,
            ts_a_texto(&ahora),
            tarifa.precio_bloque_ves,
            tarifa.minutos_bloque,
            tarifa.tolerancia_min,
            tarifa.minimo_ves,
            operador,
            idempotency_key
        ],
    )?;
    registrar_evento_tx(&tx, operador, "sesion_iniciada", Some(&format!("{{\"pc\":\"{pc_id}\",\"sesion\":\"{id}\"}}")))?;
    tx.commit()?;
    let s = sesion_por_id(conn, &id)?.ok_or(Error::NoEncontrado(id.clone()))?;
    Ok(InicioSesion { sesion: s, repetida: false })
}

fn sesion_por_id(conn: &Connection, id: &str) -> Result<Option<SesionResumen>> {
    struct Fila {
        id: String,
        pc_id: String,
        inicio: DateTime<Utc>,
        acreditada: u64,
        tarifa: Tarifa,
        interrumpida: bool,
    }
    let f: Option<Fila> = conn
        .query_row(
            "SELECT id, pc_id, inicio, duracion_acreditada_seg, tarifa_precio, tarifa_bloque,
                    tarifa_tolerancia, tarifa_minimo, estado
             FROM sesiones WHERE id = ?1",
            params![id],
            |r| {
                Ok(Fila {
                    id: r.get(0)?,
                    pc_id: r.get(1)?,
                    inicio: texto_a_ts(&r.get::<_, String>(2)?),
                    acreditada: r.get::<_, i64>(3)? as u64,
                    tarifa: tarifa_de_columnas(
                        r.get::<_, i64>(4)? as u32,
                        r.get::<_, i64>(5)? as u32,
                        r.get::<_, i64>(6)? as u32,
                        r.get::<_, i64>(7)? as u32,
                    ),
                    interrumpida: r.get::<_, String>(8)? == "interrumpida",
                })
            },
        )
        .optional()?;
    Ok(f.map(|f| {
        let c = calcular_segundos(&f.tarifa, true, f.acreditada);
        SesionResumen {
            id: f.id,
            pc_id: f.pc_id,
            inicio: f.inicio,
            duracion_acreditada_seg: f.acreditada,
            bloques: c.bloques,
            importe_ves: c.importe_ves,
            tarifa: tarifa_a_dto(&f.tarifa),
            interrumpida: f.interrumpida,
        }
    }))
}

/// Resultado de finalizar una sesión.
pub struct FinSesion {
    pub sesion: SesionResumen,
    pub importe_final_ves: u32,
    pub bloques: u32,
    pub duracion_seg: u64,
    pub repetida: bool,
}

/// Finaliza una sesión. Idempotente: si ya está cerrada, devuelve el mismo
/// resultado (sin recalcular). `duracion_seg` la aporta el servidor (reloj
/// monotónico convertido); nunca el cliente.
pub fn finalizar_sesion(
    conn: &Connection,
    sesion_id: &str,
    operador: &str,
    idempotency_key: &str,
    duracion_seg_servidor: u64,
) -> Result<FinSesion> {
    // Repetición: misma clave de fin ya aplicada.
    if let Some(row) = conn
        .query_row(
            "SELECT id, estado, duracion_final_seg, bloques, importe_ves FROM sesiones
             WHERE id = ?1",
            params![sesion_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                ))
            },
        )
        .optional()?
    {
        let (id, estado, dur, blo, imp) = row;
        if estado == "cerrada" || estado == "reconciliada" {
            let s = sesion_por_id(conn, &id)?.ok_or(Error::NoEncontrado(id.clone()))?;
            return Ok(FinSesion {
                sesion: s,
                importe_final_ves: imp.unwrap_or(0) as u32,
                bloques: blo.unwrap_or(0) as u32,
                duracion_seg: dur.unwrap_or(0) as u64,
                repetida: true,
            });
        }
        // Sesión activa: cerrar de verdad (la transacción decide quién gana).
        let tarifa: Tarifa = {
            let (p, b, t, m) = conn.query_row(
                "SELECT tarifa_precio, tarifa_bloque, tarifa_tolerancia, tarifa_minimo
                 FROM sesiones WHERE id = ?1",
                params![sesion_id],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)),
            )?;
            tarifa_de_columnas(p as u32, b as u32, t as u32, m as u32)
        };
        let consumo = calcular_segundos(&tarifa, true, duracion_seg_servidor);
        let tx = conn.unchecked_transaction()?;
        // `WHERE estado = 'activa'` hace atómico el cierre concurrente: solo
        // una transacción pasa de activa a cerrada.
        let cambiadas = tx.execute(
            "UPDATE sesiones
             SET estado = 'cerrada', fin = ?2, duracion_final_seg = ?3, bloques = ?4,
                 importe_ves = ?5, duracion_acreditada_seg = ?3, operador_fin = ?6,
                 idempotencia_fin = ?7, actualizado_en = ?2
             WHERE id = ?1 AND estado = 'activa'",
            params![
                sesion_id,
                ts_a_texto(&Utc::now()),
                duracion_seg_servidor as i64,
                consumo.bloques as i64,
                consumo.importe_ves as i64,
                operador,
                idempotency_key
            ],
        )?;
        if cambiadas == 0 {
            // Otra transacción la cerró entre la lectura y el UPDATE.
            let s = sesion_por_id(conn, sesion_id)?.ok_or(Error::NoEncontrado(sesion_id.into()))?;
            return Err(Error::Conflicto(format!(
                "sesión {sesion_id} ya fue finalizada por otra operación (estado actual: {})",
                match s.interrumpida { true => "interrumpida", false => "cerrada" }
            )));
        }
        registrar_evento_tx(&tx, operador, "sesion_finalizada", Some(&format!(
            "{{\"sesion\":\"{sesion_id}\",\"duracion_seg\":{duracion_seg_servidor},\"importe_ves\":{}}}",
            consumo.importe_ves
        )))?;
        tx.commit()?;
        let s = sesion_por_id(conn, sesion_id)?.ok_or(Error::NoEncontrado(sesion_id.into()))?;
        return Ok(FinSesion {
            sesion: s,
            importe_final_ves: consumo.importe_ves,
            bloques: consumo.bloques,
            duracion_seg: duracion_seg_servidor,
            repetida: false,
        });
    }
    Err(Error::NoEncontrado(format!("sesión {sesion_id}")))
}

/// Marca como interrumpidas las sesiones activas cuya PC ya no responde
/// (arranque del servidor o barrido periódico). No factura tiempo extra.
pub fn marcar_interrumpidas_sin_latido(conn: &Connection, ahora: DateTime<Utc>) -> Result<usize> {
    let mut stmt = conn.prepare(
        "SELECT s.id, p.ultimo_latido FROM sesiones s JOIN pcs p ON p.id = s.pc_id
         WHERE s.estado = 'activa'",
    )?;
    let filas: Vec<(String, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut n = 0;
    for (id, latido) in filas {
        let ok = latido
            .as_deref()
            .map(|l| (ahora - texto_a_ts(l)).num_seconds() <= LATIDO_MAX_SEG)
            .unwrap_or(false);
        if !ok {
            conn.execute(
                "UPDATE sesiones SET estado = 'interrumpida', actualizado_en = ?2
                 WHERE id = ?1 AND estado = 'activa'",
                params![id, ts_a_texto(&ahora)],
            )?;
            n += 1;
        }
    }
    Ok(n)
}

/// Historial de sesiones cerradas/reconciliadas, filtrable por PC y rango.
pub fn historial(
    conn: &Connection,
    pc_id: Option<&str>,
    desde: Option<DateTime<Utc>>,
    hasta: Option<DateTime<Utc>>,
) -> Result<Vec<SesionHistorial>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.pc_id, COALESCE(p.nombre, s.pc_id), s.inicio, s.fin,
                COALESCE(s.duracion_final_seg, s.duracion_acreditada_seg), s.bloques, s.importe_ves,
                s.tarifa_precio, s.tarifa_bloque, s.tarifa_tolerancia, s.tarifa_minimo,
                s.operador_inicio, s.operador_fin, s.estado
         FROM sesiones s LEFT JOIN pcs p ON p.id = s.pc_id
         WHERE s.fin IS NOT NULL
           AND (?1 IS NULL OR s.pc_id = ?1)
           AND (?2 IS NULL OR s.inicio >= ?2)
           AND (?3 IS NULL OR s.inicio <= ?3)
         ORDER BY s.inicio DESC",
    )?;
    let pc_f = pc_id.map(|s| s.to_string());
    let desde_f = desde.map(|d| ts_a_texto(&d));
    let hasta_f = hasta.map(|d| ts_a_texto(&d));
    let filas = stmt
        .query_map(params![pc_f, desde_f, hasta_f], |r| {
            let estado: String = r.get(14)?;
            Ok(SesionHistorial {
                id: r.get(0)?,
                pc_id: r.get(1)?,
                pc_nombre: r.get(2)?,
                inicio: texto_a_ts(&r.get::<_, String>(3)?),
                fin: texto_a_ts(&r.get::<_, String>(4)?),
                duracion_seg: r.get::<_, i64>(5)? as u64,
                bloques: r.get::<_, Option<i64>>(6)?.unwrap_or(0) as u32,
                importe_ves: r.get::<_, Option<i64>>(7)?.unwrap_or(0) as u32,
                tarifa: tarifa_a_dto(&tarifa_de_columnas(
                    r.get::<_, i64>(8)? as u32,
                    r.get::<_, i64>(9)? as u32,
                    r.get::<_, i64>(10)? as u32,
                    r.get::<_, i64>(11)? as u32,
                )),
                operador_inicio: r.get(12)?,
                operador_fin: r.get(13)?,
                estado: match estado.as_str() {
                    "cerrada" => EstadoSesion::Cerrada,
                    "interrumpida" => EstadoSesion::Interrumpida,
                    "reconciliada" => EstadoSesion::Reconciliada,
                    "anulada" => EstadoSesion::Anulada,
                    _ => EstadoSesion::Activa,
                },
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(filas)
}

/// Duración acreditada de una sesión (segundos). Es la fuente que usa el
/// servidor al finalizar; el cliente nunca la envía.
pub fn duracion_acreditada(conn: &Connection, sesion_id: &str) -> Result<u64> {
    let d: Option<i64> = conn
        .query_row(
            "SELECT duracion_acreditada_seg FROM sesiones WHERE id = ?1",
            params![sesion_id],
            |r| r.get(0),
        )
        .optional()?;
    match d {
        Some(v) => Ok(v.max(0) as u64),
        None => Err(Error::NoEncontrado(format!("sesión {sesion_id}"))),
    }
}

/// Acredita tiempo verificado de una sesión (persistencia frecuente).
/// Solo suma si el valor nuevo es mayor que el acreditado (idempotente).
pub fn acreditar_tiempo(conn: &Connection, sesion_id: &str, segundos: u64) -> Result<()> {
    conn.execute(
        "UPDATE sesiones SET duracion_acreditada_seg = ?2, actualizado_en = ?3
         WHERE id = ?1 AND estado = 'activa' AND ?2 > duracion_acreditada_seg",
        params![sesion_id, segundos as i64, ts_a_texto(&Utc::now())],
    )?;
    Ok(())
}

/// Reloj monotónico del proceso: mide tramos de una sesión sin depender de la
/// hora de pared (que puede saltar por NTP). Guarda, por sesión, el instante
/// monotónico de la última acreditación y los segundos ya acreditados.
#[derive(Default)]
pub struct RelojSesiones {
    por_sesion: std::collections::HashMap<String, (std::time::Instant, u64)>,
}

impl RelojSesiones {
    /// Marca el arranque de una sesión (t=0).
    pub fn iniciar(&mut self, sesion_id: &str) {
        self.por_sesion
            .insert(sesion_id.to_string(), (std::time::Instant::now(), 0));
    }

    /// Devuelve los segundos acreditados nuevos desde el último punto, si
    /// pasó el intervalo mínimo (p. ej. 5 s). Si la sesión no estaba
    /// registrada, la registra desde ahora (no acredita el tiempo anterior
    /// no verificado).
    pub fn avanzar(&mut self, sesion_id: &str, min_intervalo_seg: u64) -> Option<u64> {
        let ahora = std::time::Instant::now();
        let e = self
            .por_sesion
            .entry(sesion_id.to_string())
            .or_insert((ahora, 0));
        let delta = ahora.duration_since(e.0).as_secs();
        if delta >= min_intervalo_seg {
            e.0 = ahora;
            e.1 = e.1.saturating_add(delta);
            Some(e.1)
        } else {
            None
        }
    }

    pub fn total(&self, sesion_id: &str) -> u64 {
        self.por_sesion.get(sesion_id).map(|x| x.1).unwrap_or(0)
    }

    pub fn olvidar(&mut self, sesion_id: &str) {
        self.por_sesion.remove(sesion_id);
    }
}

/// Aplica un heartbeat de agente: actualiza el latido y devuelve instrucción.
pub fn heartbeat_agente(
    conn: &Connection,
    pc_id: &str,
    _version: &str,
    ahora: DateTime<Utc>,
    ui_activa: Option<bool>,
    usuario_interactivo: Option<bool>,
    interfaz_lista: Option<bool>,
) -> Result<(Option<SesionResumen>, InstruccionAgente)> {
    let existe: Option<i64> = conn
        .query_row("SELECT 1 FROM pcs WHERE id = ?1", params![pc_id], |r| r.get(0))
        .optional()?;
    if existe.is_none() {
        return Err(Error::NoEncontrado(format!("PC {pc_id}")));
    }
    let a_int = |v: Option<bool>| v.map(|b| if b { 1i64 } else { 0i64 });
    conn.execute(
        "UPDATE pcs SET ultimo_latido = ?2, usuario_interactivo = ?3, interfaz_lista = ?4 WHERE id = ?1",
        params![
            pc_id,
            ts_a_texto(&ahora),
            a_int(usuario_interactivo),
            a_int(interfaz_lista)
        ],
    )?;
    // FASE 9: si el servicio reporta que NO hay interfaz de puesto activa en la
    // sesión interactiva (interfaz cerrada, cierre de sesión de Windows), la
    // sesión activa se marca interrumpida para que el panel la reconcilie sin
    // seguir facturando tiempo.
    if ui_activa == Some(false) || interfaz_lista == Some(false) {
        conn.execute(
            "UPDATE sesiones SET estado = 'interrumpida', actualizado_en = ?2
             WHERE pc_id = ?1 AND estado = 'activa'",
            params![pc_id, ts_a_texto(&ahora)],
        )?;
    }
    let sesion = sesion_abierta(conn, pc_id)?;
    // Política del cibercafé (opción A): sin sesión activa el cliente queda
    // BLOQUEADO (ventana de bloqueo en su PC). Con sesión activa se desbloquea;
    // si la sesión quedó interrumpida se mantiene el bloqueo hasta reconciliar.
    let instruccion = match &sesion {
        Some(s) if !s.interrumpida => InstruccionAgente::Desbloquear,
        Some(_) => InstruccionAgente::Bloquear,
        None => InstruccionAgente::Bloquear,
    };
    Ok((sesion, instruccion))
}

/// ID aleatorio corto para sesiones (no criptográfico: la sesión se protege
/// por la API; el token de admin sí usa CSPRNG).
fn nuevo_id() -> String {
    use rand::RngCore;
    let mut b = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

/// Solo para pruebas: deja la PC "lista" (latido futuro + usuario interactivo
/// + interfaz confirmada) para poder iniciar sesiones sin simular heartbeat.
#[doc(hidden)]
pub fn pc_lista_para_pruebas(conn: &Connection, pc: &str) {
    conn.execute(
        "UPDATE pcs SET ultimo_latido = '9999-12-31T23:59:59Z', usuario_interactivo = 1, interfaz_lista = 1 WHERE id = ?1",
        params![pc],
    )
    .unwrap();
}

// ===========================================================================
// Tests — persistencia, transacciones, idempotencia y sesión única por PC.
// ===========================================================================
#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = abrir_memoria().unwrap();
        asegurar_pc(&c, "PC-01", "PC-01").unwrap();
        asegurar_pc(&c, "PC-02", "PC-02").unwrap();
        pc_lista_para_pruebas(&c, "PC-01");
        pc_lista_para_pruebas(&c, "PC-02");
        c
    }

    #[test]
    fn migraciones_aplican_una_vez() {
        let c = abrir_memoria().unwrap();
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 5);
        // Aplicar de nuevo no falla ni duplica.
        migrar(&c).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM tarifas", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn tarifa_vigente_crea_por_defecto() {
        let c = conn();
        let t = tarifa_vigente(&c).unwrap();
        assert_eq!(t.precio_bloque_ves, 250);
        assert_eq!(t.minutos_bloque, 15);
        assert_eq!(t.tolerancia_min, 5);
    }

    #[test]
    fn cambiar_tarifa_valida_y_persiste() {
        let c = conn();
        let nueva = Tarifa { precio_bloque_ves: 300, minutos_bloque: 15, tolerancia_min: 5, minimo_ves: 300 };
        cambiar_tarifa(&c, &nueva, "admin").unwrap();
        assert_eq!(tarifa_vigente(&c).unwrap().precio_bloque_ves, 300);
        // inválida (bloque 0) se rechaza
        let mala = Tarifa { minutos_bloque: 0, ..nueva };
        assert!(cambiar_tarifa(&c, &mala, "admin").is_err());
    }

    #[test]
    fn iniciar_sesion_congela_tarifa_y_evita_dos_abiertas() {
        let c = conn();
        let ahora = Utc::now();
        let r1 = iniciar_sesion(&c, "PC-01", "admin", "k1", ahora).unwrap();
        assert!(!r1.repetida);
        // Segunda sesión en la misma PC → conflicto.
        let r2 = iniciar_sesion(&c, "PC-01", "admin", "k2", ahora);
        assert!(matches!(r2, Err(Error::Conflicto(_))));
        // Cambiar la tarifa no afecta la sesión ya iniciada.
        cambiar_tarifa(&c, &Tarifa { precio_bloque_ves: 500, minutos_bloque: 15, tolerancia_min: 5, minimo_ves: 500 }, "admin").unwrap();
        let s = sesion_abierta(&c, "PC-01").unwrap().unwrap();
        assert_eq!(s.tarifa.precio_bloque_ves, 250);
        // La PC-02 usa la tarifa nueva.
        let r3 = iniciar_sesion(&c, "PC-02", "admin", "k3", ahora).unwrap();
        assert_eq!(r3.sesion.tarifa.precio_bloque_ves, 500);
    }

    #[test]
    fn iniciar_es_idempotente() {
        let c = conn();
        let ahora = Utc::now();
        let a = iniciar_sesion(&c, "PC-01", "admin", "idem-1", ahora).unwrap();
        let b = iniciar_sesion(&c, "PC-01", "admin", "idem-1", ahora).unwrap();
        assert!(b.repetida);
        assert_eq!(a.sesion.id, b.sesion.id);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM sesiones", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn finalizar_calcula_importe_en_servidor() {
        let c = conn();
        let ahora = Utc::now();
        let r = iniciar_sesion(&c, "PC-01", "admin", "k1", ahora).unwrap();
        // 20:00 exacto → 250; 20:01 → 500.
        let f1 = finalizar_sesion(&c, &r.sesion.id, "admin", "fin-1", 20 * 60).unwrap();
        assert_eq!(f1.importe_final_ves, 250);
        assert_eq!(f1.bloques, 1);
        // Reintento con otra clave: devuelve lo mismo, no duplica.
        let f2 = finalizar_sesion(&c, &r.sesion.id, "admin", "fin-2", 9999).unwrap();
        assert!(f2.repetida);
        assert_eq!(f2.importe_final_ves, 250);
        assert_eq!(f2.duracion_seg, 20 * 60);
    }

    #[test]
    fn finalizar_dos_veces_en_sesion_nueva() {
        let c = conn();
        let ahora = Utc::now();
        let r = iniciar_sesion(&c, "PC-01", "admin", "k1", ahora).unwrap();
        let f = finalizar_sesion(&c, &r.sesion.id, "admin", "f1", 35 * 60 + 1).unwrap();
        assert_eq!(f.importe_final_ves, 750);
        assert_eq!(f.bloques, 3);
        // La PC queda libre para otra sesión.
        let r2 = iniciar_sesion(&c, "PC-01", "admin", "k2", ahora).unwrap();
        assert_ne!(r2.sesion.id, r.sesion.id);
    }

    #[test]
    fn estado_pc_segun_latido_y_sesion() {
        let c = conn();
        let ahora = Utc::now();
        c.execute("UPDATE pcs SET ultimo_latido = NULL, usuario_interactivo = NULL, interfaz_lista = NULL", []).unwrap();
        // Sin latido → Desconectada.
        let pcs = listar_pcs(&c, ahora).unwrap();
        assert!(pcs.iter().all(|p| p.estado == EstadoPc::Desconectada));
        // Latido reciente → Disponible.
        heartbeat_agente(&c, "PC-01", "0.1", ahora, Some(true), Some(true), Some(true)).unwrap();
        let p1 = listar_pcs(&c, ahora).unwrap().into_iter().find(|p| p.id == "PC-01").unwrap();
        assert_eq!(p1.estado, EstadoPc::Disponible);
        // Con sesión → EnUso.
        iniciar_sesion(&c, "PC-01", "admin", "k1", ahora).unwrap();
        let p1 = listar_pcs(&c, ahora).unwrap().into_iter().find(|p| p.id == "PC-01").unwrap();
        assert_eq!(p1.estado, EstadoPc::EnUso);
        // Latido viejo sin sesión → Desconectada.
        let viejo = ahora - chrono::Duration::seconds(LATIDO_MAX_SEG + 10);
        c.execute("UPDATE pcs SET ultimo_latido = ?1 WHERE id = 'PC-02'", params![ts_a_texto(&viejo)]).unwrap();
        let p2 = listar_pcs(&c, ahora).unwrap().into_iter().find(|p| p.id == "PC-02").unwrap();
        assert_eq!(p2.estado, EstadoPc::Desconectada);
    }

    #[test]
    fn barrido_marca_interrumpidas_sin_latido() {
        let c = conn();
        let ahora = Utc::now();
        heartbeat_agente(&c, "PC-01", "0.1", ahora, Some(true), Some(true), Some(true)).unwrap();
        iniciar_sesion(&c, "PC-01", "admin", "k1", ahora).unwrap();
        // PC deja de latir.
        let viejo = ahora - chrono::Duration::seconds(LATIDO_MAX_SEG + 10);
        c.execute("UPDATE pcs SET ultimo_latido = ?1 WHERE id = 'PC-01'", params![ts_a_texto(&viejo)]).unwrap();
        let n = marcar_interrumpidas_sin_latido(&c, ahora).unwrap();
        assert_eq!(n, 1);
        let p1 = listar_pcs(&c, ahora).unwrap().into_iter().find(|p| p.id == "PC-01").unwrap();
        assert_eq!(p1.estado, EstadoPc::Interrumpida);
        // No se factura tiempo extra: la sesión conserva 0 s acreditados.
        assert_eq!(p1.sesion_activa.unwrap().duracion_acreditada_seg, 0);
    }

    #[test]
    fn historial_y_filtros() {
        let c = conn();
        let ahora = Utc::now();
        let r1 = iniciar_sesion(&c, "PC-01", "admin", "k1", ahora).unwrap();
        finalizar_sesion(&c, &r1.sesion.id, "admin", "f1", 15 * 60).unwrap();
        let r2 = iniciar_sesion(&c, "PC-02", "admin", "k2", ahora).unwrap();
        finalizar_sesion(&c, &r2.sesion.id, "admin", "f2", 21 * 60).unwrap();
        let h = historial(&c, None, None, None).unwrap();
        assert_eq!(h.len(), 2);
        let h1 = historial(&c, Some("PC-01"), None, None).unwrap();
        assert_eq!(h1.len(), 1);
        assert_eq!(h1[0].importe_ves, 250);
        let h2 = historial(&c, Some("PC-02"), None, None).unwrap();
        assert_eq!(h2[0].importe_ves, 500);
    }

    #[test]
    fn heartbeat_devuelve_instruccion() {
        let c = conn();
        let ahora = Utc::now();
        let (s, i) = heartbeat_agente(&c, "PC-01", "0.1", ahora, Some(true), Some(true), Some(true)).unwrap();
        assert!(s.is_none());
        assert_eq!(i, InstruccionAgente::Bloquear);
        iniciar_sesion(&c, "PC-01", "admin", "k1", ahora).unwrap();
        let (s, i) = heartbeat_agente(&c, "PC-01", "0.1", ahora, Some(true), Some(true), Some(true)).unwrap();
        assert!(s.is_some());
        assert_eq!(i, InstruccionAgente::Desbloquear);
    }

    #[test]
    fn heartbeat_sin_ui_marca_interrumpida_y_no_sigue_facturando() {
        let c = conn();
        let ahora = Utc::now();
        heartbeat_agente(&c, "PC-01", "0.1", ahora, Some(true), Some(true), Some(true)).unwrap();
        iniciar_sesion(&c, "PC-01", "admin", "k1", ahora).unwrap();
        // Con interfaz activa la sesión sigue activa → Desbloquear.
        let (s, i) = heartbeat_agente(&c, "PC-01", "0.1", ahora, Some(true), Some(true), Some(true)).unwrap();
        assert!(s.is_some());
        assert_eq!(i, InstruccionAgente::Desbloquear);
        // Sin interfaz (ventana cerrada / cierre de sesión) → interrumpida y bloqueo.
        let (s, i) = heartbeat_agente(&c, "PC-01", "0.1", ahora, Some(false), Some(true), Some(false)).unwrap();
        let s = s.expect("sesión abierta");
        assert!(s.interrumpida);
        assert_eq!(i, InstruccionAgente::Bloquear);
        let p1 = listar_pcs(&c, ahora).unwrap().into_iter().find(|p| p.id == "PC-01").unwrap();
        assert_eq!(p1.estado, EstadoPc::Interrumpida);
        // Al volver la interfaz NO se desbloquea sola: sigue interrumpida hasta reconciliar.
        let (s, i) = heartbeat_agente(&c, "PC-01", "0.1", ahora, Some(true), Some(true), Some(true)).unwrap();
        assert!(s.unwrap().interrumpida);
        assert_eq!(i, InstruccionAgente::Bloquear);
    }

    #[test]
    fn pc_inexistente_no_inicia_sesion() {
        let c = conn();
        let r = iniciar_sesion(&c, "PC-99", "admin", "k", Utc::now());
        assert!(matches!(r, Err(Error::NoEncontrado(_))));
    }
}
