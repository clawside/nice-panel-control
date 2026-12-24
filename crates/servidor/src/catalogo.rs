//! Catálogo local de productos (fase 7).
//!
//! - Fuente: un `catalogo.xlsx` en la carpeta de datos de la PC principal
//!   (columnas mínimas: Código, Descripción, Precio (Bs.); el mapeo de
//!   columnas se puede configurar si los encabezados reales son otros).
//! - Lectura XLSX nativa con `calamine` (no requiere Microsoft Excel).
//! - Importación atómica: se valida todo primero y sólo si hay al menos un
//!   producto válido y sin duplicados se reemplaza el catálogo, dentro de una
//!   transacción. Si el archivo está dañado, bloqueado o incompleto se conserva
//!   el último catálogo válido.
//! - El precio del catálogo sólo se usa al agregar consumos: cada línea de
//!   `consumos` guarda su propio precio y nombre (nunca se reescribe hacia
//!   atrás).
//! - Cambios detectados solos: se compara el SHA-256 del archivo contra el de
//!   la última importación válida; el sondeo periódico y «Actualizar
//!   catálogo» reutilizan la misma función.

use crate::db::{Error, Result};
use chrono::{DateTime, Utc};
use ciber_protocolo::{
    CatalogoColumnas, CatalogoEstado, CatalogoProducto, EscanearResp, ErrorCatalogo,
};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Máximo de filas aceptadas en un archivo (defensa contra archivos basura).
pub const MAX_FILAS: usize = 50_000;
/// Máximo de errores detallados que se devuelven al panel.
pub const MAX_ERRORES: usize = 200;
/// Tamaño máximo del archivo (20 MB).
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;
/// Columnas máximas de la hoja (complejidad acotada).
pub const MAX_COLUMNAS: usize = 64;

/// Valida formato/ruta antes de leer: solo `.xlsx` (no .xls, .xlsm, .csv…).
fn validar_formato_ruta(ruta: &Path, tamano: u64) -> Option<String> {
    let ext = ruta
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "xlsx" {
        return Some(format!(
            "formato no autorizado «{}»: solo se admite un libro Excel .xlsx (no .xls, .xlsm, .csv ni otros)",
            if ext.is_empty() { "(sin extensión)" } else { ruta.extension().and_then(|e| e.to_str()).unwrap_or("") }
        ));
    }
    if tamano > MAX_BYTES {
        return Some(format!(
            "el archivo pesa {} MB (máx. {} MB)",
            tamano / 1024 / 1024,
            MAX_BYTES / 1024 / 1024
        ));
    }
    None
}

fn ahora() -> DateTime<Utc> {
    Utc::now()
}

/// Normaliza el encabezado: minúsculas, sin acentos ni signos.
fn normalizar(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            _ => c,
        })
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// Detecta el índice de columna (0-based) de cada campo a partir de los
/// encabezados. Se llama al importar cuando no hay mapeo configurado.
fn auto_mapeo(encabezados: &[String]) -> CatalogoColumnas {
    let mut col = CatalogoColumnas {
        codigo: 0,
        descripcion: 1,
        precio: 2,
    };
    for (i, h) in encabezados.iter().enumerate() {
        let n = normalizar(h);
        if n.contains("codigo") || n == "sku" || n == "barcode" || n == "ean" || n == "clave" {
            col.codigo = i;
        } else if n.contains("descripcion")
            || n.contains("nombre")
            || n.contains("producto")
            || n.contains("detalle")
        {
            col.descripcion = i;
        } else if n.contains("precio") || n.contains("pvp") || n.contains("valor") || n == "bs" {
            col.precio = i;
        }
    }
    col
}

/// Convierte el contenido de una celda en texto (sin `.0` en números).
fn texto_celda(c: &calamine::Data) -> String {
    use calamine::Data as D;
    match c {
        D::Empty => String::new(),
        D::String(s) => s.trim().to_string(),
        D::Float(f) => {
            if f.fract() == 0.0 {
                format!("{f:.0}")
            } else {
                format!("{f}")
            }
        }
        D::Int(i) => i.to_string(),
        D::Bool(b) => b.to_string(),
        D::DateTime(d) => d.to_string(),
        D::DateTimeIso(s) | D::DurationIso(s) => s.trim().to_string(),
        D::Error(e) => format!("{e:?}"),
    }
}

/// Precio en **céntimos** (entero exacto, dos decimales). Acepta formatos
/// habituales: "1500", "1.500", "Bs. 1.500", "120,50", "120.50",
/// "1.234,56" y "1,234.56". Nunca usa float: el resultado es el entero de
/// céntimos (Bs. 120,50 → 12050). Si hay más de dos decimales o el formato es
/// ambiguo/inválido devuelve None (no se redondea dinero en silencio).
fn parse_precio(s: &str) -> Option<u32> {
    let t: String = s
        .trim()
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .collect();
    if t.is_empty() || t.ends_with('.') || t.ends_with(',') {
        return None;
    }
    let last_dot = t.rfind('.');
    let last_com = t.rfind(',');
    let (int_txt, dec_txt): (String, Option<String>) = match (last_dot, last_com) {
        (None, None) => (t.clone(), None),
        (Some(pos), None) => {
            // Solo puntos: ¿miles, decimal o inválido?
            let partes: Vec<&str> = t.split('.').collect();
            let es_miles = partes.len() >= 2
                && partes.iter().skip(1).all(|g| g.len() == 3)
                && partes[0].len() <= 3
                && !partes[0].is_empty();
            if es_miles {
                (t.replace('.', ""), None)
            } else if partes.len() == 2 && !partes[0].is_empty() {
                (partes[0].to_string(), Some(partes[1].to_string()))
            } else {
                return None;
            }
        }
        (None, Some(pos)) => {
            let partes: Vec<&str> = t.split(',').collect();
            let es_miles = partes.len() >= 2
                && partes.iter().skip(1).all(|g| g.len() == 3)
                && partes[0].len() <= 3
                && !partes[0].is_empty();
            if es_miles {
                (t.replace(',', ""), None)
            } else if partes.len() == 2 && !partes[0].is_empty() {
                (partes[0].to_string(), Some(partes[1].to_string()))
            } else {
                return None;
            }
        }
        (Some(pd), Some(pc)) => {
            // Ambos separadores: el último es el decimal; el otro, miles.
            let (dec_sep, mil_sep) = if pd > pc { ('.', ',') } else { (',', '.') };
            let mut it = t.splitn(2, dec_sep);
            let ent = it.next().unwrap_or("");
            let dec = it.next().unwrap_or("");
            let ent_sin = ent.replace(mil_sep, "");
            // Validar agrupación de miles: 1-3 dígitos y luego grupos de 3.
            let grupos: Vec<&str> = ent.split(mil_sep).collect();
            if grupos.is_empty()
                || grupos[0].is_empty()
                || grupos[0].len() > 3
                || grupos.iter().skip(1).any(|g| g.len() != 3)
            {
                return None;
            }
            (ent_sin, Some(dec.to_string()))
        }
    };
    if int_txt.is_empty() || !int_txt.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let dec = match dec_txt {
        None => 0u32,
        Some(d) => {
            if d.is_empty() || d.len() > 2 || !d.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            if d.len() == 1 {
                d.parse::<u32>().ok()? * 10
            } else {
                d.parse::<u32>().ok()?
            }
        }
    };
    let entero = int_txt.parse::<u64>().ok()?;
    let centavos = entero.checked_mul(100)?.checked_add(dec as u64)?;
    if centavos == 0 || centavos > 1_000_000_000 {
        return None;
    }
    Some(centavos as u32)
}

/// Código de producto tal cual (preserva ceros iniciales; como texto).
fn limpiar_codigo(s: &str) -> String {
    s.trim().to_string()
}

#[derive(Debug, Clone)]
pub struct ProductoLeido {
    pub codigo: String,
    pub descripcion: String,
    pub precio_centavos: u32,
}

#[derive(Debug, Clone)]
pub struct LecturaXlsx {
    pub productos: Vec<ProductoLeido>,
    pub errores: Vec<ErrorCatalogo>,
    pub encabezados: Vec<String>,
    /// Mapeo efectivamente usado.
    pub mapeo: CatalogoColumnas,
}

/// Lee un XLSX desde bytes y valida sus filas.
pub fn leer_xlsx(bytes: &[u8], mapeo: Option<CatalogoColumnas>) -> std::result::Result<LecturaXlsx, String> {
    use calamine::{open_workbook_auto_from_rs, Data, Reader};
    if bytes.len() < 4 || &bytes[..2] != b"PK" {
        return Err("el archivo no es un libro .xlsx válido (formato no autorizado o dañado)".into());
    }
    let cursor = std::io::Cursor::new(bytes.to_vec());
    let mut wb = open_workbook_auto_from_rs(cursor)
        .map_err(|e| format!("no se pudo abrir el archivo XLSX: {e}"))?;
    let nombres = wb.sheet_names().to_vec();
    if nombres.is_empty() {
        return Err("el archivo no tiene hojas".into());
    }
    // Preferimos una hoja llamada "catalogo"/"productos"; si no, la primera.
    let hoja = nombres
        .iter()
        .find(|n| {
            let x = normalizar(n);
            x.contains("catalogo") || x.contains("producto")
        })
        .cloned()
        .unwrap_or_else(|| nombres[0].clone());
    let rango = wb
        .worksheet_range(&hoja)
        .map_err(|e| format!("no se pudo leer la hoja «{hoja}»: {e}"))?;
    if rango.width() > MAX_COLUMNAS {
        return Err(format!(
            "la hoja tiene {} columnas (máx. {MAX_COLUMNAS}); divida o simplifique el Excel",
            rango.width()
        ));
    }
    if rango.height() > MAX_FILAS + 1 {
        return Err(format!(
            "la hoja tiene {} filas (máx. {MAX_FILAS} productos)",
            rango.height().saturating_sub(1)
        ));
    }

    let mut filas = rango.rows();
    let primera = match filas.next() {
        Some(r) => r,
        None => return Err("la hoja está vacía".into()),
    };
    let encabezados: Vec<String> = primera.iter().map(texto_celda).collect();
    if encabezados.iter().all(|h| h.trim().is_empty()) {
        return Err("la primera fila no tiene encabezados".into());
    }
    let mapeo = mapeo.unwrap_or_else(|| auto_mapeo(&encabezados));
    if mapeo.codigo == mapeo.descripcion || mapeo.codigo == mapeo.precio || mapeo.descripcion == mapeo.precio {
        return Err("el mapeo de columnas está repetido: Código, Descripción y Precio deben ser columnas distintas".into());
    }

    let mut productos: Vec<ProductoLeido> = Vec::new();
    let mut errores: Vec<ErrorCatalogo> = Vec::new();
    let mut vistos: HashMap<String, u32> = HashMap::new();
    // Fila 2 del Excel (índice 1) es el primer producto.
    let mut num_fila = 2u32;

    for fila in filas {
        // Filas completamente vacías se ignoran (normales al final de la hoja).
        if fila.iter().all(|c| matches!(c, Data::Empty) || texto_celda(c).is_empty()) {
            num_fila += 1;
            continue;
        }
        if productos.len() + errores.len() >= MAX_FILAS {
            errores.push(ErrorCatalogo {
                fila: num_fila,
                codigo: String::new(),
                motivo: format!("se superó el máximo de {MAX_FILAS} filas; el resto se ignoró"),
            });
            break;
        }
        let codigo = fila.get(mapeo.codigo).map(texto_celda).unwrap_or_default();
        let descripcion = fila.get(mapeo.descripcion).map(texto_celda).unwrap_or_default();
        let precio_txt = fila.get(mapeo.precio).map(texto_celda).unwrap_or_default();
        let codigo = limpiar_codigo(&codigo);

        if codigo.is_empty() {
            errores.push(ErrorCatalogo {
                fila: num_fila,
                codigo,
                motivo: "filas sin código".into(),
            });
            num_fila += 1;
            continue;
        }
        if codigo.chars().count() > 64 {
            errores.push(ErrorCatalogo {
                fila: num_fila,
                codigo: codigo.chars().take(20).collect::<String>() + "…",
                motivo: "código demasiado largo (máx. 64)".into(),
            });
            num_fila += 1;
            continue;
        }
        if let Some(prev) = vistos.get(&codigo) {
            errores.push(ErrorCatalogo {
                fila: num_fila,
                codigo: codigo.clone(),
                motivo: format!("código duplicado (ya aparece en la fila {prev})"),
            });
            num_fila += 1;
            continue;
        }
        if descripcion.is_empty() {
            errores.push(ErrorCatalogo {
                fila: num_fila,
                codigo: codigo.clone(),
                motivo: "descripción vacía".into(),
            });
            num_fila += 1;
            continue;
        }
        if descripcion.chars().count() > 120 {
            errores.push(ErrorCatalogo {
                fila: num_fila,
                codigo: codigo.clone(),
                motivo: "descripción demasiado larga (máx. 120)".into(),
            });
            num_fila += 1;
            continue;
        }
        let precio = match parse_precio(&precio_txt) {
            Some(p) if p <= 1_000_000_000 => p,
            Some(_) => {
                errores.push(ErrorCatalogo {
                    fila: num_fila,
                    codigo: codigo.clone(),
                    motivo: "precio fuera de rango (máx. Bs. 10.000.000)".into(),
                });
                num_fila += 1;
                continue;
            }
            None => {
                errores.push(ErrorCatalogo {
                    fila: num_fila,
                    codigo: codigo.clone(),
                    motivo: format!("precio vacío o inválido: «{}»", precio_txt.trim()),
                });
                num_fila += 1;
                continue;
            }
        };
        vistos.insert(codigo.clone(), num_fila);
        productos.push(ProductoLeido {
            codigo,
            descripcion,
            precio_centavos: precio,
        });
        num_fila += 1;
    }

    if productos.is_empty() && errores.is_empty() {
        return Err("la hoja no tiene productos".into());
    }
    Ok(LecturaXlsx {
        productos,
        errores,
        encabezados,
        mapeo,
    })
}

// ---------------------------------------------------------------------------
// Persistencia
// ---------------------------------------------------------------------------

/// Configuración vigente del catálogo (clave/valor en `config`).
pub struct ConfigCatalogo {
    pub ruta: String,
    pub mapeo: Option<CatalogoColumnas>,
}

/// Estado del catálogo guardado en `catalogo_estado` (fila única id=1).
pub fn estado_catalogo(conn: &Connection) -> Result<CatalogoEstado> {
    let fila: Option<(String, String, Option<String>, i64, i64, i64, String)> = conn
        .query_row(
            "SELECT ruta, archivo_sha, importado_en, productos, errores, ignorados, actualizado_en
             FROM catalogo_estado WHERE id = 1",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()?;
    let cfg = config_catalogo(conn);
    match fila {
        Some((ruta, sha, importado, productos, errores, ignorados, actualizado)) => Ok(CatalogoEstado {
            ruta: Some(if cfg.ruta.trim().is_empty() { ruta } else { cfg.ruta.clone() }),
            archivo_sha: Some(sha),
            importado_en: importado.and_then(|s| DateTime::parse_from_rfc3339(&s).ok()).map(|d| d.with_timezone(&Utc)),
            actualizado_en: DateTime::parse_from_rfc3339(&actualizado).ok().map(|d| d.with_timezone(&Utc)),
            productos: productos.max(0) as u32,
            errores: errores.max(0) as u32,
            ignorados: ignorados.max(0) as u32,
            mapeo: cfg.mapeo,
            archivo: None,
            sha_archivo: None,
        }),
        None => Ok(CatalogoEstado {
            ruta: if cfg.ruta.trim().is_empty() { None } else { Some(cfg.ruta.clone()) },
            archivo_sha: None,
            importado_en: None,
            actualizado_en: None,
            productos: 0,
            errores: 0,
            ignorados: 0,
            mapeo: cfg.mapeo,
            archivo: None,
            sha_archivo: None,
        }),
    }
}

pub fn config_catalogo(conn: &Connection) -> ConfigCatalogo {
    let ruta = conn
        .query_row("SELECT valor FROM config WHERE clave = 'catalogo.ruta'", [], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten()
        .unwrap_or_default();
    let mapeo = conn
        .query_row("SELECT valor FROM config WHERE clave = 'catalogo.mapeo'", [], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<CatalogoColumnas>(&s).ok());
    ConfigCatalogo { ruta, mapeo }
}

/// Guarda la ruta del archivo (y opcionalmente el mapeo) en `config`.
pub fn configurar_catalogo(
    conn: &Connection,
    ruta: Option<&str>,
    mapeo: Option<CatalogoColumnas>,
    actor: &str,
) -> Result<CatalogoEstado> {
    if let Some(r) = ruta {
        let r = r.trim();
        if r.is_empty() {
            conn.execute("DELETE FROM config WHERE clave = 'catalogo.ruta'", [])?;
        } else {
            conn.execute(
                "INSERT INTO config (clave, valor) VALUES ('catalogo.ruta', ?1)
                 ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
                params![r],
            )?;
        }
        crate::db::registrar_evento(conn, actor, "catalogo_configurado", Some(r))?;
    }
    if let Some(m) = mapeo {
        let j = serde_json::to_string(&m).map_err(|e| Error::Invalido(e.to_string()))?;
        conn.execute(
            "INSERT INTO config (clave, valor) VALUES ('catalogo.mapeo', ?1)
             ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
            params![j],
        )?;
    }
    estado_catalogo(conn)
}

/// Ruta efectiva del archivo: la configurada o `catalogo.xlsx` junto a la BD.
pub fn ruta_efectiva(conn: &Connection) -> Option<PathBuf> {
    let cfg = config_catalogo(conn);
    if !cfg.ruta.trim().is_empty() {
        return Some(PathBuf::from(cfg.ruta.trim()));
    }
    // por defecto: junto a la base de datos (`nice-panel.db` -> misma carpeta)
    let db_ruta: Option<String> = conn
        .query_row("PRAGMA database_list", [], |r| r.get::<_, String>(2))
        .optional()
        .ok()
        .flatten();
    let dir = db_ruta
        .filter(|s| !s.is_empty())
        .and_then(|s| Path::new(&s).parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    Some(dir.join("catalogo.xlsx"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

#[derive(Debug)]
pub enum ResultadoImport {
    /// Se importó un catálogo nuevo.
    Importado {
        productos: u32,
        errores: u32,
        ignorados: u32,
        sha: String,
    },
    /// El archivo no cambió desde la última importación (no se tocó nada).
    SinCambios {
        productos: u32,
        sha: String,
    },
    /// El archivo falló la validación: se conserva el último catálogo válido.
    Rechazado { motivo: String, errores: u32 },
}

/// Importa (o revalida) el catálogo leyendo el archivo indicado.
///
/// Atómico: valida el archivo completo en memoria y sólo si tiene al menos un
/// producto válido reemplaza la tabla dentro de una transacción. Si hay filas
/// inválidas, se *omiten* y se informan como errores/ignorados, pero el archivo
/// se importa (siempre que no haya códigos duplicados en los válidos... los
/// duplicados también se omiten, quedando el primero). El último catálogo
/// válido se conserva si el archivo no se puede leer o no tiene filas válidas.
///
/// `forzar` = true importa aunque el SHA no cambie (útil si la BD se vació a
/// mano), pero igual valida.
pub fn importar_archivo(
    conn: &Connection,
    ruta: &Path,
    mapeo: Option<CatalogoColumnas>,
    actor: &str,
    forzar: bool,
) -> Result<ResultadoImport> {
    let meta = match std::fs::metadata(ruta) {
        Ok(m) => m,
        Err(e) => {
            return Ok(ResultadoImport::Rechazado {
                motivo: format!("no se pudo leer «{}»: {e}", ruta.display()),
                errores: 0,
            })
        }
    };
    if let Some(motivo) = validar_formato_ruta(ruta, meta.len()) {
        return Ok(ResultadoImport::Rechazado {
            motivo,
            errores: 0,
        });
    }
    // Un archivo bloqueado por Excel (o en otra app) dará error de lectura.
    let bytes = match std::fs::read(ruta) {
        Ok(b) => b,
        Err(e) => {
            return Ok(ResultadoImport::Rechazado {
                motivo: format!("no se pudo abrir «{}» (¿archivo bloqueado o en uso?): {e}", ruta.display()),
                errores: 0,
            })
        }
    };
    let sha = sha256_hex(&bytes);

    // ¿Mismo archivo ya importado y catálogo presente? → sin cambios.
    if !forzar {
        let prev: Option<(String, i64)> = conn
            .query_row(
                "SELECT archivo_sha, productos FROM catalogo_estado WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        if let Some((prev_sha, n)) = prev {
            if prev_sha == sha && n > 0 {
                return Ok(ResultadoImport::SinCambios {
                    productos: n.max(0) as u32,
                    sha,
                });
            }
        }
    }

    let lectura = match leer_xlsx(&bytes, mapeo) {
        Ok(l) => l,
        Err(motivo) => {
            return Ok(ResultadoImport::Rechazado { motivo, errores: 0 });
        }
    };
    if lectura.productos.is_empty() {
        return Ok(ResultadoImport::Rechazado {
            motivo: format!(
                "el archivo no tiene filas válidas ({} con problemas); se conserva el catálogo anterior",
                lectura.errores.len()
            ),
            errores: lectura.errores.len() as u32,
        });
    }

    // Importación atómica.
    let tx = conn.unchecked_transaction()?;
    let t = ahora();
    let t_str = t.to_rfc3339();
    tx.execute("DELETE FROM catalogo", [])?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO catalogo (codigo, descripcion, precio_centavos, actualizado_en)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for p in &lectura.productos {
            stmt.execute(params![p.codigo, p.descripcion, p.precio_centavos as i64, t_str])?;
        }
    }
    tx.execute(
        "INSERT INTO catalogo_estado (id, ruta, archivo_sha, importado_en, productos, errores, ignorados, actualizado_en)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?3)
         ON CONFLICT(id) DO UPDATE SET
           ruta = excluded.ruta, archivo_sha = excluded.archivo_sha,
           importado_en = excluded.importado_en, productos = excluded.productos,
           errores = excluded.errores, ignorados = excluded.ignorados,
           actualizado_en = excluded.actualizado_en",
        params![
            ruta.display().to_string(),
            sha,
            t_str,
            lectura.productos.len() as i64,
            lectura.errores.len() as i64,
            lectura.errores.len() as i64
        ],
    )?;
    // Si no había mapeo configurado, guardar el detectado para que se vea en UI
    // y la próxima importación use lo mismo.
    if config_catalogo(conn).mapeo.is_none() && mapeo.is_none() {
        if let Ok(j) = serde_json::to_string(&lectura.mapeo) {
            tx.execute(
                "INSERT INTO config (clave, valor) VALUES ('catalogo.mapeo', ?1)
                 ON CONFLICT(clave) DO UPDATE SET valor = excluded.valor",
                params![j],
            )?;
        }
    }
    let detalle = format!(
        "{{\"productos\":{},\"errores\":{},\"archivo\":\"{}\"}}",
        lectura.productos.len(),
        lectura.errores.len(),
        ruta.display().to_string().replace('"', "'")
    );
    tx.execute(
        "INSERT INTO eventos (ts, actor, accion, detalle) VALUES (?1, ?2, 'catalogo_importado', ?3)",
        params![t_str, actor, detalle],
    )?;
    tx.commit()?;

    Ok(ResultadoImport::Importado {
        productos: lectura.productos.len() as u32,
        errores: lectura.errores.len() as u32,
        ignorados: lectura.errores.len() as u32,
        sha,
    })
}

/// Resultado de un intento de importación con la vista completa que pinta la UI
/// (estado + posibles errores por fila que no se persisten).
pub struct ImportacionCompleta {
    pub resultado: ResultadoImport,
    pub errores_fila: Vec<ErrorCatalogo>,
    pub encabezados: Vec<String>,
    pub mapeo_usado: Option<CatalogoColumnas>,
}

/// Importa el archivo en `ruta` y devuelve estado + detalle.
pub fn actualizar_catalogo(
    conn: &Connection,
    ruta: Option<&Path>,
    mapeo: Option<CatalogoColumnas>,
    actor: &str,
    forzar: bool,
) -> ImportacionCompleta {
    let ruta = match ruta {
        Some(r) => r.to_path_buf(),
        None => match ruta_efectiva(conn) {
            Some(r) => r,
            None => {
                return ImportacionCompleta {
                    resultado: ResultadoImport::Rechazado {
                        motivo: "no hay archivo de catálogo configurado".into(),
                        errores: 0,
                    },
                    errores_fila: vec![],
                    encabezados: vec![],
                    mapeo_usado: None,
                }
            }
        },
    };
    let mapeo_ef = mapeo.or_else(|| config_catalogo(conn).mapeo);
    // Para reportar los errores por fila, leemos también el archivo cuando es
    // legible y pasó las validaciones de formato/tamaño; el importe atómico lo
    // hace `importar_archivo`.
    let meta_ok = std::fs::metadata(&ruta)
        .map(|m| validar_formato_ruta(&ruta, m.len()).is_none())
        .unwrap_or(false);
    let (errores_fila, encabezados) = if meta_ok {
        match std::fs::read(&ruta) {
            Ok(b) => match leer_xlsx(&b, mapeo_ef) {
                Ok(l) => (l.errores, l.encabezados),
                Err(_) => (vec![], vec![]),
            },
            Err(_) => (vec![], vec![]),
        }
    } else {
        (vec![], vec![])
    };
    let resultado = match importar_archivo(conn, &ruta, mapeo_ef, actor, forzar) {
        Ok(r) => r,
        Err(e) => ResultadoImport::Rechazado {
            motivo: e.to_string(),
            errores: 0,
        },
    };
    ImportacionCompleta {
        resultado,
        errores_fila,
        encabezados,
        mapeo_usado: mapeo_ef,
    }
}

/// Comprueba si el archivo cambió (SHA distinto) y lo importa si hace falta.
/// Para el sondeo automático del servidor (no lanza).
pub fn reimportar_si_cambio(conn: &Connection) -> Option<ImportacionCompleta> {
    let ruta = ruta_efectiva(conn)?;
    if !ruta.exists() {
        return None;
    }
    let sha = std::fs::read(&ruta).ok().map(|b| sha256_hex(&b))?;
    let prev: Option<(String, i64)> = conn
        .query_row("SELECT archivo_sha, productos FROM catalogo_estado WHERE id = 1", [], |r| {
            Ok((r.get(0)?, r.get::<_, i64>(1)?))
        })
        .optional()
        .ok()
        .flatten();
    if let Some((p, n)) = prev {
        if p == sha && n > 0 {
            return None;
        }
    }
    Some(actualizar_catalogo(conn, Some(&ruta), None, "servidor", false))
}

/// Busca un producto por código exacto.
pub fn buscar_producto(conn: &Connection, codigo: &str) -> Result<Option<CatalogoProducto>> {
    let codigo = codigo.trim();
    if codigo.is_empty() {
        return Ok(None);
    }
    let p = conn
        .query_row(
            "SELECT codigo, descripcion, precio_centavos FROM catalogo WHERE codigo = ?1",
            params![codigo],
            |r| {
                Ok(CatalogoProducto {
                    codigo: r.get(0)?,
                    descripcion: r.get(1)?,
                    precio_centavos: r.get::<_, i64>(2)?.max(0) as u32,
                })
            },
        )
        .optional()?;
    Ok(p)
}

/// Busca productos por código o descripción (para el «no encontrado»).
pub fn buscar_productos(conn: &Connection, consulta: &str, limite: usize) -> Result<Vec<CatalogoProducto>> {
    let q = consulta.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let limite = limite.clamp(1, 50) as i64;
    let patron = format!("%{}%", q.replace('%', "\\%").replace('_', "\\_"));
    let mut stmt = conn.prepare(
        "SELECT codigo, descripcion, precio_centavos FROM catalogo
         WHERE codigo LIKE ?1 ESCAPE '\\' OR descripcion LIKE ?1 ESCAPE '\\'
         ORDER BY (codigo = ?2) DESC, descripcion LIMIT ?3",
    )?;
    let filas = stmt
        .query_map(params![patron, q, limite], |r| {
            Ok(CatalogoProducto {
                codigo: r.get(0)?,
                descripcion: r.get(1)?,
                precio_centavos: r.get::<_, i64>(2)?.max(0) as u32,
            })
        })?
        .collect::<InstanceResult<Vec<_>>>()?;
    if !filas.is_empty() {
        return Ok(filas);
    }
    // Búsqueda manual insensible a mayúsculas y acentos (p. ej. "cafe" →
    // "Café"). SQLite LIKE solo ignora mayúsculas ASCII, así que se recorre el
    // catálogo normalizado y se corta al llegar al límite.
    let qn = normalizar(q);
    if qn.is_empty() {
        return Ok(vec![]);
    }
    let mut stmt2 = conn.prepare(
        "SELECT codigo, descripcion, precio_centavos FROM catalogo ORDER BY descripcion LIMIT 20000",
    )?;
    let mut out = Vec::new();
    let mut rows = stmt2.query([])?;
    while let Some(r) = rows.next()? {
        let codigo: String = r.get(0)?;
        let descripcion: String = r.get(1)?;
        if normalizar(&codigo).contains(&qn) || normalizar(&descripcion).contains(&qn) {
            out.push(CatalogoProducto {
                codigo,
                descripcion,
                precio_centavos: r.get::<_, i64>(2)?.max(0) as u32,
            });
            if out.len() >= limite as usize {
                break;
            }
        }
    }
    Ok(out)
}

type InstanceResult<T> = std::result::Result<T, rusqlite::Error>;

/// Escanea un código y agrega el producto a la cuenta de la sesión.
///
/// Reglas:
/// - coincidencia EXACTA del código; si no existe → `NoEncontrado` sin tocar
///   la cuenta (nunca se inventan precios);
/// - cada escaneo adicional del mismo código con el MISMO precio incrementa
///   una unidad de la línea pendiente (si la última línea vigente de ese
///   código está pendiente y con igual precio);
/// - si el precio cambió (catálogo nuevo), se crea una línea separada (el
///   consumo anterior conserva su precio);
/// - idempotencia por `idempotency_key`: reintentos de red no duplican; los
///   escaneos repetidos intencionales llevan claves distintas;
/// - nunca modifica líneas ya pagadas.
pub fn escanear_y_agregar(
    conn: &Connection,
    sesion_id: &str,
    codigo: &str,
    operador: &str,
    idempotency_key: &str,
) -> Result<EscanearResp> {
    let codigo = limpiar_codigo(codigo);
    if codigo.is_empty() {
        return Err(Error::Invalido("código vacío".into()));
    }
    if idempotency_key.trim().is_empty() {
        return Err(Error::Invalido("falta idempotency_key".into()));
    }
    // Repetición de la MISMA petición (reintento de red): devuelve lo mismo.
    // Los escaneos que crearon línea están en `consumos.idempotencia`; los que
    // incrementaron una línea existente están en `escaneos`.
    let ya: Option<String> = conn
        .query_row(
            "SELECT sesion_id FROM consumos WHERE idempotencia = ?1
             UNION ALL SELECT sesion_id FROM escaneos WHERE idempotencia = ?1 LIMIT 1",
            params![idempotency_key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(sid) = ya {
        if sid != sesion_id {
            return Err(Error::Conflicto(
                "la clave de idempotencia pertenece a otra sesión".into(),
            ));
        }
        let producto = buscar_producto(conn, &codigo)?;
        return Ok(EscanearResp {
            encontrado: producto.is_some(),
            producto,
            cuenta: crate::consumos::cuenta(conn, sesion_id)?,
            repetida: true,
            incrementado: false,
            aviso: None,
        });
    }

    // Sesión debe admitir consumo (activa o interrumpida; no cerrada).
    let estado: Option<String> = conn
        .query_row("SELECT estado FROM sesiones WHERE id = ?1", params![sesion_id], |r| r.get(0))
        .optional()?;
    let estado = estado.ok_or_else(|| Error::NoEncontrado(format!("sesión {sesion_id}")))?;
    if estado != "activa" && estado != "interrumpida" {
        return Err(Error::Conflicto(format!(
            "la sesión {sesion_id} ya está {estado}: no se puede agregar productos"
        )));
    }

    let producto = match buscar_producto(conn, &codigo)? {
        Some(p) => p,
        None => {
            return Ok(EscanearResp {
                encontrado: false,
                producto: None,
                cuenta: crate::consumos::cuenta(conn, sesion_id)?,
                repetida: false,
                incrementado: false,
                aviso: Some("Producto no encontrado".into()),
            })
        }
    };

    // ¿Existe una línea PENDIENTE del mismo código y mismo precio en la última
    // posición? Entonces se incrementa (escaneo repetido del mismo producto).
    let candidata: Option<(String, i64)> = conn
        .query_row(
            "SELECT id, cantidad FROM consumos
             WHERE sesion_id = ?1 AND codigo = ?2 AND estado = 'pendiente' AND precio_unitario_centavos = ?3
             ORDER BY agregado_en DESC, id DESC LIMIT 1",
            params![sesion_id, producto.codigo, producto.precio_centavos as i64],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    // ¿Existe ya una línea misma descripción/precio pero distinto código o
    // distinto precio? Se crea línea nueva (abajo). Si hay una línea PENDIENTE
    // con el mismo precio pero código distinto no se mezcla: cada código es su
    // línea.
    let tx = conn.unchecked_transaction()?;
    let t = ahora();
    let t_str = t.to_rfc3339();
    let incrementado;

    if let Some((cid, cantidad)) = candidata {
        let nueva_cant = cantidad.max(0) as u32 + 1;
        let importe = nueva_cant
            .checked_mul(producto.precio_centavos)
            .filter(|v| *v <= crate::consumos::IMPORTE_MAX)
            .ok_or_else(|| Error::Invalido("la cantidad supera el máximo".into()))?;
        tx.execute(
            "UPDATE consumos SET cantidad = ?2, importe_centavos = ?3, actualizado_en = ?4, version = version + 1
             WHERE id = ?1 AND estado = 'pendiente'",
            params![cid, nueva_cant as i64, importe as i64, t_str],
        )?;
        tx.execute(
            "INSERT INTO consumos_cambios (consumo_id, sesion_id, ts, operador, acción, antes, despues, detalle)
             VALUES (?1, ?2, ?3, ?4, 'escaneado', ?5, ?6, ?7)",
            params![
                cid,
                sesion_id,
                t_str,
                operador,
                format!("{{\"cantidad\":{cantidad}}}"),
                format!("{{\"cantidad\":{nueva_cant}}}"),
                format!("código {}", producto.codigo)
            ],
        )?;
        tx.execute(
            "INSERT INTO escaneos (idempotencia, sesion_id, consumo_id, codigo, ts) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![idempotency_key, sesion_id, cid, producto.codigo, t_str],
        )?;
        incrementado = true;
    } else {
        let id = nuevo_id_con();
        let importe = producto.precio_centavos;
        tx.execute(
            "INSERT INTO consumos (id, sesion_id, nombre, cantidad, precio_unitario_centavos, importe_centavos,
                 estado, agregado_por, agregado_en, actualizado_en, idempotencia, codigo)
             VALUES (?1, ?2, ?3, 1, ?4, ?4, 'pendiente', ?5, ?6, ?6, ?7, ?8)",
            params![
                id,
                sesion_id,
                producto.descripcion,
                producto.precio_centavos as i64,
                operador,
                t_str,
                idempotency_key,
                producto.codigo
            ],
        )?;
        tx.execute(
            "INSERT INTO consumos_cambios (consumo_id, sesion_id, ts, operador, acción, antes, despues, detalle)
             VALUES (?1, ?2, ?3, ?4, 'agregado', NULL, ?5, ?6)",
            params![
                id,
                sesion_id,
                t_str,
                operador,
                format!(
                    "{{\"nombre\":\"{}\",\"cantidad\":1,\"precio_unitario_centavos\":{},\"codigo\":\"{}\"}}",
                    producto.descripcion.replace('"', "'"),
                    producto.precio_centavos,
                    producto.codigo.replace('"', "'")
                ),
                format!("escaneo código {}", producto.codigo)
            ],
        )?;
        tx.execute(
            "INSERT INTO escaneos (idempotencia, sesion_id, consumo_id, codigo, ts) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![idempotency_key, sesion_id, id, producto.codigo, t_str],
        )?;
        tx.execute(
            "INSERT INTO eventos (ts, actor, accion, detalle) VALUES (?1, ?2, 'consumo_escaneado', ?3)",
            params![
                t_str,
                operador,
                format!(
                    "{{\"sesion\":\"{sesion_id}\",\"consumo\":\"{id}\",\"codigo\":\"{}\"}}",
                    producto.codigo.replace('"', "'")
                )
            ],
        )?;
        incrementado = false;
    }
    tx.commit()?;

    Ok(EscanearResp {
        encontrado: true,
        producto: Some(producto),
        cuenta: crate::consumos::cuenta(conn, sesion_id)?,
        repetida: false,
        incrementado,
        aviso: None,
    })
}

fn nuevo_id_con() -> String {
    use rand::RngCore;
    let mut b = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut b);
    format!("con-{}", hex::encode(b))
}

// ---------------------------------------------------------------------------
// Plantilla XLSX
// ---------------------------------------------------------------------------

/// Genera la plantilla `catalogo.xlsx` (columnas Código, Descripción,
/// Precio (Bs.)) con dos filas de ejemplo que el dueño puede borrar.
pub fn generar_plantilla() -> std::result::Result<Vec<u8>, String> {
    use rust_xlsxwriter::{Format, Workbook};
    let mut wb = Workbook::new();
    let hoja = wb.add_worksheet();
    hoja.set_name("catalogo").map_err(|e| e.to_string())?;
    let negrita = Format::new().set_bold();
    hoja.write_string_with_format(0, 0, "Código", &negrita).map_err(|e| e.to_string())?;
    hoja.write_string_with_format(0, 1, "Descripción", &negrita).map_err(|e| e.to_string())?;
    hoja.write_string_with_format(0, 2, "Precio (Bs.)", &negrita).map_err(|e| e.to_string())?;
    hoja.set_column_width(0, 16).map_err(|e| e.to_string())?;
    hoja.set_column_width(1, 34).map_err(|e| e.to_string())?;
    hoja.set_column_width(2, 14).map_err(|e| e.to_string())?;
    // Escribir los códigos como TEXTO para conservar ceros iniciales.
    let texto = Format::new().set_num_format("@");
    let ejemplos: [(&str, &str, u32); 3] = [
        ("000101", "Agua mineral 500 ml", 50),
        ("000102", "Impresión B/N carta", 30),
        ("000103", "Cargador USB-C", 180),
    ];
    for (fila, (codigo, desc, precio)) in ejemplos.into_iter().enumerate() {
        hoja.write_string_with_format((fila + 1) as u32, 0, codigo, &texto)
            .map_err(|e| e.to_string())?;
        hoja.write_string((fila + 1) as u32, 1, desc).map_err(|e| e.to_string())?;
        hoja.write_number((fila + 1) as u32, 2, precio as f64)
            .map_err(|e| e.to_string())?;
    }
    // Aviso en una hoja aparte: no se importa, es documentación.
    let h2 = wb.add_worksheet();
    h2.set_name("instrucciones").map_err(|e| e.to_string())?;
    h2.write(
        0,
        0,
        "Formato del catálogo: una fila por producto, columnas Código | Descripción | Precio (Bs.).",
    )
    .map_err(|e| e.to_string())?;
    h2.write(1, 0, "El Código debe ir como TEXTO para conservar ceros iniciales (ej. 000101).")
        .map_err(|e| e.to_string())?;
    h2.write(2, 0, "El Precio es un entero en Bs. (sin decimales ni símbolo).")
        .map_err(|e| e.to_string())?;
    h2.write(3, 0, "Guarda como .xlsx y reemplaza catalogo.xlsx en la carpeta de datos del servidor.")
        .map_err(|e| e.to_string())?;
    h2.set_column_width(0, 95).map_err(|e| e.to_string())?;
    wb.save_to_buffer().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn libro(rows: &[(&str, &str, &str)]) -> Vec<u8> {
        use rust_xlsxwriter::Workbook;
        let mut wb = Workbook::new();
        let h = wb.add_worksheet();
        h.write_string(0, 0, "Código").unwrap();
        h.write_string(0, 1, "Descripción").unwrap();
        h.write_string(0, 2, "Precio (Bs.)").unwrap();
        let fmt = rust_xlsxwriter::Format::new().set_num_format("@");
        for (i, (c, d, p)) in rows.iter().enumerate() {
            h.write_string_with_format((i + 1) as u32, 0, c.to_string(), &fmt).unwrap();
            h.write_string((i + 1) as u32, 1, d.to_string()).unwrap();
            h.write_string((i + 1) as u32, 2, p.to_string()).unwrap();
        }
        wb.save_to_buffer().unwrap()
    }

    #[test]
    fn lee_codigos_con_ceros_y_valida_filas() {
        let b = libro(&[
            ("000101", "Agua", "50"),
            ("000102", "Impresión", "30"),
            ("000103", "", "30"),        // sin descripción
            ("", "Sin código", "10"),    // sin código
            ("000101", "Dup", "20"),     // duplicado
            ("000104", "Malo", "abc"),   // precio inválido
            ("000105", "Buena", "1.500"), // miles con punto
        ]);
        let l = leer_xlsx(&b, None).unwrap();
        let cods: Vec<_> = l.productos.iter().map(|p| p.codigo.as_str()).collect();
        assert_eq!(cods, vec!["000101", "000102", "000105"]);
        assert_eq!(l.productos[0].precio_centavos, 5000);
        assert_eq!(l.productos[2].precio_centavos, 150000);
        assert_eq!(l.errores.len(), 4);
        assert!(l.errores.iter().any(|e| e.motivo.contains("duplicado")));
    }

    #[test]
    fn acepta_precios_con_simbolo_y_coma_decimal() {
        assert_eq!(parse_precio("Bs. 1.500"), Some(150000));
        assert_eq!(parse_precio("120,50"), Some(12050));
        assert_eq!(parse_precio("120.50"), Some(12050));
        assert_eq!(parse_precio("Bs. 1.234,56"), Some(123456));
        assert_eq!(parse_precio("1,234.56"), Some(123456));
        assert_eq!(parse_precio("120,505"), Some(12050500)); // 120.505 Bs. (miles)
        assert_eq!(parse_precio("120,5055"), None);
        assert_eq!(parse_precio("1.23.4"), None);
        assert_eq!(parse_precio("1500,00"), Some(150000));
        assert_eq!(parse_precio("1500.5"), Some(150050));
        assert_eq!(parse_precio("0"), None);
        assert_eq!(parse_precio("abc"), None);
        assert_eq!(parse_precio(""), None);
    }

    #[test]
    fn detecta_encabezados_distintos() {
        let col = auto_mapeo(&["SKU".into(), "Producto".into(), "PVP".into()]);
        assert_eq!((col.codigo, col.descripcion, col.precio), (0, 1, 2));
        let col2 = auto_mapeo(&["Descripción".into(), "Código".into(), "Precio".into()]);
        assert_eq!((col2.codigo, col2.descripcion, col2.precio), (1, 0, 2));
    }

    #[test]
    fn plantilla_es_legible_por_el_importador() {
        let bytes = generar_plantilla().unwrap();
        let l = leer_xlsx(&bytes, None).unwrap();
        assert_eq!(l.productos.len(), 3);
        assert_eq!(l.productos[0].codigo, "000101");
        assert_eq!(l.productos[0].precio_centavos, 5000);
        assert!(l.errores.is_empty());
    }
}

#[cfg(test)]
mod tests_escaneo {
    use super::*;
    use crate::consumos::{agregar_consumo, anular_consumo, corregir_consumo, cuenta, marcar_pagado};
    use crate::db::{abrir, abrir_memoria, asegurar_pc};
    use ciber_protocolo::EstadoConsumo;

    fn libro2(rows: &[(&str, &str, &str)]) -> Vec<u8> {
        use rust_xlsxwriter::Workbook;
        let mut wb = Workbook::new();
        let h = wb.add_worksheet();
        h.write_string(0, 0, "Código").unwrap();
        h.write_string(0, 1, "Descripción").unwrap();
        h.write_string(0, 2, "Precio (Bs.)").unwrap();
        let fmt = rust_xlsxwriter::Format::new().set_num_format("@");
        for (i, (c, d, p)) in rows.iter().enumerate() {
            h.write_string_with_format((i + 1) as u32, 0, *c, &fmt).unwrap();
            h.write_string((i + 1) as u32, 1, *d).unwrap();
            h.write_string((i + 1) as u32, 2, *p).unwrap();
        }
        wb.save_to_buffer().unwrap()
    }

    fn prep() -> (Connection, String) {
        let c = abrir_memoria().unwrap();
        asegurar_pc(&c, "PC-01", "PC-01").unwrap();
        crate::db::pc_lista_para_pruebas(&c, "PC-01");
        let r = crate::db::iniciar_sesion(&c, "PC-01", "admin", "ini-1", Utc::now()).unwrap();
        (c, r.sesion.id)
    }

    fn importar(c: &Connection, bytes: &[u8]) -> ImportacionCompleta {
        let dir = std::env::temp_dir().join(format!("np-cat-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("catalogo.xlsx");
        std::fs::write(&ruta, bytes).unwrap();
        let r = actualizar_catalogo(c, Some(&ruta), None, "admin", false);
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    #[test]
    fn codigos_con_ceros_iniciales_y_escaneo_multiple() {
        let (c, sid) = prep();
        let bytes = libro2(&[("000101", "Agua", "50"), ("000102", "Impresión", "30")]);
        let r = importar(&c, &bytes);
        assert!(matches!(r.resultado, ResultadoImport::Importado { productos: 2, .. }));
        // primer escaneo → línea de 1 unidad
        let e1 = escanear_y_agregar(&c, &sid, "000101", "caja1", "scan-1").unwrap();
        assert!(e1.encontrado && !e1.incrementado && !e1.repetida);
        assert_eq!(e1.producto.as_ref().unwrap().codigo, "000101");
        assert_eq!(e1.cuenta.subtotal_productos_centavos, 5000);
        // segundo escaneo (misma clave?) no: clave nueva → incrementa la misma línea
        let e2 = escanear_y_agregar(&c, &sid, "000101", "caja1", "scan-2").unwrap();
        assert!(e2.incrementado);
        assert_eq!(e2.cuenta.consumos.len(), 1);
        assert_eq!(e2.cuenta.consumos[0].cantidad, 2);
        assert_eq!(e2.cuenta.consumos[0].importe_centavos, 10000);
        assert_eq!(e2.cuenta.subtotal_productos_centavos, 10000);
        // reintento de red con la MISMA clave → no duplica
        let e3 = escanear_y_agregar(&c, &sid, "000101", "caja1", "scan-2").unwrap();
        assert!(e3.repetida);
        assert_eq!(e3.cuenta.consumos[0].cantidad, 2);
        // otro producto
        let e4 = escanear_y_agregar(&c, &sid, "000102", "caja2", "scan-3").unwrap();
        assert!(e4.encontrado);
        assert_eq!(e4.cuenta.consumos.len(), 2);
        assert_eq!(e4.cuenta.subtotal_productos_centavos, 13000);
    }

    #[test]
    fn producto_desconocido_no_toca_la_cuenta() {
        let (c, sid) = prep();
        importar(&c, &libro2(&[("000101", "Agua", "50")]));
        let antes = cuenta(&c, &sid).unwrap();
        let e = escanear_y_agregar(&c, &sid, "999999", "caja1", "scan-x").unwrap();
        assert!(!e.encontrado);
        assert!(e.producto.is_none());
        assert_eq!(e.aviso.as_deref(), Some("Producto no encontrado"));
        let despues = cuenta(&c, &sid).unwrap();
        assert_eq!(antes.total_centavos, despues.total_centavos);
        assert_eq!(despues.consumos.len(), 0);
        // búsqueda manual por descripción
        let b = buscar_productos(&c, "agua", 10).unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].codigo, "000101");
    }

    #[test]
    fn cambio_de_precio_en_catalogo_afecta_solo_lo_nuevo() {
        let (c, sid0) = prep();
        importar(&c, &libro2(&[("000101", "Agua", "50")]));
        escanear_y_agregar(&c, &sid0, "000101", "caja1", "s1").unwrap();
        // nueva sesión (misma PC tras cerrar la anterior)
        crate::db::finalizar_sesion(&c, &sid0, "admin", "f0", 0).unwrap();
        crate::db::pc_lista_para_pruebas(&c, "PC-01");
        let sid = crate::db::iniciar_sesion(&c, "PC-01", "admin", "ini-2", Utc::now()).unwrap().sesion.id;
        // precio nuevo en el catálogo
        importar(&c, &libro2(&[("000101", "Agua", "70")]));
        let e = escanear_y_agregar(&c, &sid, "000101", "caja1", "s2").unwrap();
        assert_eq!(e.producto.as_ref().unwrap().precio_centavos, 7000);
        assert_eq!(e.cuenta.subtotal_productos_centavos, 7000);
        // el consumo anterior conserva su precio: la sesión vieja sigue en 50
        let vieja = cuenta(&c, &sid0).unwrap();
        assert_eq!(vieja.consumos[0].precio_unitario_centavos, 5000);
        assert_eq!(vieja.subtotal_productos_centavos, 5000);
        // precio cambia DENTRO de la misma sesión: misma línea pendiente no se
        // mezcla → nueva línea separada
        importar(&c, &libro2(&[("000101", "Agua", "90")]));
        let e2 = escanear_y_agregar(&c, &sid, "000101", "caja1", "s3").unwrap();
        assert!(!e2.incrementado);
        let ct = cuenta(&c, &sid).unwrap();
        assert_eq!(ct.consumos.len(), 2);
        let precios: Vec<u32> = ct.consumos.iter().map(|x| x.precio_unitario_centavos).collect();
        assert_eq!(precios, vec![7000, 9000]);
        assert_eq!(ct.subtotal_productos_centavos, 16000);
    }

    #[test]
    fn no_se_modifica_linea_pagada_al_escanear() {
        let (c, sid) = prep();
        importar(&c, &libro2(&[("000101", "Agua", "50")]));
        let e = escanear_y_agregar(&c, &sid, "000101", "caja1", "p1").unwrap();
        let cid = e.cuenta.consumos[0].id.clone();
        marcar_pagado(&c, &cid, Some("REF-1"), "caja1").unwrap();
        // un nuevo escaneo NO incrementa la pagada: crea otra línea pendiente
        let e2 = escanear_y_agregar(&c, &sid, "000101", "caja1", "p2").unwrap();
        assert!(!e2.incrementado);
        assert_eq!(e2.cuenta.consumos.len(), 2);
        assert_eq!(e2.cuenta.consumos[0].estado, EstadoConsumo::Pagado);
        assert_eq!(e2.cuenta.consumos[0].cantidad, 1);
        assert_eq!(e2.cuenta.consumos[1].estado, EstadoConsumo::Pendiente);
        // corregir una pagada se rechaza; hay que revertir primero
        assert!(corregir_consumo(&c, &cid, 2, 5000, "caja1", None).is_err());
        // anular la pendiente no borra
        let e3 = anular_consumo(&c, &e2.cuenta.consumos[1].id, "prueba", "caja2").unwrap();
        assert_eq!(e3.cuenta.consumos.len(), 2);
    }

    #[test]
    fn archivo_danado_o_invalido_conserva_catalogo_anterior() {
        let (c, sid) = prep();
        let r1 = importar(&c, &libro2(&[("000101", "Agua", "50")]));
        assert!(matches!(r1.resultado, ResultadoImport::Importado { productos: 1, .. }));
        // basura (no es xlsx)
        let r2 = importar(&c, b"esto no es un xlsx");
        assert!(matches!(r2.resultado, ResultadoImport::Rechazado { .. }));
        // xlsx sin filas válidas (solo errores)
        let r3 = importar(&c, &libro2(&[("", "Sin código", "10"), ("000200", "", "20")]));
        assert!(matches!(r3.resultado, ResultadoImport::Rechazado { .. }));
        // el catálogo anterior sigue intacto
        let p = buscar_producto(&c, "000101").unwrap().unwrap();
        assert_eq!(p.precio_centavos, 5000);
        let e = escanear_y_agregar(&c, &sid, "000101", "caja1", "s1").unwrap();
        assert!(e.encontrado);
    }

    #[test]
    fn importacion_sin_cambios_y_reimportacion_forzada() {
        let (c, _) = prep();
        let bytes = libro2(&[("000101", "Agua", "50")]);
        let dir = std::env::temp_dir().join(format!("np-cat-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("catalogo.xlsx");
        std::fs::write(&ruta, &bytes).unwrap();
        let r1 = actualizar_catalogo(&c, Some(&ruta), None, "admin", false);
        assert!(matches!(r1.resultado, ResultadoImport::Importado { .. }));
        // mismo archivo: no reimporta
        let r2 = actualizar_catalogo(&c, Some(&ruta), None, "admin", false);
        assert!(matches!(r2.resultado, ResultadoImport::SinCambios { productos: 1, .. }));
        // forzar sí reimporta
        let r3 = actualizar_catalogo(&c, Some(&ruta), None, "admin", true);
        assert!(matches!(r3.resultado, ResultadoImport::Importado { productos: 1, .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn importacion_persiste_tras_reabrir_y_no_pierde_consumos() {
        let dir = std::env::temp_dir().join(format!("np-cat-db-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("panel.db");
        let cat = dir.join("catalogo.xlsx");
        std::fs::write(&cat, libro2(&[("000101", "Agua", "50")])).unwrap();

        let sid = {
            let c = abrir(&db).unwrap();
            asegurar_pc(&c, "PC-01", "PC-01").unwrap();
            configurar_catalogo(&c, Some(cat.to_str().unwrap()), None, "admin").unwrap();
            let r = actualizar_catalogo(&c, Some(&cat), None, "admin", false);
            assert!(matches!(r.resultado, ResultadoImport::Importado { productos: 1, .. }));
        crate::db::pc_lista_para_pruebas(&c, "PC-01");
            let sid = crate::db::iniciar_sesion(&c, "PC-01", "admin", "i1", Utc::now()).unwrap().sesion.id;
            escanear_y_agregar(&c, &sid, "000101", "admin", "k1").unwrap();
            escanear_y_agregar(&c, &sid, "000101", "admin", "k2").unwrap();
            sid
        };
        // "reinicio": reabrir la base
        let c2 = abrir(&db).unwrap();
        let ct = cuenta(&c2, &sid).unwrap();
        assert_eq!(ct.consumos.len(), 1);
        assert_eq!(ct.consumos[0].cantidad, 2);
        assert_eq!(ct.consumos[0].importe_centavos, 10000);
        assert_eq!(ct.subtotal_productos_centavos, 10000);
        // catálogo persistió
        assert_eq!(buscar_producto(&c2, "000101").unwrap().unwrap().precio_centavos, 5000);
        assert_eq!(estado_catalogo(&c2).unwrap().productos, 1);
        // y el archivo sin cambios no reimporta solo
        assert!(reimportar_si_cambio(&c2).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mapeo_de_columnas_configurable() {
        use rust_xlsxwriter::Workbook;
        // Columnas: Descripción | Precio | Código (orden distinto)
        let mut wb = Workbook::new();
        let h = wb.add_worksheet();
        h.write_string(0, 0, "Producto").unwrap();
        h.write_string(0, 1, "PVP").unwrap();
        h.write_string(0, 2, "SKU").unwrap();
        h.write_string(1, 0, "Café").unwrap();
        h.write_string(1, 1, "120").unwrap();
        h.write_string(1, 2, "004200").unwrap();
        let bytes = wb.save_to_buffer().unwrap();
        let l = leer_xlsx(&bytes, None).unwrap();
        assert_eq!(l.mapeo.codigo, 2);
        assert_eq!(l.mapeo.descripcion, 0);
        assert_eq!(l.mapeo.precio, 1);
        assert_eq!(l.productos[0].codigo, "004200");
        assert_eq!(l.productos[0].precio_centavos, 12000);
    }

    #[test]
    fn agrega_manual_sigue_funcionando_con_codigo_none() {
        let (c, sid) = prep();
        importar(&c, &libro2(&[("000101", "Agua", "50")]));
        let r = agregar_consumo(&c, &sid, "Manual", 1, 10000, "admin", "man-1").unwrap();
        assert_eq!(r.cuenta.consumos[0].codigo, None);
        let e = escanear_y_agregar(&c, &sid, "000101", "admin", "sc-1").unwrap();
        assert_eq!(e.cuenta.consumos.len(), 2);
        assert_eq!(e.cuenta.consumos[1].codigo.as_deref(), Some("000101"));
    }
}
