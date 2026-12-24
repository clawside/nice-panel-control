//! Panel administrativo de Nice Panel Control (Nice Photo Store, Tauri 2).
//!
//! FASE 1 — PROTOTIPO VISUAL con DATOS SIMULADOS.
//! No hay conexión al servidor LAN ni a la base SQLite; los estados de las
//! 4 PC viven en memoria del frontend. El comando `tarifa_demo` expone la
//! función REAL de cálculo de `ciber-tarifa` para que la UI y las pruebas
//! compartan la misma fórmula.

mod cliente;

use ciber_tarifa::{calcular, calcular_segundos, formatear_bs, Tarifa, Consumo};

/// Devuelve el consumo calculado con la tarifa real para unos minutos dados.
/// En la fase 2 el servidor será quien llame a `calcular`; aquí solo sirve
/// para que el frontend de demo use exactamente la misma función.
#[tauri::command]
fn tarifa_demo(minutos: u32, sesion_activa: bool) -> Consumo {
    calcular(&Tarifa::default(), sesion_activa, minutos)
}

/// Igual que `tarifa_demo` pero con SEGUNDOS transcurridos (tarifa por bloque,
/// no por minuto). La UI de demo lo usa para calcular el monto estimado.
#[tauri::command]
fn tarifa_demo_segundos(segundos: u64, sesion_activa: bool) -> Consumo {
    calcular_segundos(&Tarifa::default(), sesion_activa, segundos)
}

/// Devuelve la tarifa por defecto serializada, para mostrar en Configuración.
#[tauri::command]
fn tarifa_actual() -> Tarifa {
    Tarifa::default()
}

/// Formatea un importe en VES para la UI.
#[tauri::command]
fn formato_bs(importe_ves: u32) -> String {
    formatear_bs(importe_ves)
}

/// Retardo de QA para poder fotografiar la pantalla de carga.
/// Variable de entorno `NICE_PANEL_QA_SPLASH_MS`; en uso normal devuelve 0.
#[tauri::command]
fn qa_splash_ms() -> u32 {
    std::env::var("NICE_PANEL_QA_SPLASH_MS")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .map(|v| v.min(10_000))
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// FASE 4 — comandos del panel conectado al servidor (viven en Rust: el
// frontend nunca calcula importes oficiales ni toca TLS).
// ---------------------------------------------------------------------------
use cliente::ConfigPanel;

#[tauri::command]
fn panel_config() -> ConfigPanel {
    cliente::leer_config()
}

#[tauri::command]
fn panel_guardar_config(cfg: ConfigPanel) -> Result<(), String> {
    cliente::guardar_config(&cfg)
}

#[tauri::command]
async fn panel_probar_conexion(cfg: ConfigPanel) -> Result<ciber_protocolo::SaludResp, String> {
    cliente::probar_conexion(&cfg).await
}

#[tauri::command]
async fn panel_login(cfg: ConfigPanel, usuario: String, password: String) -> Result<ciber_protocolo::LoginResp, String> {
    cliente::login(&cfg, &usuario, &password).await
}

#[tauri::command]
async fn panel_estado(cfg: ConfigPanel, token: String) -> Result<ciber_protocolo::EstadoResp, String> {
    cliente::estado(&cfg, &token).await
}

#[tauri::command]
async fn panel_iniciar(cfg: ConfigPanel, token: String, pc_id: String, idempotency_key: String) -> Result<ciber_protocolo::IniciarSesionResp, String> {
    cliente::iniciar(&cfg, &token, &pc_id, &idempotency_key).await
}

#[tauri::command]
async fn panel_finalizar(cfg: ConfigPanel, token: String, sesion_id: String, idempotency_key: String) -> Result<ciber_protocolo::FinalizarSesionResp, String> {
    cliente::finalizar(&cfg, &token, &sesion_id, &idempotency_key).await
}

#[tauri::command]
async fn panel_historial(cfg: ConfigPanel, token: String) -> Result<Vec<ciber_protocolo::SesionHistorial>, String> {
    cliente::historial(&cfg, &token).await
}

#[tauri::command]
async fn panel_cambiar_tarifa(cfg: ConfigPanel, token: String, tarifa: ciber_protocolo::TarifaDto) -> Result<ciber_protocolo::TarifaDto, String> {
    cliente::cambiar_tarifa(&cfg, &token, tarifa).await
}

#[tauri::command]
async fn panel_respaldo(cfg: ConfigPanel, token: String, ruta: String) -> Result<(), String> {
    cliente::respaldar(&cfg, &token, &ruta).await
}

// ---------------------------------------------------------------------------
// FASE 6 — cuenta de consumo por sesión (panel lateral).
// ---------------------------------------------------------------------------

#[tauri::command]
async fn panel_cuenta(cfg: ConfigPanel, token: String, sesion_id: String) -> Result<ciber_protocolo::CuentaSesion, String> {
    cliente::cuenta(&cfg, &token, &sesion_id).await
}

#[tauri::command]
async fn panel_cuenta_cambios(cfg: ConfigPanel, token: String, sesion_id: String) -> Result<Vec<ciber_protocolo::CambioConsumo>, String> {
    cliente::cambios_cuenta(&cfg, &token, &sesion_id).await
}

#[tauri::command]
async fn panel_consumo_agregar(
    cfg: ConfigPanel,
    token: String,
    sesion_id: String,
    nombre: String,
    cantidad: u32,
    precio_unitario_centavos: u32,
    idempotency_key: String,
) -> Result<ciber_protocolo::CuentaResp, String> {
    cliente::agregar_consumo(&cfg, &token, &sesion_id, &nombre, cantidad, precio_unitario_centavos, &idempotency_key).await
}

#[tauri::command]
async fn panel_consumo_corregir(
    cfg: ConfigPanel,
    token: String,
    consumo_id: String,
    cantidad: u32,
    precio_unitario_centavos: u32,
    motivo: Option<String>,
) -> Result<ciber_protocolo::CuentaResp, String> {
    cliente::corregir_consumo(&cfg, &token, &consumo_id, cantidad, precio_unitario_centavos, motivo.as_deref()).await
}

#[tauri::command]
async fn panel_consumo_anular(cfg: ConfigPanel, token: String, consumo_id: String, motivo: String) -> Result<ciber_protocolo::CuentaResp, String> {
    cliente::anular_consumo(&cfg, &token, &consumo_id, &motivo).await
}

#[tauri::command]
async fn panel_consumo_marcar_pagado(cfg: ConfigPanel, token: String, consumo_id: String, referencia: Option<String>) -> Result<ciber_protocolo::CuentaResp, String> {
    cliente::marcar_pagado(&cfg, &token, &consumo_id, referencia.as_deref()).await
}

#[tauri::command]
async fn panel_consumo_revertir_pago(cfg: ConfigPanel, token: String, consumo_id: String, motivo: Option<String>) -> Result<ciber_protocolo::CuentaResp, String> {
    cliente::revertir_pago_linea(&cfg, &token, &consumo_id, motivo.as_deref()).await
}

#[tauri::command]
async fn panel_cuenta_pago(
    cfg: ConfigPanel,
    token: String,
    sesion_id: String,
    importe_centavos: u32,
    referencia: Option<String>,
    idempotency_key: String,
) -> Result<ciber_protocolo::CuentaResp, String> {
    cliente::registrar_pago(&cfg, &token, &sesion_id, importe_centavos, referencia.as_deref(), &idempotency_key).await
}

#[tauri::command]
async fn panel_codigo_enrolamiento(
    cfg: ConfigPanel,
    token: String,
    pc_id: String,
    validez_min: Option<u32>,
) -> Result<ciber_protocolo::CodigoEnrolamientoResp, String> {
    cliente::crear_codigo_enrolamiento(&cfg, &token, &pc_id, validez_min).await
}

#[tauri::command]
async fn panel_revocar_codigo_enrolamiento(
    cfg: ConfigPanel,
    token: String,
    pc_id: String,
) -> Result<serde_json::Value, String> {
    cliente::revocar_codigos_enrolamiento(&cfg, &token, &pc_id).await
}

#[tauri::command]
async fn panel_cuentas_pendientes(
    cfg: ConfigPanel,
    token: String,
    solo_pendientes: bool,
    limite: usize,
) -> Result<Vec<ciber_protocolo::CuentaHistorial>, String> {
    cliente::cuentas_pendientes(&cfg, &token, solo_pendientes, limite).await
}

// ---------------------------------------------------------------------------
// FASE 7 — catálogo XLSX y escaneo de códigos.
// ---------------------------------------------------------------------------

#[tauri::command]
async fn panel_catalogo_estado(cfg: ConfigPanel, token: String) -> Result<ciber_protocolo::CatalogoEstado, String> {
    cliente::catalogo_estado(&cfg, &token).await
}

#[tauri::command]
async fn panel_catalogo_configurar(
    cfg: ConfigPanel,
    token: String,
    ruta: Option<String>,
    mapeo: Option<ciber_protocolo::CatalogoColumnas>,
    forzar: bool,
    importar: bool,
) -> Result<ciber_protocolo::CatalogoImportacion, String> {
    cliente::catalogo_configurar(&cfg, &token, ruta, mapeo, forzar, importar).await
}

#[tauri::command]
async fn panel_catalogo_actualizar(cfg: ConfigPanel, token: String, forzar: bool) -> Result<ciber_protocolo::CatalogoImportacion, String> {
    cliente::catalogo_actualizar(&cfg, &token, forzar).await
}

#[tauri::command]
async fn panel_catalogo_plantilla(cfg: ConfigPanel, token: String, ruta_destino: String) -> Result<String, String> {
    let bytes = cliente::catalogo_plantilla(&cfg, &token).await?;
    std::fs::write(&ruta_destino, bytes).map_err(|e| format!("no se pudo guardar la plantilla en {ruta_destino}: {e}"))?;
    Ok(ruta_destino)
}

#[tauri::command]
async fn panel_catalogo_buscar(cfg: ConfigPanel, token: String, consulta: String, limite: usize) -> Result<Vec<ciber_protocolo::CatalogoProducto>, String> {
    cliente::catalogo_buscar(&cfg, &token, &consulta, limite).await
}

#[tauri::command]
async fn panel_escanear(
    cfg: ConfigPanel,
    token: String,
    sesion_id: String,
    codigo: String,
    idempotency_key: String,
) -> Result<ciber_protocolo::EscanearResp, String> {
    cliente::escanear(&cfg, &token, &sesion_id, &codigo, &idempotency_key).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            tarifa_demo,
            tarifa_demo_segundos,
            tarifa_actual,
            formato_bs,
            qa_splash_ms,
            panel_config,
            panel_guardar_config,
            panel_probar_conexion,
            panel_login,
            panel_estado,
            panel_iniciar,
            panel_finalizar,
            panel_historial,
            panel_cambiar_tarifa,
            panel_respaldo,
            panel_cuenta,
            panel_cuenta_cambios,
            panel_consumo_agregar,
            panel_consumo_corregir,
            panel_consumo_anular,
            panel_consumo_marcar_pagado,
            panel_consumo_revertir_pago,
            panel_cuenta_pago,
            panel_codigo_enrolamiento,
            panel_revocar_codigo_enrolamiento,
            panel_cuentas_pendientes,
            panel_catalogo_estado,
            panel_catalogo_configurar,
            panel_catalogo_actualizar,
            panel_catalogo_plantilla,
            panel_catalogo_buscar,
            panel_escanear
        ])
        .run(tauri::generate_context!())
        .expect("error al ejecutar Nice Panel Control");
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruta_config_termina_en_panel_json() {
        let p = cliente::ruta_config_publica();
        assert!(p.ends_with("panel.json"), "ruta: {p:?}");
    }
}
