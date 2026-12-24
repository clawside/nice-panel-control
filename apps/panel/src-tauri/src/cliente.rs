//! Cliente LAN del panel (fase 4): TLS con huella fijada (opción A), login
//! admin, estado, sesiones, historial, tarifa, reconciliación y respaldo.
//!
//! El panel Tauri es un cliente del servidor: **no calcula importes oficiales**,
//! solo pinta lo que el servidor devuelve (`ciber_protocolo`). El modo demo
//! vive aparte en el frontend y nunca mezcla datos con este cliente.

use ciber_protocolo::{
    AgregarConsumoReq, CambiarTarifaReq, CambioConsumo, CatalogoColumnas, CatalogoEstado,
    CatalogoImportacion, CatalogoProducto, CodigoEnrolamientoResp, ConfigCatalogoReq,
    CorregirConsumoReq, CuentaHistorial,
    CuentaResp, CuentaSesion, EscanearReq, EscanearResp, EstadoResp, FinalizarSesionReq,
    FinalizarSesionResp, IniciarSesionReq, IniciarSesionResp, LoginReq, LoginResp, MarcarPagadoReq,
    RegistrarPagoReq, RevertirPagoReq, SaludResp, SesionHistorial, TarifaDto,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error as ErrorTls, SignatureScheme};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// Configuración persistente del panel (JSON en el directorio de la app).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigPanel {
    /// URL del servidor, p. ej. `https://192.168.1.10:8787`.
    pub servidor: String,
    /// Huella SHA-256 (hex) del certificado autofirmado del servidor.
    pub huella_cert: String,
    /// Usuario admin que inició sesión (solo informativo).
    pub usuario: String,
    /// Modo demo explícito (no se mezcla con datos reales).
    pub modo_demo: bool,
}

impl Default for ConfigPanel {
    fn default() -> Self {
        ConfigPanel {
            servidor: String::new(),
            huella_cert: String::new(),
            usuario: String::new(),
            modo_demo: true,
        }
    }
}

fn ruta_config() -> PathBuf {
    // Windows: %APPDATA%\nice-panel-control\panel.json (estable por usuario)
    // Linux/macOS: $XDG_CONFIG_HOME o $HOME/.config/nice-panel-control/panel.json
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("nice-panel-control").join("panel.json");
        }
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join(".config"))
                .unwrap_or_else(|| PathBuf::from("."))
        });
    base.join("nice-panel-control").join("panel.json")
}

/// Expone la ruta de configuración (solo pruebas/diagnóstico).
pub fn ruta_config_publica() -> PathBuf {
    ruta_config()
}

pub fn leer_config() -> ConfigPanel {
    std::fs::read_to_string(ruta_config())
        .ok()
        .and_then(|s| {
            let s = s.strip_prefix('\u{feff}').unwrap_or(&s);
            serde_json::from_str(s).ok()
        })
        .unwrap_or_default()
}

pub fn guardar_config(cfg: &ConfigPanel) -> Result<(), String> {
    let ruta = ruta_config();
    if let Some(dir) = ruta.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&ruta, serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

/// Verificador TLS que acepta SOLO el certificado cuya huella SHA-256 se fijó.
#[derive(Debug)]
struct VerificadorHuella {
    huella_hex: String,
    proveedor: CryptoProvider,
}

impl VerificadorHuella {
    fn nuevo(huella_hex: &str) -> Result<Self, String> {
        let h = huella_hex.trim().to_ascii_lowercase().replace([':', ' '], "");
        if h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("huella_cert debe ser SHA-256 hex de 64 caracteres".into());
        }
        #[allow(deprecated)]
        let proveedor = rustls::crypto::ring::default_provider();
        Ok(Self { huella_hex: h, proveedor })
    }
}

impl ServerCertVerifier for VerificadorHuella {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, ErrorTls> {
        let mut h = Sha256::new();
        h.update(end_entity.as_ref());
        let got = format!("{:x}", h.finalize());
        if got == self.huella_hex {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(ErrorTls::General(format!(
                "huella del certificado no coincide (esperada {}, recibida {got})",
                self.huella_hex
            )))
        }
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, ErrorTls> {
        verify_tls12_signature(message, cert, dss, &self.proveedor.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, ErrorTls> {
        verify_tls13_signature(message, cert, dss, &self.proveedor.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.proveedor.signature_verification_algorithms.supported_schemes()
    }
}

/// Construye el cliente HTTP hacia el servidor con la huella fijada.
pub fn construir_cliente(cfg: &ConfigPanel) -> Result<reqwest::Client, String> {
    let verif = VerificadorHuella::nuevo(&cfg.huella_cert)?;
    #[allow(deprecated)]
    let proveedor = rustls::crypto::ring::default_provider();
    let mut tls = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(proveedor))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(std::sync::Arc::new(verif))
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .connect_timeout(std::time::Duration::from_secs(3))
        .https_only(true)
        .use_preconfigured_tls(tls)
        .user_agent(format!("nice-panel-control/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

fn url(cfg: &ConfigPanel, ruta: &str) -> String {
    format!("{}{}", cfg.servidor.trim_end_matches('/'), ruta)
}

fn error_de_respuesta(status: reqwest::StatusCode, cuerpo: &str) -> String {
    if let Ok(e) = serde_json::from_str::<ciber_protocolo::ErrorApi>(cuerpo) {
        return e.detalle.unwrap_or(e.error);
    }
    format!("HTTP {status}")
}

async fn get_json<T: serde::de::DeserializeOwned>(
    cli: &reqwest::Client,
    token: &str,
    u: &str,
) -> Result<T, String> {
    let r = cli.get(u).bearer_auth(token).send().await.map_err(|e| e.to_string())?;
    let st = r.status();
    let t = r.text().await.map_err(|e| e.to_string())?;
    if !st.is_success() {
        return Err(error_de_respuesta(st, &t));
    }
    serde_json::from_str(&t).map_err(|e| format!("respuesta inesperada: {e}"))
}

async fn post_json<B: Serialize, T: serde::de::DeserializeOwned>(
    cli: &reqwest::Client,
    token: Option<&str>,
    u: &str,
    body: &B,
) -> Result<T, String> {
    let mut req = cli.post(u).json(body);
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let r = req.send().await.map_err(|e| e.to_string())?;
    let st = r.status();
    let t = r.text().await.map_err(|e| e.to_string())?;
    if !st.is_success() {
        return Err(error_de_respuesta(st, &t));
    }
    serde_json::from_str(&t).map_err(|e| format!("respuesta inesperada: {e}"))
}

// --- Operaciones de alto nivel (las invoca el frontend por Tauri) ---------

pub async fn probar_conexion(cfg: &ConfigPanel) -> Result<SaludResp, String> {
    let cli = construir_cliente(cfg)?;
    get_json(&cli, "", &url(cfg, "/api/v1/salud")).await
}

pub async fn login(cfg: &ConfigPanel, usuario: &str, password: &str) -> Result<LoginResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        None,
        &url(cfg, "/api/v1/auth/login"),
        &LoginReq { usuario: usuario.into(), password: password.into() },
    )
    .await
}

pub async fn estado(cfg: &ConfigPanel, token: &str) -> Result<EstadoResp, String> {
    let cli = construir_cliente(cfg)?;
    get_json(&cli, token, &url(cfg, "/api/v1/estado")).await
}

pub async fn iniciar(
    cfg: &ConfigPanel,
    token: &str,
    pc_id: &str,
    idempotency_key: &str,
) -> Result<IniciarSesionResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, "/api/v1/sesiones/iniciar"),
        &IniciarSesionReq { pc_id: pc_id.into(), idempotency_key: idempotency_key.into() },
    )
    .await
}

pub async fn finalizar(
    cfg: &ConfigPanel,
    token: &str,
    sesion_id: &str,
    idempotency_key: &str,
) -> Result<FinalizarSesionResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, "/api/v1/sesiones/finalizar"),
        &FinalizarSesionReq { sesion_id: sesion_id.into(), idempotency_key: idempotency_key.into() },
    )
    .await
}

pub async fn historial(cfg: &ConfigPanel, token: &str) -> Result<Vec<SesionHistorial>, String> {
    let cli = construir_cliente(cfg)?;
    get_json(&cli, token, &url(cfg, "/api/v1/historial")).await
}

pub async fn cambiar_tarifa(
    cfg: &ConfigPanel,
    token: &str,
    tarifa: TarifaDto,
) -> Result<TarifaDto, String> {
    let cli = construir_cliente(cfg)?;
    post_json(&cli, Some(token), &url(cfg, "/api/v1/tarifa"), &CambiarTarifaReq { tarifa }).await
}

#[derive(Serialize)]
struct RespaldoReq {
    ruta: String,
}

/// Pide al servidor un respaldo consistente de la base (`VACUUM INTO`).
pub async fn respaldar(cfg: &ConfigPanel, token: &str, ruta: &str) -> Result<(), String> {
    let cli = construir_cliente(cfg)?;
    let _: serde_json::Value = post_json(
        &cli,
        Some(token),
        &url(cfg, "/api/v1/respaldo"),
        &RespaldoReq { ruta: ruta.to_string() },
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Cuenta de consumo por sesión (fase 6). El servidor calcula todos los
// importes; el panel solo envía las acciones y pinta la respuesta.
// ---------------------------------------------------------------------------

/// Cuenta completa de una sesión (`GET /api/v1/cuentas/{sesion_id}`).
pub async fn cuenta(cfg: &ConfigPanel, token: &str, sesion_id: &str) -> Result<CuentaSesion, String> {
    let cli = construir_cliente(cfg)?;
    get_json(&cli, token, &url(cfg, &format!("/api/v1/cuentas/{}", codificar(sesion_id)))).await
}

/// Auditoría de cambios de la cuenta (`GET /api/v1/cuentas/{id}/cambios`).
pub async fn cambios_cuenta(
    cfg: &ConfigPanel,
    token: &str,
    sesion_id: &str,
) -> Result<Vec<CambioConsumo>, String> {
    let cli = construir_cliente(cfg)?;
    get_json(&cli, token, &url(cfg, &format!("/api/v1/cuentas/{}/cambios", codificar(sesion_id)))).await
}

/// Agrega una línea de consumo (idempotente por `idempotency_key`).
pub async fn agregar_consumo(
    cfg: &ConfigPanel,
    token: &str,
    sesion_id: &str,
    nombre: &str,
    cantidad: u32,
    precio_unitario_centavos: u32,
    idempotency_key: &str,
) -> Result<CuentaResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, &format!("/api/v1/cuentas/{}/consumos", codificar(sesion_id))),
        &AgregarConsumoReq {
            sesion_id: sesion_id.to_string(),
            nombre: nombre.to_string(),
            cantidad,
            precio_unitario_centavos,
            idempotency_key: idempotency_key.to_string(),
        },
    )
    .await
}

/// Corrige cantidad/precio de una línea (queda en auditoría).
pub async fn corregir_consumo(
    cfg: &ConfigPanel,
    token: &str,
    consumo_id: &str,
    cantidad: u32,
    precio_unitario_centavos: u32,
    motivo: Option<&str>,
) -> Result<CuentaResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, &format!("/api/v1/consumos/{}/corregir", codificar(consumo_id))),
        &CorregirConsumoReq {
            consumo_id: consumo_id.to_string(),
            cantidad,
            precio_unitario_centavos,
            motivo: motivo.map(|s| s.to_string()),
        },
    )
    .await
}

/// Anula una línea (no la borra; queda en auditoría).
pub async fn anular_consumo(
    cfg: &ConfigPanel,
    token: &str,
    consumo_id: &str,
    motivo: &str,
) -> Result<CuentaResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, &format!("/api/v1/consumos/{}/anular", codificar(consumo_id))),
        &ciber_protocolo::AnularConsumoReq {
            consumo_id: consumo_id.to_string(),
            motivo: motivo.to_string(),
        },
    )
    .await
}

/// Marca una línea como pagada en Saint (cobro manual; solo constancia).
pub async fn marcar_pagado(
    cfg: &ConfigPanel,
    token: &str,
    consumo_id: &str,
    referencia: Option<&str>,
) -> Result<CuentaResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, &format!("/api/v1/consumos/{}/pagar", codificar(consumo_id))),
        &MarcarPagadoReq {
            consumo_id: consumo_id.to_string(),
            referencia: referencia.map(|s| s.to_string()),
        },
    )
    .await
}

/// Revierte el pago de una línea (corrección registrada).
pub async fn revertir_pago_linea(
    cfg: &ConfigPanel,
    token: &str,
    consumo_id: &str,
    motivo: Option<&str>,
) -> Result<CuentaResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, &format!("/api/v1/consumos/{}/revertir", codificar(consumo_id))),
        &RevertirPagoReq {
            consumo_id: consumo_id.to_string(),
            motivo: motivo.map(|s| s.to_string()),
        },
    )
    .await
}

/// Registra un pago manual (cobrado en Saint) sobre el saldo de la sesión.
pub async fn registrar_pago(
    cfg: &ConfigPanel,
    token: &str,
    sesion_id: &str,
    importe_centavos: u32,
    referencia: Option<&str>,
    idempotency_key: &str,
) -> Result<CuentaResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, &format!("/api/v1/cuentas/{}/pagos", codificar(sesion_id))),
        &RegistrarPagoReq {
            sesion_id: sesion_id.to_string(),
            importe_centavos,
            referencia: referencia.map(|s| s.to_string()),
            idempotency_key: idempotency_key.to_string(),
        },
    )
    .await
}

/// Genera un código de enrolamiento de un solo uso para una estación (admin).
pub async fn crear_codigo_enrolamiento(
    cfg: &ConfigPanel,
    token: &str,
    pc_id: &str,
    validez_min: Option<u32>,
) -> Result<CodigoEnrolamientoResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, "/api/v1/agente/codigos"),
        &serde_json::json!({ "pc_id": pc_id, "validez_min": validez_min }),
    )
    .await
}

/// Revoca los códigos de enrolamiento sin usar de una estación (admin).
pub async fn revocar_codigos_enrolamiento(
    cfg: &ConfigPanel,
    token: &str,
    pc_id: &str,
) -> Result<serde_json::Value, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, "/api/v1/agente/codigos/revocar"),
        &serde_json::json!({ "pc_id": pc_id }),
    )
    .await
}

/// Sesiones cerradas con saldo pendiente o historial de cuentas.
pub async fn cuentas_pendientes(
    cfg: &ConfigPanel,
    token: &str,
    solo_pendientes: bool,
    limite: usize,
) -> Result<Vec<CuentaHistorial>, String> {
    let cli = construir_cliente(cfg)?;
    get_json(
        &cli,
        token,
        &url(
            cfg,
            &format!(
                "/api/v1/cuentas-pendientes?pendientes={}&limite={limite}",
                if solo_pendientes { 1 } else { 0 }
            ),
        ),
    )
    .await
}

fn codificar(s: &str) -> String {
    // Solo ids seguros del servidor (`ses-…`, `con-…`); aun así se escapa.
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c.to_string()
            } else {
                format!("%{:02X}", c as u32 & 0xFF)
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Catálogo XLSX y escaneo de códigos (fase 7). El servidor de la PC principal
// es el único que lee el Excel; aquí solo se habla por la API LAN.
// ---------------------------------------------------------------------------

/// Estado del catálogo importado (fecha, cantidad, errores, archivo).
pub async fn catalogo_estado(cfg: &ConfigPanel, token: &str) -> Result<CatalogoEstado, String> {
    let cli = construir_cliente(cfg)?;
    get_json(&cli, token, &url(cfg, "/api/v1/catalogo")).await
}

/// Guarda ruta/mapeo y (si `importar`) importa el archivo. Solo admin.
pub async fn catalogo_configurar(
    cfg: &ConfigPanel,
    token: &str,
    ruta: Option<String>,
    mapeo: Option<CatalogoColumnas>,
    forzar: bool,
    importar: bool,
) -> Result<CatalogoImportacion, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, "/api/v1/catalogo"),
        &ConfigCatalogoReq { ruta, mapeo, forzar, importar },
    )
    .await
}

/// «Actualizar catálogo» manual (reimporta si el archivo cambió; `forzar`
/// reimporta aunque no haya cambiado).
pub async fn catalogo_actualizar(
    cfg: &ConfigPanel,
    token: &str,
    forzar: bool,
) -> Result<CatalogoImportacion, String> {
    let cli = construir_cliente(cfg)?;
    post_json::<serde_json::Value, CatalogoImportacion>(
        &cli,
        Some(token),
        &url(cfg, &format!("/api/v1/catalogo/actualizar?forzar={}", if forzar { 1 } else { 0 })),
        &serde_json::json!({}),
    )
    .await
}

/// Descarga la plantilla XLSX (bytes) para guardarla en disco.
pub async fn catalogo_plantilla(cfg: &ConfigPanel, token: &str) -> Result<Vec<u8>, String> {
    let cli = construir_cliente(cfg)?;
    let r = cli
        .get(url(cfg, "/api/v1/catalogo/plantilla"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let st = r.status();
    let bytes = r.bytes().await.map_err(|e| e.to_string())?;
    if !st.is_success() {
        let t = String::from_utf8_lossy(&bytes).to_string();
        return Err(error_de_respuesta(st, &t));
    }
    Ok(bytes.to_vec())
}

/// Búsqueda manual por código o descripción (cuando «Producto no encontrado»).
pub async fn catalogo_buscar(
    cfg: &ConfigPanel,
    token: &str,
    consulta: &str,
    limite: usize,
) -> Result<Vec<CatalogoProducto>, String> {
    let cli = construir_cliente(cfg)?;
    get_json(
        &cli,
        token,
        &url(
            cfg,
            &format!("/api/v1/catalogo/buscar?q={}&limite={limite}", codificar(consulta)),
        ),
    )
    .await
}

/// Escanea un código en la sesión (búsqueda exacta + alta/incremento).
pub async fn escanear(
    cfg: &ConfigPanel,
    token: &str,
    sesion_id: &str,
    codigo: &str,
    idempotency_key: &str,
) -> Result<EscanearResp, String> {
    let cli = construir_cliente(cfg)?;
    post_json(
        &cli,
        Some(token),
        &url(cfg, &format!("/api/v1/cuentas/{}/escanear", codificar(sesion_id))),
        &EscanearReq {
            codigo: codigo.to_string(),
            idempotency_key: idempotency_key.to_string(),
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huella_valida_e_invalida() {
        assert!(VerificadorHuella::nuevo(&"a".repeat(64)).is_ok());
        assert!(VerificadorHuella::nuevo("").is_err());
        assert!(VerificadorHuella::nuevo("xyz").is_err());
        assert!(construir_cliente(&ConfigPanel::default()).is_err());
    }

    #[test]
    fn config_por_defecto_en_demo() {
        let c = ConfigPanel::default();
        assert!(c.modo_demo);
        assert!(c.servidor.is_empty());
    }
}
