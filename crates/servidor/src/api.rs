//! API LAN de `ciber-servidor` (Axum) — FASE 2.
//!
//! Escucha solo en la interfaz/puerto configurados (LAN). TLS con certificado
//! autofirmado generado en el servidor: el panel/agente fija la huella SHA-256
//! del certificado (opción A de enrolamiento). `--dev-insecure` (HTTP plano)
//! solo se permite en loopback (localhost), nunca en la LAN.

use crate::auth;
use crate::consumos as dom;
use crate::db::{self, Error};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use ciber_protocolo::{
    AgregarConsumoReq, AnularConsumoReq, CambiarTarifaReq, CambioConsumo, CatalogoEstado,
    CatalogoImportacion, CatalogoProducto, ConfigCatalogoReq, CorregirConsumoReq, CuentaHistorial,
    CuentaResp, CuentaSesion, ErrorApi, EscanearReq, EscanearResp, EstadoPc, EstadoResp,
    FinalizarSesionReq, FinalizarSesionResp, HeartbeatAgente, HeartbeatResp, IniciarSesionReq,
    IniciarSesionResp, LoginReq, LoginResp, MarcarPagadoReq, RegistrarPagoReq, RevertirPagoReq,
    Rol, SaludResp, SesionHistorial, TarifaDto, API_VERSION,
};
use ciber_tarifa::Tarifa;
use rusqlite::Connection;
use serde::Deserialize;
use std::sync::{Arc, Mutex};

pub const SERVIDOR_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Estado compartido de la API.
pub struct AppState {
    /// SQLite protegido por mutex: operaciones cortas, un solo escritor.
    pub db: Mutex<Connection>,
    /// Reloj monotónico por sesión (acreditación de tiempo verificado).
    pub reloj: Mutex<db::RelojSesiones>,
    pub modo_inseguro: bool,
}

pub type SharedState = Arc<AppState>;

/// Convierte un fallo de dominio en respuesta HTTP con `ErrorApi`.
fn respuesta_error(e: Error) -> Response {
    let (codigo, msg) = match &e {
        Error::NoEncontrado(s) => (StatusCode::NOT_FOUND, s.clone()),
        Error::Conflicto(s) => (StatusCode::CONFLICT, s.clone()),
        Error::NoAutorizado(s) => (StatusCode::UNAUTHORIZED, s.clone()),
        Error::Invalido(s) => (StatusCode::BAD_REQUEST, s.clone()),
        Error::Base(s) => (StatusCode::INTERNAL_SERVER_ERROR, s.clone()),
    };
    (
        codigo,
        Json(ErrorApi {
            error: codigo.to_string(),
            detalle: Some(msg),
            codigo: codigo.as_u16(),
        }),
    )
        .into_response()
}

/// Extrae el token `Authorization: Bearer <token>`.
fn bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|s| s.trim().to_string())
}

/// Exige token admin válido; devuelve (usuario, rol).
fn exigir_admin(state: &AppState, headers: &HeaderMap) -> Result<(String, String), Error> {
    let token = bearer(headers).ok_or_else(|| Error::NoAutorizado("falta Authorization".into()))?;
    let conn = state.db.lock().map_err(|_| Error::Base("mutex".into()))?;
    auth::validar_token_admin(&conn, &token)
}

fn exigir_admin_role(state: &AppState, headers: &HeaderMap) -> Result<(String, String), Error> {
    let (u, r) = exigir_admin(state, headers)?;
    if r != "admin" {
        return Err(Error::NoAutorizado("se requiere rol admin".into()));
    }
    Ok((u, r))
}

fn tarifa_a_dto(t: &Tarifa) -> TarifaDto {
    TarifaDto {
        precio_bloque_ves: t.precio_bloque_ves,
        minutos_bloque: t.minutos_bloque,
        tolerancia_min: t.tolerancia_min,
        minimo_ves: t.minimo_ves,
    }
}

fn dto_a_tarifa(d: &TarifaDto) -> Tarifa {
    Tarifa {
        precio_bloque_ves: d.precio_bloque_ves,
        minutos_bloque: d.minutos_bloque,
        tolerancia_min: d.tolerancia_min,
        minimo_ves: d.minimo_ves,
    }
}

fn rol_de(s: &str) -> Rol {
    if s == "admin" { Rol::Admin } else { Rol::Operador }
}

/// Sanitiza texto que venga de fuera antes de guardarlo/registrarlo: sin
/// caracteres de control (excepto espacio) y con límite de longitud.
fn sanitizar(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == ' ' || *c == '\n' || *c == '\t')
        .take(max)
        .collect()
}

// --- Handlers -------------------------------------------------------------

async fn salud(State(state): State<SharedState>) -> Json<SaludResp> {
    Json(SaludResp {
        ok: true,
        api_version: API_VERSION,
        servidor_version: SERVIDOR_VERSION.into(),
        servidor_hora: Utc::now(),
        modo_inseguro: state.modo_inseguro,
    })
}

async fn login(
    State(state): State<SharedState>,
    Json(req): Json<LoginReq>,
) -> Response {
    let usuario = sanitizar(req.usuario.trim(), 64);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match auth::login(&conn, &usuario, &req.password) {
        Ok(s) => Json(LoginResp {
            token: s.token,
            usuario: s.usuario,
            rol: rol_de(&s.rol),
            expira_en_seg: s.expira_en_seg,
        })
        .into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn estado(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    let tarifa = match db::tarifa_vigente(&conn) {
        Ok(t) => t,
        Err(e) => return respuesta_error(e),
    };
    let pcs = match db::listar_pcs(&conn, Utc::now()) {
        Ok(p) => p,
        Err(e) => return respuesta_error(e),
    };
    Json(EstadoResp {
        api_version: API_VERSION,
        servidor_version: SERVIDOR_VERSION.into(),
        servidor_hora: Utc::now(),
        tarifa_vigente: tarifa_a_dto(&tarifa),
        pcs,
    })
    .into_response()
}

async fn iniciar_sesion(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<IniciarSesionReq>,
) -> Response {
    let (usuario, _rol) = match exigir_admin(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let pc = sanitizar(req.pc_id.trim(), 64);
    let key = sanitizar(req.idempotency_key.trim(), 128);
    if pc.is_empty() || key.is_empty() {
        return respuesta_error(Error::Invalido("pc_id e idempotency_key son obligatorios".into()));
    }
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::iniciar_sesion(&conn, &pc, &usuario, &key, Utc::now()) {
        Ok(r) => {
            if !r.repetida {
                if let Ok(mut reloj) = state.reloj.lock() {
                    reloj.iniciar(&r.sesion.id);
                }
            }
            Json(IniciarSesionResp { sesion: r.sesion, repetida: r.repetida }).into_response()
        }
        Err(e) => respuesta_error(e),
    }
}

async fn finalizar_sesion(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<FinalizarSesionReq>,
) -> Response {
    let (usuario, _rol) = match exigir_admin(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let sid = sanitizar(req.sesion_id.trim(), 128);
    let key = sanitizar(req.idempotency_key.trim(), 128);
    if sid.is_empty() || key.is_empty() {
        return respuesta_error(Error::Invalido("sesion_id e idempotency_key son obligatorios".into()));
    }
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    // El servidor es la autoridad del tiempo: usa la duración acreditada que
    // él mismo persistió (más el tramo verificado por heartbeat). El cliente
    // no envía duración ni importe.
    // Acredita el último tramo medido con el reloj monotónico del servidor.
    if let Ok(mut reloj) = state.reloj.lock() {
        if let Some(total) = reloj.avanzar(&sid, 0) {
            if let Err(e) = db::acreditar_tiempo(&conn, &sid, total) {
                return respuesta_error(e);
            }
        }
        reloj.olvidar(&sid);
    }
    let duracion = match db::duracion_acreditada(&conn, &sid) {
        Ok(d) => d,
        Err(e) => return respuesta_error(e),
    };
    match db::finalizar_sesion(&conn, &sid, &usuario, &key, duracion) {
        Ok(r) => Json(FinalizarSesionResp {
            sesion: r.sesion,
            importe_final_ves: r.importe_final_ves,
            bloques: r.bloques,
            duracion_seg: r.duracion_seg,
            repetida: r.repetida,
        })
        .into_response(),
        Err(e) => respuesta_error(e),
    }
}

#[derive(Deserialize)]
struct FiltroHistorial {
    pc_id: Option<String>,
    desde: Option<String>,
    hasta: Option<String>,
}

async fn historial(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Query(f): Query<FiltroHistorial>,
) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let parse = |s: &Option<String>| -> Result<Option<DateTime<Utc>>, Error> {
        match s {
            None => Ok(None),
            Some(v) if v.trim().is_empty() => Ok(None),
            Some(v) => DateTime::parse_from_rfc3339(v.trim())
                .map(|d| Some(d.with_timezone(&Utc)))
                .map_err(|_| Error::Invalido(format!("fecha inválida: {v}"))),
        }
    };
    let (desde, hasta) = match (parse(&f.desde), parse(&f.hasta)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return respuesta_error(e),
    };
    let pc = f.pc_id.as_deref().map(|s| sanitizar(s.trim(), 64));
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::historial(&conn, pc.as_deref(), desde, hasta) {
        Ok(h) => Json::<Vec<SesionHistorial>>(h).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn get_tarifa(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::tarifa_vigente(&conn) {
        Ok(t) => Json(tarifa_a_dto(&t)).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn cambiar_tarifa(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<CambiarTarifaReq>,
) -> Response {
    let (usuario, _) = match exigir_admin_role(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let tarifa = dto_a_tarifa(&req.tarifa);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::cambiar_tarifa(&conn, &tarifa, &usuario) {
        Ok(t) => Json(tarifa_a_dto(&t)).into_response(),
        Err(e) => respuesta_error(e),
    }
}

/// Heartbeat del agente (autenticado con su propio token, no con token admin).
async fn heartbeat(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<HeartbeatAgente>,
) -> Response {
    let token = match bearer(&headers) {
        Some(t) => t,
        None => return respuesta_error(Error::NoAutorizado("falta Authorization".into())),
    };
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    let pc_token = match auth::validar_token_agente(&conn, &token) {
        Ok(p) => p,
        Err(e) => return respuesta_error(e),
    };
    // Un agente solo puede latir por su propia PC.
    if pc_token != req.pc_id {
        return respuesta_error(Error::NoAutorizado(
            "el token del agente no corresponde a esa PC".into(),
        ));
    }
    let version = sanitizar(req.version.trim(), 32);
    match db::heartbeat_agente(&conn, &req.pc_id, &version, Utc::now(), req.ui_activa) {
        Ok((sesion, instruccion)) => Json(HeartbeatResp { sesion_activa: sesion, instruccion }).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn pc_por_id(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::listar_pcs(&conn, Utc::now()) {
        Ok(pcs) => match pcs.into_iter().find(|p| p.id == id) {
            Some(p) => Json(p).into_response(),
            None => respuesta_error(Error::NoEncontrado(format!("PC {id}"))),
        },
        Err(e) => respuesta_error(e),
    }
}

/// Comprueba si una PC existe (para marcar desconectadas sin agente).
pub fn estado_pc(pcs: &[ciber_protocolo::Pc], id: &str) -> Option<EstadoPc> {
    pcs.iter().find(|p| p.id == id).map(|p| p.estado)
}

/// Construye el router de la API.
pub fn router(state: SharedState) -> Router {
    Router::new()
        .route("/api/v1/salud", get(salud))
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/estado", get(estado))
        .route("/api/v1/pcs/{id}", get(pc_por_id))
        .route("/api/v1/pcs/{id}/nombre", post(renombrar_pc))
        .route("/api/v1/pcs/{id}/revocar", post(revocar_pc))
        .route("/api/v1/sesiones/iniciar", post(iniciar_sesion))
        .route("/api/v1/sesiones/finalizar", post(finalizar_sesion))
        .route("/api/v1/historial", get(historial))
        .route("/api/v1/tarifa", get(get_tarifa).post(cambiar_tarifa))
        .route("/api/v1/agente/heartbeat", post(heartbeat))
        .route("/api/v1/agente/enrolar", post(enrolar_agente))
        .route("/api/v1/sesiones/reconciliar", post(reconciliar))
        .route("/api/v1/sesiones/interrumpidas", get(interrumpidas))
        .route("/api/v1/eventos", get(eventos))
        .route("/api/v1/respaldo", post(respaldar))
        // Cuenta de consumo por sesión (fase 6). Admin u operador.
        .route("/api/v1/cuentas/{sesion_id}", get(cuenta_de_sesion))
        .route("/api/v1/cuentas/{sesion_id}/cambios", get(cambios_de_cuenta))
        .route("/api/v1/cuentas/{sesion_id}/consumos", post(agregar_consumo))
        .route("/api/v1/consumos/{consumo_id}/corregir", post(corregir_consumo))
        .route("/api/v1/consumos/{consumo_id}/anular", post(anular_consumo))
        .route("/api/v1/consumos/{consumo_id}/pagar", post(marcar_consumo_pagado))
        .route("/api/v1/consumos/{consumo_id}/revertir", post(revertir_consumo_pago))
        .route("/api/v1/cuentas/{sesion_id}/pagos", post(registrar_pago))
        .route("/api/v1/cuentas-pendientes", get(cuentas_pendientes))
        // Catálogo de productos (fase 7): sólo el servidor de la PC principal
        // lee el XLSX; las dos cajas consultan y escanean por la API LAN.
        .route("/api/v1/catalogo", get(catalogo_estado).post(catalogo_configurar))
        .route("/api/v1/catalogo/actualizar", post(catalogo_actualizar))
        .route("/api/v1/catalogo/plantilla", get(catalogo_plantilla))
        .route("/api/v1/catalogo/buscar", get(catalogo_buscar))
        .route("/api/v1/catalogo/producto/{codigo}", get(catalogo_producto))
        .route("/api/v1/cuentas/{sesion_id}/escanear", post(escanear))
        .with_state(state)
}

#[derive(Deserialize)]
struct ReconciliarReq {
    sesion_id: String,
    /// Fin real de la sesión en UTC (RFC 3339). El operador lo confirma.
    fin: String,
    /// Duración acreditada final en segundos (lo verificable).
    duracion_seg: u64,
    idempotency_key: String,
}

/// Reconciliación explícita de una sesión interrumpida (solo admin).
async fn reconciliar(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<ReconciliarReq>,
) -> Response {
    let (usuario, _) = match exigir_admin_role(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let sid = sanitizar(req.sesion_id.trim(), 128);
    let key = sanitizar(req.idempotency_key.trim(), 128);
    if sid.is_empty() || key.is_empty() {
        return respuesta_error(Error::Invalido("sesion_id e idempotency_key obligatorios".into()));
    }
    let fin = match DateTime::parse_from_rfc3339(req.fin.trim()) {
        Ok(d) => d.with_timezone(&Utc),
        Err(_) => return respuesta_error(Error::Invalido("fin debe ser fecha RFC 3339 UTC".into())),
    };
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    // La duración acreditada nunca puede ser menor que la ya verificada.
    match db::reconciliar_sesion(&conn, &sid, &usuario, fin, req.duracion_seg) {
        Ok(r) => Json(FinalizarSesionResp {
            sesion: r.sesion,
            importe_final_ves: r.importe_final_ves,
            bloques: r.bloques,
            duracion_seg: r.duracion_seg,
            repetida: r.repetida,
        })
        .into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn interrumpidas(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::interrumpidas(&conn) {
        Ok(v) => Json(v).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn eventos(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::eventos_recientes(&conn) {
        Ok(v) => Json(v).into_response(),
        Err(e) => respuesta_error(e),
    }
}

#[derive(Deserialize)]
struct RenombrarReq {
    nombre: String,
}

/// Cambia el nombre visible de una PC (solo admin).
async fn renombrar_pc(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(pc_id): Path<String>,
    Json(req): Json<RenombrarReq>,
) -> Response {
    let (usuario, _) = match exigir_admin_role(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let nombre = sanitizar(req.nombre.trim(), 60);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::renombrar_pc(&conn, &pc_id, &nombre, &usuario) {
        Ok(()) => Json(serde_json::json!({"ok": true, "pc_id": pc_id, "nombre": nombre})).into_response(),
        Err(e) => respuesta_error(e),
    }
}

/// Revoca el token del agente de una PC (solo admin).
async fn revocar_pc(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(pc_id): Path<String>,
) -> Response {
    let (usuario, _) = match exigir_admin_role(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::revocar_token_pc(&conn, &pc_id, &usuario) {
        Ok(()) => Json(serde_json::json!({"ok": true, "pc_id": pc_id})).into_response(),
        Err(e) => respuesta_error(e),
    }
}

#[derive(Deserialize)]
struct RespaldoReq {
    /// Ruta absoluta local donde escribir el respaldo (directorio existente).
    ruta: String,
}

async fn respaldar(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<RespaldoReq>,
) -> Response {
    let (_usuario, _) = match exigir_admin_role(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let ruta = sanitizar(req.ruta.trim(), 512);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match db::respaldar(&conn, &ruta) {
        Ok(()) => Json(serde_json::json!({"ok": true, "ruta": ruta})).into_response(),
        Err(e) => respuesta_error(e),
    }
}

#[derive(Deserialize)]
struct EnrolarReq {
    pc_id: String,
}

/// Enrola (o re-enrola) un agente para una PC: devuelve el token en claro
/// UNA vez. Solo admin. El operador lo pega en `agente.json` de esa PC.
async fn enrolar_agente(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<EnrolarReq>,
) -> Response {
    let (_usuario, _) = match exigir_admin_role(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let pc = sanitizar(req.pc_id.trim(), 64);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match auth::registrar_agente(&conn, &pc) {
        Ok(token) => Json(serde_json::json!({"pc_id": pc, "token": token})).into_response(),
        Err(e) => respuesta_error(e),
    }
}

// ---------------------------------------------------------------------------
// Handlers de la cuenta de consumo por sesión (fase 6).
// ---------------------------------------------------------------------------

async fn cuenta_de_sesion(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(sesion_id): Path<String>,
) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let sid = sanitizar(sesion_id.trim(), 128);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match dom::cuenta(&conn, &sid) {
        Ok(c) => Json::<CuentaSesion>(c).into_response(),
        Err(e) => respuesta_error(e),
    }
}

#[derive(Deserialize)]
struct FiltroCambios {
    consumo_id: Option<String>,
}

async fn cambios_de_cuenta(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(sesion_id): Path<String>,
    Query(f): Query<FiltroCambios>,
) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let sid = sanitizar(sesion_id.trim(), 128);
    let cid = f.consumo_id.map(|c| sanitizar(c.trim(), 128));
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match dom::cambios_de_sesion(&conn, &sid, cid.as_deref()) {
        Ok(v) => Json::<Vec<CambioConsumo>>(v).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn agregar_consumo(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(sesion_id): Path<String>,
    Json(req): Json<AgregarConsumoReq>,
) -> Response {
    let (usuario, _) = match exigir_admin(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let sid = sanitizar(sesion_id.trim(), 128);
    if req.sesion_id.trim() != sid && !req.sesion_id.trim().is_empty() {
        return respuesta_error(Error::Invalido(
            "el sesion_id del cuerpo no coincide con la URL".into(),
        ));
    }
    let nombre = sanitizar(req.nombre.trim(), 80);
    let key = sanitizar(req.idempotency_key.trim(), 128);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match dom::agregar_consumo(
        &conn,
        &sid,
        &nombre,
        req.cantidad,
        req.precio_unitario_ves,
        &usuario,
        &key,
    ) {
        Ok(r) => Json::<CuentaResp>(r).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn corregir_consumo(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(consumo_id): Path<String>,
    Json(req): Json<CorregirConsumoReq>,
) -> Response {
    let (usuario, _) = match exigir_admin(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let cid = sanitizar(consumo_id.trim(), 128);
    let motivo = req.motivo.as_deref().map(|m| sanitizar(m.trim(), 200));
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match dom::corregir_consumo(
        &conn,
        &cid,
        req.cantidad,
        req.precio_unitario_ves,
        &usuario,
        motivo.as_deref(),
    ) {
        Ok(r) => Json::<CuentaResp>(r).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn anular_consumo(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(consumo_id): Path<String>,
    Json(req): Json<AnularConsumoReq>,
) -> Response {
    let (usuario, _) = match exigir_admin(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let cid = sanitizar(consumo_id.trim(), 128);
    let motivo = sanitizar(req.motivo.trim(), 200);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match dom::anular_consumo(&conn, &cid, &motivo, &usuario) {
        Ok(r) => Json::<CuentaResp>(r).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn marcar_consumo_pagado(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(consumo_id): Path<String>,
    Json(req): Json<MarcarPagadoReq>,
) -> Response {
    let (usuario, _) = match exigir_admin(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let cid = sanitizar(consumo_id.trim(), 128);
    let referencia = req.referencia.as_deref().map(|r| sanitizar(r.trim(), 80));
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match dom::marcar_pagado(&conn, &cid, referencia.as_deref(), &usuario) {
        Ok(r) => Json::<CuentaResp>(r).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn revertir_consumo_pago(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(consumo_id): Path<String>,
    Json(req): Json<RevertirPagoReq>,
) -> Response {
    let (usuario, _) = match exigir_admin(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let cid = sanitizar(consumo_id.trim(), 128);
    let motivo = req.motivo.as_deref().map(|m| sanitizar(m.trim(), 200));
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match dom::revertir_pago(&conn, &cid, motivo.as_deref(), &usuario) {
        Ok(r) => Json::<CuentaResp>(r).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn registrar_pago(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(sesion_id): Path<String>,
    Json(req): Json<RegistrarPagoReq>,
) -> Response {
    let (usuario, _) = match exigir_admin(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let sid = sanitizar(sesion_id.trim(), 128);
    let referencia = req.referencia.as_deref().map(|r| sanitizar(r.trim(), 80));
    let key = sanitizar(req.idempotency_key.trim(), 128);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match dom::registrar_pago(&conn, &sid, req.importe_ves, referencia.as_deref(), &usuario, &key) {
        Ok(r) => Json::<CuentaResp>(r).into_response(),
        Err(e) => respuesta_error(e),
    }
}

#[derive(Deserialize)]
struct FiltroPendientes {
    /// `true` (o ausente con `pendientes=1`) → solo con saldo pendiente.
    pendientes: Option<String>,
    limite: Option<usize>,
}

async fn cuentas_pendientes(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Query(f): Query<FiltroPendientes>,
) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let solo_pendientes = match f.pendientes.as_deref() {
        Some("0") | Some("false") | Some("no") => false,
        _ => true,
    };
    let limite = f.limite.unwrap_or(200).clamp(1, 500);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match dom::cuentas_historicas(&conn, solo_pendientes, limite) {
        Ok(v) => Json::<Vec<CuentaHistorial>>(v).into_response(),
        Err(e) => respuesta_error(e),
    }
}

// ---------------------------------------------------------------------------
// Catálogo de productos y escaneo (fase 7).
// ---------------------------------------------------------------------------

/// Estado del catálogo (fecha de importación, cantidad, errores, archivo).
async fn catalogo_estado(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match crate::catalogo::estado_catalogo(&conn) {
        Ok(mut e) => {
            e.archivo = archivo_catalogo(&conn);
            e.sha_archivo = e.archivo.as_ref().and_then(|a| a.ruta.as_ref()).and_then(|r| {
                std::fs::read(r).ok().map(|b| {
                    use sha2::{Digest, Sha256};
                    let mut h = Sha256::new();
                    h.update(&b);
                    format!("{:x}", h.finalize())
                })
            });
            Json(e).into_response()
        }
        Err(e) => respuesta_error(e),
    }
}

fn archivo_catalogo(conn: &Connection) -> Option<ciber_protocolo::ArchivoCatalogo> {
    let ruta = crate::catalogo::ruta_efectiva(conn)?;
    let meta = std::fs::metadata(&ruta).ok();
    Some(ciber_protocolo::ArchivoCatalogo {
        existe: meta.is_some(),
        tamano_bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
        modificado_en: meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(|t| chrono::DateTime::<chrono::Utc>::from(t)),
        ruta: Some(ruta.display().to_string()),
    })
}

/// Configura ruta/mapeo del catálogo y, si se pide, importa de una vez.
async fn catalogo_configurar(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<ConfigCatalogoReq>,
) -> Response {
    let (usuario, _) = match exigir_admin_role(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    let ruta = req.ruta.as_deref().map(|r| sanitizar(r.trim(), 260));
    if let Err(e) = crate::catalogo::configurar_catalogo(&conn, ruta.as_deref(), req.mapeo, &usuario) {
        return respuesta_error(e);
    }
    if !req.importar {
        return match crate::catalogo::estado_catalogo(&conn) {
            Ok(mut e) => {
                e.archivo = archivo_catalogo(&conn);
                Json(e).into_response()
            }
            Err(e) => respuesta_error(e),
        };
    }
    let ruta_path = ruta.as_deref().filter(|r| !r.is_empty()).map(std::path::PathBuf::from);
    let r = crate::catalogo::actualizar_catalogo(&conn, ruta_path.as_deref(), req.mapeo, &usuario, req.forzar);
    match crate::catalogo::estado_catalogo(&conn) {
        Ok(mut estado) => {
            estado.archivo = archivo_catalogo(&conn);
            Json(importacion_a_dto(r, estado)).into_response()
        }
        Err(e) => respuesta_error(e),
    }
}

/// «Actualizar catálogo» manual.
async fn catalogo_actualizar(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Query(q): Query<FiltroImportar>,
) -> Response {
    let (usuario, _) = match exigir_admin_role(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let forzar = matches!(q.forzar.as_deref(), Some("1") | Some("true") | Some("si"));
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    let r = crate::catalogo::actualizar_catalogo(&conn, None, None, &usuario, forzar);
    match crate::catalogo::estado_catalogo(&conn) {
        Ok(mut estado) => {
            estado.archivo = archivo_catalogo(&conn);
            Json(importacion_a_dto(r, estado)).into_response()
        }
        Err(e) => respuesta_error(e),
    }
}

#[derive(Deserialize)]
struct FiltroImportar {
    forzar: Option<String>,
}

fn importacion_a_dto(r: crate::catalogo::ImportacionCompleta, estado: CatalogoEstado) -> CatalogoImportacion {
    use crate::catalogo::ResultadoImport; 
    let (resultado, motivo, productos, errores) = match &r.resultado {
        ResultadoImport::Importado { productos, errores, .. } => ("importado", None, *productos, *errores),
        ResultadoImport::SinCambios { productos, .. } => ("sin_cambios", None, *productos, estado.errores),
        ResultadoImport::Rechazado { motivo, errores } => ("rechazado", Some(motivo.clone()), 0, *errores),
    };
    CatalogoImportacion {
        resultado: resultado.to_string(),
        motivo,
        productos,
        errores,
        ignorados: errores,
        errores_fila: r.errores_fila,
        encabezados: r.encabezados,
        mapeo: r.mapeo_usado.or(estado.mapeo),
        estado,
    }
}

/// Plantilla `catalogo.xlsx` (se descarga como archivo).
async fn catalogo_plantilla(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    match crate::catalogo::generar_plantilla() {
        Ok(bytes) => (
            StatusCode::OK,
            [
                ("content-type", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
                ("content-disposition", "attachment; filename=\"catalogo.xlsx\""),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => respuesta_error(Error::Base(e)),
    }
}

#[derive(Deserialize)]
struct FiltroBuscar {
    q: Option<String>,
    limite: Option<usize>,
}

/// Búsqueda manual por código o descripción (para «Producto no encontrado»).
async fn catalogo_buscar(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Query(f): Query<FiltroBuscar>,
) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let q = sanitizar(f.q.as_deref().unwrap_or("").trim(), 80);
    let limite = f.limite.unwrap_or(20);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match crate::catalogo::buscar_productos(&conn, &q, limite) {
        Ok(v) => Json::<Vec<CatalogoProducto>>(v).into_response(),
        Err(e) => respuesta_error(e),
    }
}

async fn catalogo_producto(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(codigo): Path<String>,
) -> Response {
    if let Err(e) = exigir_admin(&state, &headers) {
        return respuesta_error(e);
    }
    let codigo = sanitizar(codigo.trim(), 80);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match crate::catalogo::buscar_producto(&conn, &codigo) {
        Ok(Some(p)) => Json(p).into_response(),
        Ok(None) => respuesta_error(Error::NoEncontrado(format!("producto {codigo}"))),
        Err(e) => respuesta_error(e),
    }
}

/// Escanea un código en una sesión: búsqueda exacta + alta/incremento.
async fn escanear(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Path(sesion_id): Path<String>,
    Json(req): Json<EscanearReq>,
) -> Response {
    let (usuario, _) = match exigir_admin(&state, &headers) {
        Ok(x) => x,
        Err(e) => return respuesta_error(e),
    };
    let sid = sanitizar(sesion_id.trim(), 128);
    let codigo = sanitizar(req.codigo.trim(), 80);
    let key = sanitizar(req.idempotency_key.trim(), 128);
    let conn = match state.db.lock() {
        Ok(c) => c,
        Err(_) => return respuesta_error(Error::Base("mutex".into())),
    };
    match crate::catalogo::escanear_y_agregar(&conn, &sid, &codigo, &usuario, &key) {
        Ok(r) => Json::<EscanearResp>(r).into_response(),
        Err(e) => respuesta_error(e),
    }
}

/// Crea un estado de servidor con conexión a memoria (tests).
pub fn estado_memoria(modo_inseguro: bool) -> SharedState {
    let conn = db::abrir_memoria().expect("sqlite en memoria");
    Arc::new(AppState {
        db: Mutex::new(conn),
        reloj: Mutex::new(db::RelojSesiones::default()),
        modo_inseguro,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitiza_controles_y_longitud() {
        let s = sanitizar("PC-01\u{0000}\u{0007} sucio", 64);
        assert!(!s.contains('\u{0000}'));
        assert!(s.contains("PC-01"));
        assert!(sanitizar(&"x".repeat(500), 64).len() == 64);
    }

    #[test]
    fn bearer_lee_token() {
        let mut h = HeaderMap::new();
        h.insert(axum::http::header::AUTHORIZATION, "Bearer abc123".parse().unwrap());
        assert_eq!(bearer(&h).as_deref(), Some("abc123"));
    }

    #[test]
    fn rol_de_string() {
        assert_eq!(rol_de("admin"), Rol::Admin);
        assert_eq!(rol_de("operador"), Rol::Operador);
    }
}
