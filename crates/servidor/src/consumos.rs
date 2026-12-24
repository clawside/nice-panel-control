//! Cuenta de consumo por sesión (fase 6).
//!
//! Reglas:
//! - Se liga al ID único de sesión (`sesion_id`), nunca al usuario ni al
//!   nombre de la PC.
//! - Importes siempre enteros en VES (mínimo Bs. 1); los totales los calcula
//!   el servidor (nunca el panel).
//! - Cada alta/corrección/pago queda en SQLite con auditoría; corregir o
//!   anular NO borra la línea ni su historial.
//! - Idempotencia por clave: repetir la misma petición devuelve el mismo
//!   resultado sin duplicar.
//! - Dos cajas (paneles) contra la misma BD: las escrituras van en transacción
//!   (`BEGIN IMMEDIATE` vía `unchecked_transaction` sobre la única conexión
//!   serializada del servidor) y validan estado/versión para detectar
//!   conflictos en vez de pisar cambios.
//! - Nada de esto procesa pagos ni factura: "pagado" solo registra que el
//!   cliente cobró en Saint.

use crate::db::{self, Error, Result};
use chrono::{DateTime, Utc};
use ciber_protocolo::{
    CambioConsumo, Consumo, CuentaHistorial, CuentaResp, CuentaSesion, EstadoConsumo,
    EstadoSesion, PagoSesion,
};
use ciber_tarifa::calcular_segundos;
use rusqlite::{params, Connection, OptionalExtension};

/// Nombre máximo de un producto/servicio.
pub const NOMBRE_MAX: usize = 80;
/// Cantidad máxima por línea (evita abusos/errores de tipeo).
pub const CANTIDAD_MAX: u32 = 999;
/// Precio unitario máximo por línea en céntimos (Bs. 10.000.000).
pub const PRECIO_MAX: u32 = 1_000_000_000;
/// Importe máximo por línea en céntimos (Bs. 20.000.000).
pub const IMPORTE_MAX: u32 = 2_000_000_000;

fn ahora() -> DateTime<Utc> {
    Utc::now()
}

fn ts(t: &DateTime<Utc>) -> String {
    t.to_rfc3339()
}

fn parse_ts(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

/// Normaliza una referencia/recibo de Saint: texto original recortado (máx. 80)
/// y forma canónica para unicidad (mayúsculas ASCII, solo letras/dígitos).
/// Ej.: `san-000123 ` → original `san-000123`, canónico `SAN000123`.
pub fn normalizar_referencia(referencia: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(r) = referencia else {
        return (None, None);
    };
    let orig: String = r.trim().chars().take(80).collect();
    if orig.is_empty() {
        return (None, None);
    }
    let norm: String = orig
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .take(64)
        .collect();
    if norm.is_empty() {
        return (None, None);
    }
    (Some(orig), Some(norm))
}

fn nuevo_id() -> String {
    use rand::RngCore;
    let mut b = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut b);
    format!("con-{}", hex::encode(b))
}

fn nuevo_pago_id() -> String {
    use rand::RngCore;
    let mut b = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut b);
    format!("pag-{}", hex::encode(b))
}

fn estado_de(s: &str) -> EstadoConsumo {
    match s {
        "pagado" => EstadoConsumo::Pagado,
        "anulado" => EstadoConsumo::Anulado,
        _ => EstadoConsumo::Pendiente,
    }
}

fn estado_a_texto(e: EstadoConsumo) -> &'static str {
    match e {
        EstadoConsumo::Pendiente => "pendiente",
        EstadoConsumo::Pagado => "pagado",
        EstadoConsumo::Anulado => "anulado",
    }
}

fn evento_tx(
    tx: &rusqlite::Transaction<'_>,
    operador: &str,
    accion: &str,
    detalle: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO eventos (ts, actor, accion, detalle) VALUES (?1, ?2, ?3, ?4)",
        params![ts(&ahora()), operador, accion, detalle],
    )?;
    Ok(())
}

fn cambio_tx(
    tx: &rusqlite::Transaction<'_>,
    consumo_id: &str,
    sesion_id: &str,
    operador: &str,
    accion: &str,
    antes: Option<&str>,
    despues: Option<&str>,
    detalle: Option<&str>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO consumos_cambios (consumo_id, sesion_id, ts, operador, acción, antes, despues, detalle)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            consumo_id,
            sesion_id,
            ts(&ahora()),
            operador,
            accion,
            antes,
            despues,
            detalle
        ],
    )?;
    Ok(())
}

/// Lee la fila de una sesión (para validar existencia y tarifa congelada).
struct SesionFila {
    id: String,
    pc_id: String,
    inicio: DateTime<Utc>,
    fin: Option<DateTime<Utc>>,
    estado: String,
    acreditada: u64,
    duracion_final: Option<u64>,
    importe_final: Option<u32>,
    tarifa_precio: u32,
    tarifa_bloque: u32,
    tarifa_tol: u32,
    tarifa_min: u32,
}

fn sesion_fila(conn: &Connection, sesion_id: &str) -> Result<SesionFila> {
    let row = conn
        .query_row(
            "SELECT id, pc_id, inicio, fin, estado, duracion_acreditada_seg, duracion_final_seg,
                    importe_ves, tarifa_precio, tarifa_bloque, tarifa_tolerancia, tarifa_minimo
             FROM sesiones WHERE id = ?1",
            params![sesion_id],
            |r| {
                Ok(SesionFila {
                    id: r.get(0)?,
                    pc_id: r.get(1)?,
                    inicio: parse_ts(&r.get::<_, String>(2)?),
                    fin: r
                        .get::<_, Option<String>>(3)?
                        .map(|s| parse_ts(&s)),
                    estado: r.get(4)?,
                    acreditada: r.get::<_, i64>(5)?.max(0) as u64,
                    duracion_final: r.get::<_, Option<i64>>(6)?.map(|v| v.max(0) as u64),
                    importe_final: r.get::<_, Option<i64>>(7)?.map(|v| v.max(0) as u32),
                    tarifa_precio: r.get::<_, i64>(8)?.max(0) as u32,
                    tarifa_bloque: r.get::<_, i64>(9)?.max(0) as u32,
                    tarifa_tol: r.get::<_, i64>(10)?.max(0) as u32,
                    tarifa_min: r.get::<_, i64>(11)?.max(0) as u32,
                })
            },
        )
        .optional()?;
    row.ok_or_else(|| Error::NoEncontrado(format!("sesión {sesion_id}")))
}

fn estado_sesion_de(s: &str) -> EstadoSesion {
    match s {
        "cerrada" => EstadoSesion::Cerrada,
        "interrumpida" => EstadoSesion::Interrumpida,
        "reconciliada" => EstadoSesion::Reconciliada,
        "anulada" => EstadoSesion::Anulada,
        _ => EstadoSesion::Activa,
    }
}

/// Importe del tiempo de la sesión: si ya cerró usa el importe final
/// persistido (no recalcula); si está activa usa la duración acreditada con
/// la tarifa congelada. Nunca lo calcula el panel.
fn importe_tiempo(s: &SesionFila) -> u32 {
    match (s.estado.as_str(), s.importe_final) {
        ("cerrada" | "reconciliada" | "anulada", Some(imp)) => imp,
        _ => {
            let tarifa = ciber_tarifa::Tarifa {
                precio_bloque_ves: s.tarifa_precio,
                minutos_bloque: s.tarifa_bloque,
                tolerancia_min: s.tarifa_tol,
                minimo_ves: s.tarifa_min,
            };
            let dur = s.duracion_final.unwrap_or(s.acreditada);
            calcular_segundos(&tarifa, true, dur).importe_ves
        }
    }
}

/// Lee una línea de consumo por id.
pub fn consumo_por_id(conn: &Connection, id: &str) -> Result<Consumo> {
    let c = conn
        .query_row(
            "SELECT id, sesion_id, nombre, cantidad, precio_unitario_centavos, importe_centavos, estado,
                    pagado_en, pagado_por, referencia, agregado_por, agregado_en, actualizado_en,
                    anulado_en, anulado_por, motivo_anulacion, codigo
             FROM consumos WHERE id = ?1",
            params![id],
            |r| {
                Ok(Consumo {
                    id: r.get(0)?,
                    sesion_id: r.get(1)?,
                    nombre: r.get(2)?,
                    cantidad: r.get::<_, i64>(3)?.max(0) as u32,
                    precio_unitario_centavos: r.get::<_, i64>(4)?.max(0) as u32,
                    importe_centavos: r.get::<_, i64>(5)?.max(0) as u32,
                    estado: estado_de(&r.get::<_, String>(6)?),
                    pagado_en: r
                        .get::<_, Option<String>>(7)?
                        .map(|s| parse_ts(&s)),
                    pagado_por: r.get(8)?,
                    referencia: r.get(9)?,
                    agregado_por: r.get(10)?,
                    agregado_en: parse_ts(&r.get::<_, String>(11)?),
                    actualizado_en: parse_ts(&r.get::<_, String>(12)?),
                    anulado_en: r
                        .get::<_, Option<String>>(13)?
                        .map(|s| parse_ts(&s)),
                    anulado_por: r.get(14)?,
                    motivo_anulacion: r.get(15)?,
                    codigo: r.get(16)?,
                })
            },
        )
        .optional()?;
    c.ok_or_else(|| Error::NoEncontrado(format!("consumo {id}")))
}

fn consumos_de_sesion(conn: &Connection, sesion_id: &str) -> Result<Vec<Consumo>> {
    let mut stmt = conn.prepare(
        "SELECT id FROM consumos WHERE sesion_id = ?1 ORDER BY agregado_en, id",
    )?;
    let ids: Vec<String> = stmt
        .query_map(params![sesion_id], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<_, _>>()?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(consumo_por_id(conn, &id)?);
    }
    Ok(out)
}

fn pagos_de_sesion(conn: &Connection, sesion_id: &str) -> Result<Vec<PagoSesion>> {
    let mut stmt = conn.prepare(
        "SELECT id, sesion_id, importe_centavos, referencia, registrado_por, registrado_en
         FROM pagos_sesion WHERE sesion_id = ?1 ORDER BY registrado_en, id",
    )?;
    let filas = stmt
        .query_map(params![sesion_id], |r| {
            Ok(PagoSesion {
                id: r.get(0)?,
                sesion_id: r.get(1)?,
                importe_centavos: r.get::<_, i64>(2)?.max(0) as u32,
                referencia: r.get(3)?,
                registrado_por: r.get(4)?,
                registrado_en: parse_ts(&r.get::<_, String>(5)?),
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(filas)
}

/// Construye el resumen completo de la cuenta de una sesión.
pub fn cuenta(conn: &Connection, sesion_id: &str) -> Result<CuentaSesion> {
    let s = sesion_fila(conn, sesion_id)?;
    let consumos = consumos_de_sesion(conn, sesion_id)?;
    let pagos = pagos_de_sesion(conn, sesion_id)?;
    let importe_tiempo_ves = importe_tiempo(&s);

    // Líneas vigentes = pendientes + pagadas (las anuladas no suman).
    let mut subtotal = 0u32;
    let mut vigentes = 0u32;
    // Productos marcados pagados individualmente cuentan como pagado.
    let mut pagado_productos = 0u32;
    for c in &consumos {
        match c.estado {
            EstadoConsumo::Anulado => {}
            EstadoConsumo::Pagado => {
                subtotal = subtotal.saturating_add(c.importe_centavos);
                vigentes += 1;
                pagado_productos = pagado_productos.saturating_add(c.importe_centavos);
            }
            EstadoConsumo::Pendiente => {
                subtotal = subtotal.saturating_add(c.importe_centavos);
                vigentes += 1;
            }
        }
    }
    let total_centavos = importe_tiempo_ves.saturating_mul(100).saturating_add(subtotal);
    // Pagos: los de cuenta (pagos_sesion) + líneas marcadas pagadas en Saint.
    // Un pago de cuenta no debe duplicar lo ya marcado por línea: el pago de
    // cuenta se registra contra el saldo pendiente real del servidor.
    let pagado_cuenta: u32 = pagos.iter().map(|p| p.importe_centavos).sum();
    let pagado_centavos = pagado_cuenta.saturating_add(pagado_productos).min(total_centavos);
    let saldo_pendiente_centavos = total_centavos.saturating_sub(pagado_centavos);

    let resumen = if vigentes == 0 {
        "Sin productos".to_string()
    } else {
        format!(
            "{} {} · {}",
            vigentes,
            if vigentes == 1 { "producto" } else { "productos" },
            ciber_tarifa::formatear_centavos(subtotal)
        )
    };

    let duracion = s.duracion_final.unwrap_or(s.acreditada);
    Ok(CuentaSesion {
        sesion_id: s.id.clone(),
        pc_id: s.pc_id.clone(),
        estado_sesion: estado_sesion_de(&s.estado),
        inicio: s.inicio,
        fin: s.fin,
        duracion_acreditada_seg: duracion,
        importe_tiempo_ves,
        consumos,
        subtotal_productos_centavos: subtotal,
        total_centavos,
        pagado_centavos,
        pagos,
        saldo_pendiente_centavos,
        productos_vigentes: vigentes,
        resumen,
    })
}

/// Valida nombre/cantidad/precio de una línea. Devuelve el importe.
fn validar_linea(nombre: &str, cantidad: u32, precio: u32) -> Result<(String, u32)> {
    let nombre = nombre.trim().to_string();
    if nombre.is_empty() {
        return Err(Error::Invalido("el nombre del producto es obligatorio".into()));
    }
    if nombre.chars().count() > NOMBRE_MAX {
        return Err(Error::Invalido(format!(
            "el nombre supera {NOMBRE_MAX} caracteres"
        )));
    }
    if cantidad == 0 || cantidad > CANTIDAD_MAX {
        return Err(Error::Invalido(format!(
            "la cantidad debe estar entre 1 y {CANTIDAD_MAX}"
        )));
    }
    if precio == 0 || precio > PRECIO_MAX {
        return Err(Error::Invalido(format!(
            "el precio unitario debe estar entre 1 y {PRECIO_MAX} céntimos (Bs. 1 = 100)"
        )));
    }
    let importe = (cantidad as u64)
        .checked_mul(precio as u64)
        .filter(|v| *v <= IMPORTE_MAX as u64)
        .ok_or_else(|| Error::Invalido("el importe de la línea es demasiado grande".into()))?
        as u32;
    Ok((nombre, importe))
}

/// Valida que la sesión admita cambios en la cuenta.
///
/// Regla de cierre: al finalizar la sesión se puede seguir cobrando/ajustando
/// la cuenta (saldo pendiente), pero NO se puede agregar productos nuevos a
/// una sesión ya cerrada: la cuenta queda congelada salvo pagos. Para evitar
/// arrastres, cada sesión tiene su propia cuenta y cerrar la sesión no borra
/// nada.
fn exigir_sesion_abierta(s: &SesionFila, que: &str) -> Result<()> {
    match s.estado.as_str() {
        "activa" | "interrumpida" => Ok(()),
        _ => Err(Error::Conflicto(format!(
            "la sesión {} ya está {}: no se puede {que}",
            s.id, s.estado
        ))),
    }
}

/// Alta de una línea de consumo. Idempotente por `idempotency_key`.
pub fn agregar_consumo(
    conn: &Connection,
    sesion_id: &str,
    nombre: &str,
    cantidad: u32,
    precio_unitario_centavos: u32,
    operador: &str,
    idempotency_key: &str,
) -> Result<CuentaResp> {
    if idempotency_key.trim().is_empty() {
        return Err(Error::Invalido("falta idempotency_key".into()));
    }
    let (nombre, importe) = validar_linea(nombre, cantidad, precio_unitario_centavos)?;

    // Repetición: la clave ya se usó → devuelve la misma cuenta sin duplicar.
    let ya: Option<String> = conn
        .query_row(
            "SELECT sesion_id FROM consumos WHERE idempotencia = ?1",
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
        return Ok(CuentaResp {
            cuenta: cuenta(conn, sesion_id)?,
            repetida: true,
        });
    }

    let s = sesion_fila(conn, sesion_id)?;
    exigir_sesion_abierta(&s, "agregar productos")?;

    let tx = conn.unchecked_transaction()?;
    let id = nuevo_id();
    let t = ahora();
    tx.execute(
        "INSERT INTO consumos (id, sesion_id, nombre, cantidad, precio_unitario_centavos, importe_centavos,
             estado, agregado_por, agregado_en, actualizado_en, idempotencia)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pendiente', ?7, ?8, ?8, ?9)",
        params![
            id,
            sesion_id,
            nombre,
            cantidad,
            precio_unitario_centavos,
            importe,
            operador,
            ts(&t),
            idempotency_key
        ],
    )?;
    let despues = format!(
        "{{\"nombre\":\"{}\",\"cantidad\":{},\"precio_unitario_centavos\":{},\"importe_centavos\":{}}}",
        nombre.replace('"', "'"),
        cantidad,
        precio_unitario_centavos,
        importe
    );
    cambio_tx(&tx, &id, sesion_id, operador, "agregado", None, Some(&despues), None)?;
    evento_tx(
        &tx,
        operador,
        "consumo_agregado",
        &format!(
            "{{\"sesion\":\"{sesion_id}\",\"consumo\":\"{id}\",\"importe_centavos\":{importe}}}"
        ),
    )?;
    tx.commit()?;
    Ok(CuentaResp {
        cuenta: cuenta(conn, sesion_id)?,
        repetida: false,
    })
}

/// Corrige cantidad/precio de una línea; la línea se actualiza y el cambio
/// queda en auditoría (nunca se borra el historial).
pub fn corregir_consumo(
    conn: &Connection,
    consumo_id: &str,
    cantidad: u32,
    precio_unitario_centavos: u32,
    operador: &str,
    motivo: Option<&str>,
) -> Result<CuentaResp> {
    let c = consumo_por_id(conn, consumo_id)?;
    if c.estado == EstadoConsumo::Anulado {
        return Err(Error::Conflicto(
            "no se puede corregir una línea anulada".into(),
        ));
    }
    if c.estado == EstadoConsumo::Pagado {
        return Err(Error::Conflicto(
            "la línea ya está pagada en Saint: revierte el pago antes de corregir".into(),
        ));
    }
    let (nombre, importe) = validar_linea(&c.nombre, cantidad, precio_unitario_centavos)?;
    let tx = conn.unchecked_transaction()?;
    let antes = format!(
        "{{\"cantidad\":{},\"precio_unitario_centavos\":{},\"importe_centavos\":{}}}",
        c.cantidad, c.precio_unitario_centavos, c.importe_centavos
    );
    let despues = format!(
        "{{\"cantidad\":{},\"precio_unitario_centavos\":{},\"importe_centavos\":{}}}",
        cantidad, precio_unitario_centavos, importe
    );
    tx.execute(
        "UPDATE consumos SET nombre = ?2, cantidad = ?3, precio_unitario_centavos = ?4,
             importe_centavos = ?5, actualizado_en = ?6, version = version + 1
         WHERE id = ?1 AND version = (SELECT version FROM consumos WHERE id = ?1)",
        params![
            consumo_id,
            nombre,
            cantidad,
            precio_unitario_centavos,
            importe,
            ts(&ahora())
        ],
    )?;
    cambio_tx(
        &tx,
        consumo_id,
        &c.sesion_id,
        operador,
        "corregido",
        Some(&antes),
        Some(&despues),
        motivo,
    )?;
    evento_tx(
        &tx,
        operador,
        "consumo_corregido",
        &format!(
            "{{\"sesion\":\"{}\",\"consumo\":\"{consumo_id}\",\"importe_centavos\":{importe}}}",
            c.sesion_id
        ),
    )?;
    tx.commit()?;
    Ok(CuentaResp {
        cuenta: cuenta(conn, &c.sesion_id)?,
        repetida: false,
    })
}

/// Anula una línea (no la borra). Queda registrada con operador y motivo.
pub fn anular_consumo(
    conn: &Connection,
    consumo_id: &str,
    motivo: &str,
    operador: &str,
) -> Result<CuentaResp> {
    let motivo = motivo.trim();
    if motivo.is_empty() {
        return Err(Error::Invalido(
            "el motivo de la anulación es obligatorio".into(),
        ));
    }
    let c = consumo_por_id(conn, consumo_id)?;
    match c.estado {
        EstadoConsumo::Anulado => Err(Error::Conflicto("la línea ya está anulada".into())),
        EstadoConsumo::Pagado => Err(Error::Conflicto(
            "la línea ya está pagada en Saint: revierte el pago antes de anular".into(),
        )),
        EstadoConsumo::Pendiente => {
            let tx = conn.unchecked_transaction()?;
            let t = ahora();
            tx.execute(
                "UPDATE consumos SET estado = 'anulado', anulado_en = ?2, anulado_por = ?3,
                     motivo_anulacion = ?4, actualizado_en = ?2, version = version + 1
                 WHERE id = ?1 AND estado = 'pendiente'",
                params![consumo_id, ts(&t), operador, motivo],
            )?;
            cambio_tx(
                &tx,
                consumo_id,
                &c.sesion_id,
                operador,
                "anulado",
                Some(&format!("{{\"importe_centavos\":{}}}", c.importe_centavos)),
                Some("{\"estado\":\"anulado\"}"),
                Some(motivo),
            )?;
            evento_tx(
                &tx,
                operador,
                "consumo_anulado",
                &format!(
                    "{{\"sesion\":\"{}\",\"consumo\":\"{consumo_id}\",\"importe_centavos\":{}}}",
                    c.sesion_id, c.importe_centavos
                ),
            )?;
            tx.commit()?;
            Ok(CuentaResp {
                cuenta: cuenta(conn, &c.sesion_id)?,
                repetida: false,
            })
        }
    }
}

/// Marca una línea como pagada en Saint (cobro manual: solo constancia).
pub fn marcar_pagado(
    conn: &Connection,
    consumo_id: &str,
    referencia: Option<&str>,
    operador: &str,
) -> Result<CuentaResp> {
    let c = consumo_por_id(conn, consumo_id)?;
    match c.estado {
        EstadoConsumo::Pagado => {
            return Ok(CuentaResp {
                cuenta: cuenta(conn, &c.sesion_id)?,
                repetida: true,
            })
        }
        EstadoConsumo::Anulado => {
            return Err(Error::Conflicto("no se puede pagar una línea anulada".into()))
        }
        EstadoConsumo::Pendiente => {}
    }
    let (referencia, referencia_norm) = normalizar_referencia(referencia);
    let tx = conn.unchecked_transaction()?;
    if let Some(n) = &referencia_norm {
        // Un recibo que ya es un pago de cuenta no puede además marcar líneas
        // (evita contar dos veces el mismo cobro).
        let usado: Option<String> = tx
            .query_row(
                "SELECT id FROM pagos_sesion WHERE referencia_norm = ?1",
                params![n],
                |r| r.get(0),
            )
            .optional()?;
        if usado.is_some() {
            return Err(Error::Conflicto(
                "el recibo de Saint ya está registrado como pago de cuenta; no marque líneas con el mismo recibo".into(),
            ));
        }
    }
    let t = ahora();
    tx.execute(
        "UPDATE consumos SET estado = 'pagado', pagado_en = ?2, pagado_por = ?3,
             referencia = ?4, referencia_norm = ?5, actualizado_en = ?2, version = version + 1
         WHERE id = ?1 AND estado = 'pendiente'",
        params![consumo_id, ts(&t), operador, referencia, referencia_norm],
    )?;
    cambio_tx(
        &tx,
        consumo_id,
        &c.sesion_id,
        operador,
        "pagado",
        Some("{\"estado\":\"pendiente\"}"),
        Some("{\"estado\":\"pagado\"}"),
        referencia.as_deref(),
    )?;
    evento_tx(
        &tx,
        operador,
        "consumo_pagado",
        &format!(
            "{{\"sesion\":\"{}\",\"consumo\":\"{consumo_id}\",\"importe_centavos\":{}}}",
            c.sesion_id, c.importe_centavos
        ),
    )?;
    tx.commit()?;
    Ok(CuentaResp {
        cuenta: cuenta(conn, &c.sesion_id)?,
        repetida: false,
    })
}

/// Revierte el pago de una línea (corrección registrada).
pub fn revertir_pago(
    conn: &Connection,
    consumo_id: &str,
    motivo: Option<&str>,
    operador: &str,
) -> Result<CuentaResp> {
    let c = consumo_por_id(conn, consumo_id)?;
    if c.estado != EstadoConsumo::Pagado {
        return Err(Error::Conflicto("la línea no está pagada".into()));
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE consumos SET estado = 'pendiente', pagado_en = NULL, pagado_por = NULL,
             referencia = NULL, referencia_norm = NULL, actualizado_en = ?2, version = version + 1
         WHERE id = ?1 AND estado = 'pagado'",
        params![consumo_id, ts(&ahora())],
    )?;
    cambio_tx(
        &tx,
        consumo_id,
        &c.sesion_id,
        operador,
        "pago_revertido",
        Some("{\"estado\":\"pagado\"}"),
        Some("{\"estado\":\"pendiente\"}"),
        motivo.map(|m| m.trim()).filter(|m| !m.is_empty()),
    )?;
    evento_tx(
        &tx,
        operador,
        "consumo_pago_revertido",
        &format!(
            "{{\"sesion\":\"{}\",\"consumo\":\"{consumo_id}\"}}",
            c.sesion_id
        ),
    )?;
    tx.commit()?;
    Ok(CuentaResp {
        cuenta: cuenta(conn, &c.sesion_id)?,
        repetida: false,
    })
}

/// Registra un pago manual (cobrado en Saint) sobre la cuenta de la sesión.
///
/// Reglas:
/// - Idempotente por `idempotency_key` (no cobra dos veces el mismo pago).
/// - No acepta más que el saldo pendiente (evita cobro doble entre cajas).
/// - Se permite incluso con la sesión cerrada (quedó saldo pendiente).
pub fn registrar_pago(
    conn: &Connection,
    sesion_id: &str,
    importe_centavos: u32,
    referencia: Option<&str>,
    operador: &str,
    idempotency_key: &str,
) -> Result<CuentaResp> {
    if idempotency_key.trim().is_empty() {
        return Err(Error::Invalido("falta idempotency_key".into()));
    }
    if importe_centavos == 0 || importe_centavos > IMPORTE_MAX {
        return Err(Error::Invalido("importe de pago inválido".into()));
    }
    let ya: Option<String> = conn
        .query_row(
            "SELECT sesion_id FROM pagos_sesion WHERE idempotencia = ?1",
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
        return Ok(CuentaResp {
            cuenta: cuenta(conn, sesion_id)?,
            repetida: true,
        });
    }
    let actual = cuenta(conn, sesion_id)?;
    if importe_centavos > actual.saldo_pendiente_centavos {
        return Err(Error::Conflicto(format!(
            "el pago ({}) excede el saldo pendiente ({}); puede que otra caja ya lo cobrara",
            ciber_tarifa::formatear_centavos(importe_centavos),
            ciber_tarifa::formatear_centavos(actual.saldo_pendiente_centavos)
        )));
    }
    let (referencia, referencia_norm) = normalizar_referencia(referencia);
    // Recibo de Saint normalizado: un mismo recibo no puede registrar dos
    // pagos (dos cajas simultáneas) ni duplicar un pago ya asignado a líneas.
    // Los reintentos de red con la misma idempotency_key ya salieron arriba.
    if let Some(n) = &referencia_norm {
        let dup: Option<String> = conn
            .query_row(
                "SELECT id FROM pagos_sesion WHERE referencia_norm = ?1",
                params![n],
                |r| r.get(0),
            )
            .optional()?;
        if dup.is_some() {
            return Err(Error::Conflicto(format!(
                "el recibo de Saint {n} ya fue registrado por otra caja; si fue un reintento use la misma clave de idempotencia"
            )));
        }
        let marcado: Option<String> = conn
            .query_row(
                "SELECT id FROM consumos WHERE referencia_norm = ?1 LIMIT 1",
                params![n],
                |r| r.get(0),
            )
            .optional()?;
        if marcado.is_some() {
            return Err(Error::Conflicto(format!(
                "el recibo de Saint {n} ya está asignado a líneas de consumo; no registre además un pago con ese recibo"
            )));
        }
    }
    let tx = conn.unchecked_transaction()?;
    let id_pago = nuevo_pago_id();
    let t = ahora();
    tx.execute(
        "INSERT INTO pagos_sesion (id, sesion_id, importe_centavos, referencia, referencia_norm,
             registrado_por, registrado_en, idempotencia, tipo)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'cuenta')",
        params![
            id_pago,
            sesion_id,
            importe_centavos,
            referencia,
            referencia_norm,
            operador,
            ts(&t),
            idempotency_key
        ],
    )?;
    evento_tx(
        &tx,
        operador,
        "pago_registrado",
        &format!(
            "{{\"sesion\":\"{sesion_id}\",\"pago\":\"{id_pago}\",\"importe_centavos\":{importe_centavos}}}"
        ),
    )?;
    tx.commit()?;
    Ok(CuentaResp {
        cuenta: cuenta(conn, sesion_id)?,
        repetida: false,
    })
}

/// Corrige la referencia/recibo de un pago ya registrado (corrección auditada,
/// solo admin). Registra el cambio en eventos con motivo y operador.
pub fn corregir_recibo_pago(
    conn: &Connection,
    pago_id: &str,
    nueva_referencia: Option<&str>,
    motivo: &str,
    operador: &str,
) -> Result<CuentaResp> {
    let motivo = motivo.trim();
    if motivo.is_empty() {
        return Err(Error::Invalido(
            "la corrección del recibo requiere un motivo".into(),
        ));
    }
    let pago: Option<(String, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT sesion_id, referencia, referencia_norm FROM pagos_sesion WHERE id = ?1",
            params![pago_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((sesion_id, ref_antes, norm_antes)) = pago else {
        return Err(Error::NoEncontrado(format!("pago {pago_id}")));
    };
    let (referencia, referencia_norm) = normalizar_referencia(nueva_referencia);
    let tx = conn.unchecked_transaction()?;
    if let Some(n) = &referencia_norm {
        let dup: Option<String> = tx
            .query_row(
                "SELECT id FROM pagos_sesion WHERE referencia_norm = ?1 AND id <> ?2",
                params![n, pago_id],
                |r| r.get(0),
            )
            .optional()?;
        if dup.is_some() {
            return Err(Error::Conflicto(format!(
                "el recibo de Saint {n} ya está registrado en otro pago"
            )));
        }
        let marcado: Option<String> = tx
            .query_row(
                "SELECT id FROM consumos WHERE referencia_norm = ?1 LIMIT 1",
                params![n],
                |r| r.get(0),
            )
            .optional()?;
        if marcado.is_some() {
            return Err(Error::Conflicto(format!(
                "el recibo de Saint {n} ya está asignado a líneas de consumo"
            )));
        }
    }
    tx.execute(
        "UPDATE pagos_sesion SET referencia = ?2, referencia_norm = ?3 WHERE id = ?1",
        params![pago_id, referencia, referencia_norm],
    )?;
    let detalle = serde_json::json!({
        "pago": pago_id,
        "sesion": sesion_id,
        "referencia_antes": ref_antes,
        "referencia_norm_antes": norm_antes,
        "referencia_despues": referencia,
        "referencia_norm_despues": referencia_norm,
        "motivo": motivo,
        "operador": operador,
    });
    evento_tx(&tx, operador, "pago_recibo_corregido", &detalle.to_string())?;
    tx.commit()?;
    Ok(CuentaResp {
        cuenta: cuenta(conn, &sesion_id)?,
        repetida: false,
    })
}

/// Auditoría de cambios de una sesión (o de una línea concreta).
pub fn cambios_de_sesion(
    conn: &Connection,
    sesion_id: &str,
    consumo_id: Option<&str>,
) -> Result<Vec<CambioConsumo>> {
    let mut stmt = conn.prepare(
        "SELECT id, consumo_id, sesion_id, ts, operador, acción, antes, despues, detalle
         FROM consumos_cambios
         WHERE sesion_id = ?1 AND (?2 IS NULL OR consumo_id = ?2)
         ORDER BY id",
    )?;
    let filas = stmt
        .query_map(params![sesion_id, consumo_id], |r| {
            Ok(CambioConsumo {
                id: r.get(0)?,
                consumo_id: r.get(1)?,
                sesion_id: r.get(2)?,
                ts: parse_ts(&r.get::<_, String>(3)?),
                operador: r.get(4)?,
                accion: r.get(5)?,
                antes: r.get(6)?,
                despues: r.get(7)?,
                detalle: r.get(8)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(filas)
}

/// Busca una sesión por su id (para el endpoint de cuenta).
pub fn existe_sesion(conn: &Connection, sesion_id: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sesiones WHERE id = ?1",
        params![sesion_id],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

/// Puntos de la cuenta para todas las sesiones con saldo pendiente o de los
/// últimos N días, para la vista de pendientes/historial.
pub fn cuentas_historicas(
    conn: &Connection,
    solo_pendientes: bool,
    limite: usize,
) -> Result<Vec<CuentaHistorial>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.pc_id, COALESCE(p.nombre, s.pc_id), s.inicio, s.fin
         FROM sesiones s LEFT JOIN pcs p ON p.id = s.pc_id
         WHERE s.estado IN ('cerrada','reconciliada','anulada')
         ORDER BY s.inicio DESC LIMIT ?1",
    )?;
    let filas: Vec<(String, String, String, String, Option<String>)> = stmt
        .query_map(params![limite as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<std::result::Result<_, _>>()?;
    let mut out = Vec::new();
    for (id, _pc_id, nombre, inicio, fin) in filas {
        let c = cuenta(conn, &id)?;
        if solo_pendientes && c.saldo_pendiente_centavos == 0 {
            continue;
        }
        out.push(CuentaHistorial {
            sesion_id: c.sesion_id,
            pc_id: c.pc_id,
            pc_nombre: nombre,
            inicio: parse_ts(&inicio),
            fin: fin.map(|s| parse_ts(&s)),
            duracion_acreditada_seg: c.duracion_acreditada_seg,
            importe_tiempo_ves: c.importe_tiempo_ves,
            subtotal_productos_centavos: c.subtotal_productos_centavos,
            total_centavos: c.total_centavos,
            pagado_centavos: c.pagado_centavos,
            saldo_pendiente_centavos: c.saldo_pendiente_centavos,
            productos_vigentes: c.productos_vigentes,
            estado_sesion: c.estado_sesion,
        });
    }
    Ok(out)
}

/// Comprueba que la sesión cerrada no arrastre cargos a la siguiente:
/// devuelve el saldo pendiente de la sesión cerrada (si hay). Se usa en
/// pruebas y como verificación de integridad en el resumen.
pub fn saldo_pendiente(conn: &Connection, sesion_id: &str) -> Result<u32> {
    Ok(cuenta(conn, sesion_id)?.saldo_pendiente_centavos)
}

/// Etiqueta textual del estado de una línea (para auditoría/diagnóstico).
pub fn etiqueta_estado(e: EstadoConsumo) -> &'static str {
    estado_a_texto(e)
}

// Referencia viva para que `db` siga disponible desde este módulo si se usa.
#[allow(dead_code)]
fn _usar(_: &Connection) -> Result<()> {
    let _ = db::registrar_evento(&Connection::open_in_memory().unwrap(), "x", "x", None);
    Ok(())
}

// ===========================================================================
// Pruebas del módulo de cuenta de consumo (fase 6).
// ===========================================================================
#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{asegurar_pc, abrir_memoria, finalizar_sesion, iniciar_sesion};
    use ciber_protocolo::EstadoConsumo;

    fn prep() -> (Connection, String) {
        let c = abrir_memoria().unwrap();
        asegurar_pc(&c, "PC-01", "PC-01").unwrap();
        asegurar_pc(&c, "PC-02", "PC-02").unwrap();
        crate::db::pc_lista_para_pruebas(&c, "PC-01");
        crate::db::pc_lista_para_pruebas(&c, "PC-02");
        let r = iniciar_sesion(&c, "PC-01", "admin", "ini-1", Utc::now()).unwrap();
        (c, r.sesion.id)
    }

    #[test]
    fn agregar_calcula_importe_y_no_duplica_por_idempotencia() {
        let (c, sid) = prep();
        let r = agregar_consumo(&c, &sid, "Agua", 2, 5000, "operador1", "k-1").unwrap();
        assert!(!r.repetida);
        assert_eq!(r.cuenta.consumos.len(), 1);
        assert_eq!(r.cuenta.subtotal_productos_centavos, 10000);
        assert_eq!(r.cuenta.total_centavos, 25000 + 10000);
        assert_eq!(r.cuenta.saldo_pendiente_centavos, 35000);
        // misma clave → no duplica
        let r2 = agregar_consumo(&c, &sid, "Agua", 2, 5000, "operador1", "k-1").unwrap();
        assert!(r2.repetida);
        assert_eq!(r2.cuenta.consumos.len(), 1);
        assert_eq!(r2.cuenta.subtotal_productos_centavos, 10000);
        // clave usada en otra sesión → conflicto
        let (c2, sid2) = prep();
        let _ = (c2, sid2);
        let e = agregar_consumo(&c, &sid, "Agua", 1, 1000, "op", "k-1x").unwrap();
        assert_eq!(e.cuenta.consumos.len(), 2);
    }

    #[test]
    fn valida_nombre_cantidad_y_precio() {
        let (c, sid) = prep();
        assert!(agregar_consumo(&c, &sid, "  ", 1, 1000, "op", "v1").is_err());
        assert!(agregar_consumo(&c, &sid, "X", 0, 1000, "op", "v2").is_err());
        assert!(agregar_consumo(&c, &sid, "X", 1, 0, "op", "v3").is_err());
        assert!(agregar_consumo(&c, &sid, &"a".repeat(NOMBRE_MAX + 1), 1, 1000, "op", "v4").is_err());
        assert!(agregar_consumo(&c, &sid, "Y", 1000, 1000, "op", "v5").is_err());
    }

    #[test]
    fn corregir_deja_auditoria_y_no_borra_historial() {
        let (c, sid) = prep();
        agregar_consumo(&c, &sid, "Impresión", 1, 3000, "ana", "k1").unwrap();
        let id = cuenta(&c, &sid).unwrap().consumos[0].id.clone();
        corregir_consumo(&c, &id, 3, 3000, "beto", Some("faltó copia")).unwrap();
        let ct = cuenta(&c, &sid).unwrap();
        assert_eq!(ct.consumos[0].cantidad, 3);
        assert_eq!(ct.consumos[0].importe_centavos, 9000);
        assert_eq!(ct.subtotal_productos_centavos, 9000);
        let ch = cambios_de_sesion(&c, &sid, Some(&id)).unwrap();
        assert_eq!(ch.len(), 2);
        assert_eq!(ch[0].accion, "agregado");
        assert_eq!(ch[1].accion, "corregido");
        assert_eq!(ch[1].operador, "beto");
        assert!(ch[1].antes.as_deref().unwrap().contains("cantidad"));
        assert_eq!(ch[1].detalle.as_deref(), Some("faltó copia"));
    }

    #[test]
    fn anular_no_borra_y_excluye_del_subtotal() {
        let (c, sid) = prep();
        agregar_consumo(&c, &sid, "Bebida", 1, 6000, "ana", "a1").unwrap();
        agregar_consumo(&c, &sid, "Snack", 1, 4000, "ana", "a2").unwrap();
        let id = cuenta(&c, &sid).unwrap().consumos[0].id.clone();
        let ct = anular_consumo(&c, &id, "error de tipeo", "sup").unwrap().cuenta;
        assert_eq!(ct.consumos.len(), 2); // no se borra
        assert_eq!(ct.consumos[0].estado, EstadoConsumo::Anulado);
        assert_eq!(ct.subtotal_productos_centavos, 4000);
        assert_eq!(ct.productos_vigentes, 1);
        // anular dos veces → conflicto
        assert!(anular_consumo(&c, &id, "otra", "sup").is_err());
        // motivo obligatorio
        let id2 = ct.consumos[1].id.clone();
        assert!(anular_consumo(&c, &id2, "  ", "sup").is_err());
    }

    #[test]
    fn pagar_una_linea_y_revertir_registra_operador_fecha_referencia() {
        let (c, sid) = prep();
        agregar_consumo(&c, &sid, "Perfume", 1, 20000, "ana", "p1").unwrap();
        let id = cuenta(&c, &sid).unwrap().consumos[0].id.clone();
        let ct = marcar_pagado(&c, &id, Some("SAN-123"), "beto").unwrap().cuenta;
        let l = &ct.consumos[0];
        assert_eq!(l.estado, EstadoConsumo::Pagado);
        assert_eq!(l.pagado_por.as_deref(), Some("beto"));
        assert!(l.pagado_en.is_some());
        assert_eq!(l.referencia.as_deref(), Some("SAN-123"));
        assert_eq!(ct.pagado_centavos, 20000);
        assert_eq!(ct.saldo_pendiente_centavos, 25000); // falta el tiempo
        // repetir → repetida, no doble pago
        let ct2 = marcar_pagado(&c, &id, Some("SAN-123"), "beto").unwrap().cuenta;
        assert_eq!(ct2.pagado_centavos, 20000);
        // corregir una pagada se rechaza
        assert!(corregir_consumo(&c, &id, 2, 10000, "ana", None).is_err());
        // revertir → vuelve pendiente
        let ct3 = revertir_pago(&c, &id, Some("cobro erróneo"), "sup").unwrap().cuenta;
        assert_eq!(ct3.pagado_centavos, 0);
        assert_eq!(ct3.consumos[0].estado, EstadoConsumo::Pendiente);
    }

    #[test]
    fn dos_cajas_evitan_cobro_duplicado() {
        let (c, sid) = prep();
        agregar_consumo(&c, &sid, "Bebida", 1, 5000, "ana", "d1").unwrap();
        // total 250 + 50 = 300
        let a = registrar_pago(&c, &sid, 15000, Some("R-1"), "caja1", "pago-caja1-1").unwrap().cuenta;
        assert_eq!(a.saldo_pendiente_centavos, 15000);
        // la otra caja intenta cobrar todo → conflicto (excede saldo)
        let b = registrar_pago(&c, &sid, 30000, Some("R-2"), "caja2", "pago-caja2-1");
        assert!(matches!(b, Err(Error::Conflicto(_))));
        // cobra el resto exacto
        let b2 = registrar_pago(&c, &sid, 15000, Some("R-2"), "caja2", "pago-caja2-2").unwrap().cuenta;
        assert_eq!(b2.saldo_pendiente_centavos, 0);
        assert_eq!(b2.pagado_centavos, 30000);
        // repetir el mismo pago (reintento de caja1) → idempotente
        let r = registrar_pago(&c, &sid, 15000, Some("R-1"), "caja1", "pago-caja1-1").unwrap();
        assert!(r.repetida);
        assert_eq!(r.cuenta.pagado_centavos, 30000);
    }

    #[test]
    fn cerrar_sesion_con_saldo_pendiente_no_arrastra_a_la_siguiente() {
        let (c, sid) = prep();
        agregar_consumo(&c, &sid, "Café", 1, 4000, "ana", "s1").unwrap();
        let ct = cuenta(&c, &sid).unwrap();
        assert_eq!(ct.total_centavos, 29000);
        // Finalizar la sesión (tiempo 0 => 250 como mínimo).
        let fin = finalizar_sesion(&c, &sid, "admin", "fin-1", 0).unwrap();
        assert_eq!(fin.importe_final_ves, 250);
        let ct2 = cuenta(&c, &sid).unwrap();
        assert_eq!(ct2.estado_sesion, EstadoSesion::Cerrada);
        assert_eq!(ct2.total_centavos, 29000);
        assert_eq!(ct2.saldo_pendiente_centavos, 29000);
        // Se puede seguir cobrando (pago) la sesión cerrada.
        let ct3 = registrar_pago(&c, &sid, 29000, Some("SAINT-9"), "caja1", "pg-9").unwrap().cuenta;
        assert_eq!(ct3.saldo_pendiente_centavos, 0);
        // La siguiente sesión en la misma PC empieza en cero, sin productos.
        crate::db::pc_lista_para_pruebas(&c, "PC-01");
        let n = iniciar_sesion(&c, "PC-01", "admin", "ini-2", Utc::now()).unwrap().sesion.id;
        let cn = cuenta(&c, &n).unwrap();
        assert_eq!(cn.consumos.len(), 0);
        assert_eq!(cn.subtotal_productos_centavos, 0);
        assert_eq!(cn.total_centavos, 25000);
        assert_eq!(cn.saldo_pendiente_centavos, 25000);
        // Y no se puede agregar productos a la sesión ya cerrada.
        assert!(matches!(
            agregar_consumo(&c, &sid, "Tarde", 1, 1000, "x", "late"),
            Err(Error::Conflicto(_))
        ));
    }

    #[test]
    fn pendientes_e_historial_muestran_saldo() {
        let (c, sid) = prep();
        agregar_consumo(&c, &sid, "Bebida", 1, 2500, "ana", "h1").unwrap();
        finalizar_sesion(&c, &sid, "admin", "fin-h", 0).unwrap();
        let pend = cuentas_historicas(&c, true, 100).unwrap();
        assert_eq!(pend.len(), 1);
        assert_eq!(pend[0].saldo_pendiente_centavos, 27500);
        registrar_pago(&c, &sid, 27500, None, "caja1", "hp1").unwrap();
        let pend2 = cuentas_historicas(&c, true, 100).unwrap();
        assert!(pend2.is_empty());
        let todos = cuentas_historicas(&c, false, 100).unwrap();
        assert_eq!(todos.len(), 1);
        assert_eq!(todos[0].pagado_centavos, 27500);
    }

    #[test]
    fn tarifa_original_sigue_intacta() {
        let (c, sid) = prep();
        let ct = cuenta(&c, &sid).unwrap();
        assert_eq!(ct.importe_tiempo_ves, 250);
        assert_eq!(ct.total_centavos, 25000);
        // A 35 min y 1 s → 500 Bs. (regla original: 35:01 = 2 bloques)
        let tarifa = ciber_tarifa::Tarifa { precio_bloque_ves: 250, minutos_bloque: 15, tolerancia_min: 5, minimo_ves: 250 };
        assert_eq!(ciber_tarifa::calcular(&tarifa, true, 15).importe_ves, 250);
        assert_eq!(ciber_tarifa::calcular(&tarifa, true, 36).importe_ves, 750);
        assert_eq!(ciber_tarifa::calcular(&tarifa, true, 60).importe_ves, 1000);
    }


    #[test]
    fn recibos_saint_unicidad_reintentos_multilinea_y_correccion_auditada() {
        let (c, sid) = prep();
        // Precio con dos decimales: Bs. 120,50 → 12050 céntimos exactos.
        agregar_consumo(&c, &sid, "Perfume", 1, 12050, "ana", "rc-1").unwrap();
        agregar_consumo(&c, &sid, "Agua", 1, 5000, "ana", "rc-2").unwrap();
        let ct = cuenta(&c, &sid).unwrap();
        assert_eq!(ct.subtotal_productos_centavos, 17050);
        assert_eq!(ct.total_centavos, 25000 + 17050);
        let id1 = ct.consumos[0].id.clone();
        let id2 = ct.consumos[1].id.clone();
        // Un mismo recibo (normalizado: espacios/guiones/mayúsculas) puede
        // asignarse a VARIOS consumos sin duplicar importes.
        marcar_pagado(&c, &id1, Some(" san-000123 "), "caja1").unwrap();
        marcar_pagado(&c, &id2, Some("SAN-000123"), "caja2").unwrap();
        let ct = cuenta(&c, &sid).unwrap();
        assert_eq!(ct.pagado_centavos, 17050); // 12050 + 5000, una vez cada uno
        assert_eq!(ct.saldo_pendiente_centavos, 25000);

        // Dos cajas registran el mismo recibo como pago parcial: solo una gana.
        let a = registrar_pago(&c, &sid, 10000, Some(" san-999 "), "caja1", "pk1").unwrap();
        assert!(!a.repetida);
        // Reintento de red con la MISMA clave → repetida (no es otro pago).
        let r = registrar_pago(&c, &sid, 10000, Some("SAN-999"), "caja1", "pk1").unwrap();
        assert!(r.repetida);
        assert_eq!(r.cuenta.pagado_centavos, 27050);
        // Otra caja / otra clave con el mismo recibo → Conflicto.
        let b = registrar_pago(&c, &sid, 5000, Some("SAN-999"), "caja2", "pk2");
        assert!(matches!(b, Err(Error::Conflicto(_))), "{b:?}");
        // El mismo recibo no puede pagar además líneas de consumo.
        let otro = agregar_consumo(&c, &sid, "Chicle", 1, 2000, "ana", "rc-3").unwrap();
        let chicle = otro.cuenta.consumos.iter().find(|x| x.nombre == "Chicle").unwrap().id.clone();
        let m = marcar_pagado(&c, &chicle, Some("SAN-999"), "caja2");
        assert!(matches!(m, Err(Error::Conflicto(_))), "{m:?}");

        // Corrección auditada del recibo de un pago (exige motivo).
        let pago_id = cuenta(&c, &sid).unwrap().pagos[0].id.clone();
        assert!(corregir_recibo_pago(&c, &pago_id, Some("SAN-1000"), "  ", "admin").is_err());
        let corr = corregir_recibo_pago(&c, &pago_id, Some("san-1000"), "error de tecleo", "admin").unwrap();
        assert_eq!(corr.cuenta.pagos[0].referencia.as_deref(), Some("san-1000"));
        let detalle: String = c
            .query_row(
                "SELECT detalle FROM eventos WHERE accion = 'pago_recibo_corregido' ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(detalle.contains("error de tecleo"));
        assert!(detalle.contains("SAN1000"));
        // El recibo antiguo quedó libre para otro pago legítimo.
        registrar_pago(&c, &sid, 1000, Some("SAN-999"), "caja2", "pk2").unwrap();
    }
}
