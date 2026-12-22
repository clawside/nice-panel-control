//! Panel administrativo de Nice Panel Control (Nice Photo Store, Tauri 2).
//!
//! FASE 1 — PROTOTIPO VISUAL con DATOS SIMULADOS.
//! No hay conexión al servidor LAN ni a la base SQLite; los estados de las
//! 4 PC viven en memoria del frontend. El comando `tarifa_demo` expone la
//! función REAL de cálculo de `ciber-tarifa` para que la UI y las pruebas
//! compartan la misma fórmula.

mod cliente;

use ciber_tarifa::{calcular, calcular_segundos, formatear_bs, Consumo, Tarifa};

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
async fn panel_login(
    cfg: ConfigPanel,
    usuario: String,
    password: String,
) -> Result<ciber_protocolo::LoginResp, String> {
    cliente::login(&cfg, &usuario, &password).await
}

#[tauri::command]
async fn panel_estado(
    cfg: ConfigPanel,
    token: String,
) -> Result<ciber_protocolo::EstadoResp, String> {
    cliente::estado(&cfg, &token).await
}

#[tauri::command]
async fn panel_iniciar(
    cfg: ConfigPanel,
    token: String,
    pc_id: String,
    idempotency_key: String,
) -> Result<ciber_protocolo::IniciarSesionResp, String> {
    cliente::iniciar(&cfg, &token, &pc_id, &idempotency_key).await
}

#[tauri::command]
async fn panel_finalizar(
    cfg: ConfigPanel,
    token: String,
    sesion_id: String,
    idempotency_key: String,
) -> Result<ciber_protocolo::FinalizarSesionResp, String> {
    cliente::finalizar(&cfg, &token, &sesion_id, &idempotency_key).await
}

#[tauri::command]
async fn panel_historial(
    cfg: ConfigPanel,
    token: String,
) -> Result<Vec<ciber_protocolo::SesionHistorial>, String> {
    cliente::historial(&cfg, &token).await
}

#[tauri::command]
async fn panel_cambiar_tarifa(
    cfg: ConfigPanel,
    token: String,
    tarifa: ciber_protocolo::TarifaDto,
) -> Result<ciber_protocolo::TarifaDto, String> {
    cliente::cambiar_tarifa(&cfg, &token, tarifa).await
}

#[tauri::command]
async fn panel_respaldo(cfg: ConfigPanel, token: String, ruta: String) -> Result<(), String> {
    cliente::respaldar(&cfg, &token, &ruta).await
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
            panel_respaldo
        ])
        .run(tauri::generate_context!())
        .expect("error al ejecutar Nice Panel Control");
}
