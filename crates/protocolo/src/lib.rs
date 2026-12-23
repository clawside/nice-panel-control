//! `ciber-protocolo` — contrato compartido servidor / panel / agente.
//!
//! FASE 2. Tipos serde versionados. El servidor es la autoridad: estos tipos
//! describen lo que viaja por la API LAN (`/api/v1/...`) y las sesiones.
//!
//! Reglas:
//! - Fechas y horas en UTC (RFC 3339). La UI las presenta en hora de Venezuela.
//! - Dinero en enteros (VES), nunca floats.
//! - IDs: strings estables generados por el servidor (`PC-01`, `ses-…`).

#![forbid(unsafe_code)]

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Versión del contrato de API. Un cliente con versión distinta debe avisar
/// y no operar a ciegas.
pub const API_VERSION: u32 = 1;

/// Nombre de cabecera donde el panel/agente envía la versión de API.
pub const HEADER_API_VERSION: &str = "x-nice-api-version";

/// Estado visible de una PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoPc {
    /// Sin sesión y con agente conectado (latido reciente).
    Disponible,
    /// Sesión activa en curso.
    EnUso,
    /// Sin latido reciente: no disponible para iniciar sesión.
    Desconectada,
    /// Sesión cuyo cierre se perdió (caída del servidor/PC). Requiere que un
    /// operador la reconcilie; no se factura más tiempo automáticamente.
    Interrumpida,
}

/// Rol de un usuario administrativo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rol {
    Admin,
    Operador,
}

/// PC registrada.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pc {
    pub id: String,
    pub nombre: String,
    pub estado: EstadoPc,
    /// Timestamp del último latido confirmado, UTC. `None` si nunca conectó.
    pub ultimo_latido: Option<DateTime<Utc>>,
    /// Sesión activa (si `estado` es EnUso o Interrumpida).
    pub sesion_activa: Option<SesionResumen>,
}

/// Resumen de una sesión dentro del estado de una PC.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SesionResumen {
    pub id: String,
    pub pc_id: String,
    /// Inicio de la sesión, UTC.
    pub inicio: DateTime<Utc>,
    /// Segundos acreditados hasta el último punto persistido (no incluye
    /// tiempo no verificado tras caída).
    pub duracion_acreditada_seg: u64,
    /// Bloque e importe estimados con la tarifa congelada al iniciar.
    pub bloques: u32,
    pub importe_ves: u32,
    /// Tarifa aplicada (congelada al iniciar).
    pub tarifa: TarifaDto,
    /// `true` si el cierre/reloj se perdió y está pendiente de reconciliación.
    pub interrumpida: bool,
}

/// Tarifa serializable (mismo formato que `ciber-tarifa`; el protocolo no
/// depende del crate de cálculo para no acoplar el contrato).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TarifaDto {
    pub precio_bloque_ves: u32,
    pub minutos_bloque: u32,
    pub tolerancia_min: u32,
    pub minimo_ves: u32,
}

/// Sesión cerrada en el historial.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SesionHistorial {
    pub id: String,
    pub pc_id: String,
    pub pc_nombre: String,
    pub inicio: DateTime<Utc>,
    pub fin: DateTime<Utc>,
    pub duracion_seg: u64,
    pub bloques: u32,
    pub importe_ves: u32,
    pub tarifa: TarifaDto,
    /// Usuario que la inició (email o username), si se conoce.
    pub operador_inicio: Option<String>,
    /// Usuario que la cerró.
    pub operador_fin: Option<String>,
    pub estado: EstadoSesion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoSesion {
    Activa,
    Cerrada,
    Interrumpida,
    Reconciliada,
    Anulada,
}

/// Evento de auditoría (inicio, fin, cambio de tarifa, reconciliación…).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventoAuditoria {
    pub id: i64,
    pub ts: DateTime<Utc>,
    pub actor: String,
    pub accion: String,
    /// Detalle libre (JSON como string) sin secretos.
    pub detalle: Option<String>,
}

/// Petición de inicio de sesión.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IniciarSesionReq {
    pub pc_id: String,
    /// Clave de idempotencia del cliente; repetir la petición con la misma
    /// clave devuelve la misma sesión (no crea otra).
    pub idempotency_key: String,
}

/// Respuesta a inicio de sesión.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IniciarSesionResp {
    pub sesion: SesionResumen,
    /// `true` si la respuesta proviene de una petición repetida (idempotencia).
    pub repetida: bool,
}

/// Petición de finalización de sesión. El servidor calcula el importe final;
/// el cliente nunca lo envía como verdad.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinalizarSesionReq {
    pub sesion_id: String,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinalizarSesionResp {
    pub sesion: SesionResumen,
    pub importe_final_ves: u32,
    pub bloques: u32,
    pub duracion_seg: u64,
    pub repetida: bool,
}

/// Heartbeat de un agente (PC cliente).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeartbeatAgente {
    pub pc_id: String,
    /// Versión del agente, solo informativa.
    pub version: String,
    /// Estado local que el agente cree tener (solo informativo).
    pub sesion_local: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeartbeatResp {
    /// La sesión activa en esa PC según el servidor (o `None`).
    pub sesion_activa: Option<SesionResumen>,
    /// Instrucción a aplicar en el agente.
    pub instruccion: InstruccionAgente,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstruccionAgente {
    Nada,
    IniciarSesion,
    FinalizarSesion,
    Bloquear,
    Desbloquear,
}

/// Estado completo de las PCs (respuesta de `GET /api/v1/estado`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EstadoResp {
    pub api_version: u32,
    pub servidor_version: String,
    pub servidor_hora: DateTime<Utc>,
    pub tarifa_vigente: TarifaDto,
    pub pcs: Vec<Pc>,
}

/// Cuerpo de error uniforme de la API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorApi {
    pub error: String,
    pub detalle: Option<String>,
    /// Código HTTP que el servidor usó (informativo para clientes).
    pub codigo: u16,
}

/// Petición de cambio de tarifa (solo admin).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CambiarTarifaReq {
    pub tarifa: TarifaDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginReq {
    pub usuario: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginResp {
    pub token: String,
    pub usuario: String,
    pub rol: Rol,
    pub expira_en_seg: u64,
}

/// Respuesta de `GET /api/v1/salud` (diagnóstico; no expone secretos).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaludResp {
    pub ok: bool,
    pub api_version: u32,
    pub servidor_version: String,
    pub servidor_hora: DateTime<Utc>,
    /// `true` solo en builds de desarrollo con `--dev-insecure`.
    pub modo_inseguro: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_redondea_estado() {
        let ahora = Utc::now();
        let estado = EstadoResp {
            api_version: API_VERSION,
            servidor_version: "0.1.0".into(),
            servidor_hora: ahora,
            tarifa_vigente: TarifaDto {
                precio_bloque_ves: 250,
                minutos_bloque: 15,
                tolerancia_min: 5,
                minimo_ves: 250,
            },
            pcs: vec![Pc {
                id: "PC-01".into(),
                nombre: "PC-01".into(),
                estado: EstadoPc::Disponible,
                ultimo_latido: Some(ahora),
                sesion_activa: None,
            }],
        };
        let json = serde_json::to_string(&estado).unwrap();
        let vuelta: EstadoResp = serde_json::from_str(&json).unwrap();
        assert_eq!(vuelta.api_version, API_VERSION);
        assert_eq!(vuelta.pcs[0].estado, EstadoPc::Disponible);
        assert_eq!(vuelta.tarifa_vigente.precio_bloque_ves, 250);
    }

    #[test]
    fn estados_en_snake_case() {
        let json = serde_json::to_string(&EstadoPc::EnUso).unwrap();
        assert_eq!(json, "\"en_uso\"");
        let _: EstadoPc = serde_json::from_str("\"desconectada\"").unwrap();
    }

    #[test]
    fn error_api_conserve_campos() {
        let e = ErrorApi {
            error: "no_autorizado".into(),
            detalle: Some("token vencido".into()),
            codigo: 401,
        };
        let s = serde_json::to_string(&e).unwrap();
        assert!(s.contains("no_autorizado"));
        assert!(s.contains("401"));
    }
}


// ===========================================================================
// Cuenta de consumo por sesión (fase 6)
// ===========================================================================
//
// Reglas de contrato:
// - Todo importe es entero en VES (nunca floats).
// - La cuenta se liga al ID único de la sesión (`sesion_id`), nunca al
//   usuario ni al nombre de la PC.
// - El servidor calcula todos los totales: el panel solo pinta.
// - Nada de esto procesa pagos ni emite facturas: "pagado" es solo el
//   registro manual de que el cliente pagó en Saint.

/// Estado de una línea de consumo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoConsumo {
    Pendiente,
    Pagado,
    Anulado,
}

/// Línea de consumo (producto o servicio) de una sesión.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Consumo {
    pub id: String,
    pub sesion_id: String,
    pub nombre: String,
    pub cantidad: u32,
    pub precio_unitario_ves: u32,
    /// cantidad × precio (calculado y persistido por el servidor).
    pub importe_ves: u32,
    pub estado: EstadoConsumo,
    pub pagado_en: Option<DateTime<Utc>>,
    pub pagado_por: Option<String>,
    pub referencia: Option<String>,
    pub agregado_por: String,
    pub agregado_en: DateTime<Utc>,
    pub actualizado_en: DateTime<Utc>,
    pub anulado_en: Option<DateTime<Utc>>,
    pub anulado_por: Option<String>,
    pub motivo_anulacion: Option<String>,
}

/// Cambio registrado sobre una línea (auditoría, nunca se borra).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CambioConsumo {
    pub id: i64,
    pub consumo_id: String,
    pub sesion_id: String,
    pub ts: DateTime<Utc>,
    pub operador: String,
    pub accion: String,
    pub antes: Option<String>,
    pub despues: Option<String>,
    pub detalle: Option<String>,
}

/// Pago registrado sobre la cuenta de la sesión (cobro manual en Saint).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PagoSesion {
    pub id: String,
    pub sesion_id: String,
    pub importe_ves: u32,
    pub referencia: Option<String>,
    pub registrado_por: String,
    pub registrado_en: DateTime<Utc>,
}

/// Resumen completo de la cuenta de una sesión (lo que pinta el panel).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuentaSesion {
    pub sesion_id: String,
    pub pc_id: String,
    pub estado_sesion: EstadoSesion,
    pub inicio: DateTime<Utc>,
    pub fin: Option<DateTime<Utc>>,
    pub duracion_acreditada_seg: u64,
    /// Importe del tiempo de cyber según la tarifa congelada.
    pub importe_tiempo_ves: u32,
    pub consumos: Vec<Consumo>,
    /// Suma de consumos vigentes (pendientes + pagados; excluye anulados).
    pub subtotal_productos_ves: u32,
    /// importe_tiempo_ves + subtotal_productos_ves
    pub total_ves: u32,
    /// Pagos registrados (cobrados en Saint).
    pub pagado_ves: u32,
    pub pagos: Vec<PagoSesion>,
    /// total_ves - pagado_ves (nunca negativo).
    pub saldo_pendiente_ves: u32,
    /// Cantidad de líneas vigentes (no anuladas).
    pub productos_vigentes: u32,
    /// Resumen corto para la tarjeta: "3 productos · Bs. 450".
    pub resumen: String,
}

/// Alta de un consumo (idempotente por `idempotency_key`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgregarConsumoReq {
    /// Opcional: la sesión también va en la URL (`/cuentas/{sesion_id}/consumos`).
    #[serde(default)]
    pub sesion_id: String,
    pub nombre: String,
    pub cantidad: u32,
    pub precio_unitario_ves: u32,
    pub idempotency_key: String,
}

/// Corrección de cantidad/precio de una línea (queda en auditoría).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorregirConsumoReq {
    /// Opcional: el consumo también va en la URL.
    #[serde(default)]
    pub consumo_id: String,
    pub cantidad: u32,
    pub precio_unitario_ves: u32,
    pub motivo: Option<String>,
}

/// Anulación de una línea (no la borra; queda en auditoría).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnularConsumoReq {
    #[serde(default)]
    pub consumo_id: String,
    pub motivo: String,
}

/// Marcar una línea como pagada en Saint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarcarPagadoReq {
    #[serde(default)]
    pub consumo_id: String,
    pub referencia: Option<String>,
}

/// Revertir el pago de una línea (corrección registrada).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevertirPagoReq {
    #[serde(default)]
    pub consumo_id: String,
    pub motivo: Option<String>,
}

/// Registrar un pago (cobro manual en Saint) sobre la cuenta de la sesión.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistrarPagoReq {
    #[serde(default)]
    pub sesion_id: String,
    pub importe_ves: u32,
    pub referencia: Option<String>,
    pub idempotency_key: String,
}

/// Respuesta con la cuenta actualizada tras cualquier operación.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuentaResp {
    pub cuenta: CuentaSesion,
    /// `true` si la operación ya se había aplicado (idempotencia).
    pub repetida: bool,
}

/// Resumen de una sesión cerrada con su cuenta (para pendientes/historial).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuentaHistorial {
    pub sesion_id: String,
    pub pc_id: String,
    pub pc_nombre: String,
    pub inicio: DateTime<Utc>,
    pub fin: Option<DateTime<Utc>>,
    pub duracion_acreditada_seg: u64,
    pub importe_tiempo_ves: u32,
    pub subtotal_productos_ves: u32,
    pub total_ves: u32,
    pub pagado_ves: u32,
    pub saldo_pendiente_ves: u32,
    pub productos_vigentes: u32,
    pub estado_sesion: EstadoSesion,
}
