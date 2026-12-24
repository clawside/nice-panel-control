// Puente con el backend Tauri (fase 4).
//
// Regla de diseño: el panel NO calcula importes oficiales ni hace TLS por su
// cuenta. Todo lo que tenga que ver con el servidor (estado, iniciar,
// finalizar, historial, tarifa) pasa por comandos Rust que usan el cliente
// LAN con la huella fijada. Aquí solo se tipan esas respuestas.
//
// En un navegador normal sin Tauri (`hayTauri() === false`) no hay servidor:
// el panel solo puede funcionar en MODO DEMO.

export interface TarifaDto {
  precio_bloque_ves: number;
  minutos_bloque: number;
  tolerancia_min: number;
  minimo_ves: number;
}

export interface SesionResumen {
  id: string;
  pc_id: string;
  inicio: string; // RFC 3339 UTC
  duracion_acreditada_seg: number;
  bloques: number;
  importe_ves: number;
  tarifa: TarifaDto;
  interrumpida: boolean;
}

export type EstadoPc = "disponible" | "en_uso" | "desconectada" | "interrumpida" | "sin_interfaz";

export interface PcServidor {
  id: string;
  nombre: string;
  estado: EstadoPc;
  ultimo_latido: string | null;
  sesion_activa: SesionResumen | null;
  /** Fase 11: disponibilidad real reportada y validada por el servidor. */
  servicio_conectado: boolean;
  usuario_interactivo: boolean;
  interfaz_lista: boolean;
}

export interface EstadoResp {
  api_version: number;
  servidor_version: string;
  servidor_hora: string;
  tarifa_vigente: TarifaDto;
  pcs: PcServidor[];
}

export interface SaludResp {
  ok: boolean;
  api_version: number;
  servidor_version: string;
  servidor_hora: string;
  modo_inseguro: boolean;
}

export interface LoginResp {
  token: string;
  usuario: string;
  rol: "admin" | "operador";
  expira_en_seg: number;
}

export interface IniciarSesionResp {
  sesion: SesionResumen;
  repetida: boolean;
}

export interface FinalizarSesionResp {
  sesion: SesionResumen;
  importe_final_ves: number;
  bloques: number;
  duracion_seg: number;
  repetida: boolean;
}

export interface SesionHistorial {
  id: string;
  pc_id: string;
  pc_nombre: string;
  inicio: string;
  fin: string;
  duracion_seg: number;
  bloques: number;
  importe_ves: number;
  tarifa: TarifaDto;
  operador_inicio: string | null;
  operador_fin: string | null;
  estado: "cerrada" | "interrumpida" | "reconciliada" | "anulada" | "activa";
}

// --- Cuenta de consumo por sesión (fase 6) -------------------------------

export type EstadoConsumo = "pendiente" | "pagado" | "anulado";

export interface Consumo {
  id: string;
  sesion_id: string;
  /** Código de catálogo si se agregó por escaneo (null = agregado a mano). */
  codigo?: string | null;
  nombre: string;
  cantidad: number;
  /** Precio unitario en céntimos (entero exacto). */
  precio_unitario_centavos: number;
  importe_centavos: number;
  estado: EstadoConsumo;
  pagado_en: string | null;
  pagado_por: string | null;
  referencia: string | null;
  agregado_por: string;
  agregado_en: string;
  actualizado_en: string;
  anulado_en: string | null;
  anulado_por: string | null;
  motivo_anulacion: string | null;
}

export interface CambioConsumo {
  id: number;
  consumo_id: string;
  sesion_id: string;
  ts: string;
  operador: string;
  accion: string;
  antes: string | null;
  despues: string | null;
  detalle: string | null;
}

export interface PagoSesion {
  id: string;
  sesion_id: string;
  /** Importe en céntimos. */
  importe_centavos: number;
  referencia: string | null;
  registrado_por: string;
  registrado_en: string;
}

export interface CuentaSesion {
  sesion_id: string;
  pc_id: string;
  estado_sesion: SesionHistorial["estado"];
  inicio: string;
  fin: string | null;
  duracion_acreditada_seg: number;
  importe_tiempo_ves: number;
  consumos: Consumo[];
  subtotal_productos_centavos: number;
  total_centavos: number;
  pagado_centavos: number;
  pagos: PagoSesion[];
  saldo_pendiente_centavos: number;
  productos_vigentes: number;
  resumen: string;
}

export interface CuentaResp {
  cuenta: CuentaSesion;
  repetida: boolean;
}

export interface CuentaHistorial {
  sesion_id: string;
  pc_id: string;
  pc_nombre: string;
  inicio: string;
  fin: string | null;
  duracion_acreditada_seg: number;
  importe_tiempo_ves: number;
  subtotal_productos_centavos: number;
  total_centavos: number;
  pagado_centavos: number;
  saldo_pendiente_centavos: number;
  productos_vigentes: number;
  estado_sesion: SesionHistorial["estado"];
}

// --- Catálogo XLSX y escaneo (fase 7) -------------------------------------

export interface CatalogoProducto {
  codigo: string;
  descripcion: string;
  /** Precio en céntimos (entero exacto). */
  precio_centavos: number;
}

export interface CatalogoColumnas {
  codigo: number;
  descripcion: number;
  precio: number;
}

export interface ErrorCatalogo {
  fila: number;
  codigo: string;
  motivo: string;
}

export interface ArchivoCatalogo {
  existe: boolean;
  tamano_bytes: number;
  modificado_en: string | null;
  ruta: string | null;
}

export interface CatalogoEstado {
  ruta: string | null;
  archivo_sha: string | null;
  importado_en: string | null;
  actualizado_en: string | null;
  productos: number;
  errores: number;
  ignorados: number;
  mapeo: CatalogoColumnas | null;
  archivo: ArchivoCatalogo | null;
  sha_archivo: string | null;
}

export interface CatalogoImportacion {
  resultado: "importado" | "sin_cambios" | "rechazado" | string;
  motivo: string | null;
  productos: number;
  errores: number;
  ignorados: number;
  errores_fila: ErrorCatalogo[];
  encabezados: string[];
  mapeo: CatalogoColumnas | null;
  estado: CatalogoEstado;
}

export interface EscanearResp {
  encontrado: boolean;
  producto: CatalogoProducto | null;
  cuenta: CuentaSesion;
  repetida: boolean;
  incrementado: boolean;
  aviso: string | null;
}

export interface ConfigPanel {
  servidor: string;
  huella_cert: string;
  usuario: string;
  modo_demo: boolean;
}

export function hayTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function invocar<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!hayTauri()) throw new Error("sin backend Tauri (ventana de navegador)");
  const mod = await import("@tauri-apps/api/core");
  return mod.invoke<T>(cmd, args);
}

export const panelConfig = () => invocar<ConfigPanel>("panel_config");
export const panelGuardarConfig = (cfg: ConfigPanel) => invocar<void>("panel_guardar_config", { cfg });
export const panelProbarConexion = (cfg: ConfigPanel) => invocar<SaludResp>("panel_probar_conexion", { cfg });
export const panelLogin = (cfg: ConfigPanel, usuario: string, password: string) =>
  invocar<LoginResp>("panel_login", { cfg, usuario, password });
export const panelEstado = (cfg: ConfigPanel, token: string) => invocar<EstadoResp>("panel_estado", { cfg, token });
export const panelIniciar = (cfg: ConfigPanel, token: string, pcId: string, idempotencyKey: string) =>
  invocar<IniciarSesionResp>("panel_iniciar", { cfg, token, pcId, idempotencyKey });
export const panelFinalizar = (cfg: ConfigPanel, token: string, sesionId: string, idempotencyKey: string) =>
  invocar<FinalizarSesionResp>("panel_finalizar", { cfg, token, sesionId, idempotencyKey });
export const panelHistorial = (cfg: ConfigPanel, token: string) => invocar<SesionHistorial[]>("panel_historial", { cfg, token });
export const panelCambiarTarifa = (cfg: ConfigPanel, token: string, tarifa: TarifaDto) =>
  invocar<TarifaDto>("panel_cambiar_tarifa", { cfg, token, tarifa });

export const panelCuenta = (cfg: ConfigPanel, token: string, sesionId: string) =>
  invocar<CuentaSesion>("panel_cuenta", { cfg, token, sesionId });
export const panelCuentaCambios = (cfg: ConfigPanel, token: string, sesionId: string) =>
  invocar<CambioConsumo[]>("panel_cuenta_cambios", { cfg, token, sesionId });
export const panelConsumoAgregar = (
  cfg: ConfigPanel,
  token: string,
  sesionId: string,
  nombre: string,
  cantidad: number,
  precioUnitarioCentavos: number,
  idempotencyKey: string,
) =>
  invocar<CuentaResp>("panel_consumo_agregar", {
    cfg,
    token,
    sesionId,
    nombre,
    cantidad,
    precioUnitarioCentavos,
    idempotencyKey,
  });
export const panelConsumoCorregir = (
  cfg: ConfigPanel,
  token: string,
  consumoId: string,
  cantidad: number,
  precioUnitarioCentavos: number,
  motivo: string | null,
) =>
  invocar<CuentaResp>("panel_consumo_corregir", {
    cfg,
    token,
    consumoId,
    cantidad,
    precioUnitarioCentavos,
    motivo,
  });
export const panelConsumoAnular = (cfg: ConfigPanel, token: string, consumoId: string, motivo: string) =>
  invocar<CuentaResp>("panel_consumo_anular", { cfg, token, consumoId, motivo });
export const panelConsumoMarcarPagado = (cfg: ConfigPanel, token: string, consumoId: string, referencia: string | null) =>
  invocar<CuentaResp>("panel_consumo_marcar_pagado", { cfg, token, consumoId, referencia });
export const panelConsumoRevertirPago = (cfg: ConfigPanel, token: string, consumoId: string, motivo: string | null) =>
  invocar<CuentaResp>("panel_consumo_revertir_pago", { cfg, token, consumoId, motivo });
export const panelCuentaPago = (
  cfg: ConfigPanel,
  token: string,
  sesionId: string,
  importeCentavos: number,
  referencia: string | null,
  idempotencyKey: string,
) =>
  invocar<CuentaResp>("panel_cuenta_pago", {
    cfg,
    token,
    sesionId,
    importeCentavos,
    referencia,
    idempotencyKey,
  });
export const panelCuentasPendientes = (cfg: ConfigPanel, token: string, soloPendientes: boolean, limite: number) =>
  invocar<CuentaHistorial[]>("panel_cuentas_pendientes", { cfg, token, soloPendientes, limite });

// --- Catálogo y escaneo (fase 7) -----------------------------------------
export const panelCatalogoEstado = (cfg: ConfigPanel, token: string) =>
  invocar<CatalogoEstado>("panel_catalogo_estado", { cfg, token });
export const panelCatalogoConfigurar = (
  cfg: ConfigPanel,
  token: string,
  ruta: string | null,
  mapeo: CatalogoColumnas | null,
  forzar: boolean,
  importar: boolean,
) =>
  invocar<CatalogoImportacion>("panel_catalogo_configurar", { cfg, token, ruta, mapeo, forzar, importar });
export const panelCatalogoActualizar = (cfg: ConfigPanel, token: string, forzar: boolean) =>
  invocar<CatalogoImportacion>("panel_catalogo_actualizar", { cfg, token, forzar });
export const panelCatalogoPlantilla = (cfg: ConfigPanel, token: string, rutaDestino: string) =>
  invocar<string>("panel_catalogo_plantilla", { cfg, token, rutaDestino });
export const panelCatalogoBuscar = (cfg: ConfigPanel, token: string, consulta: string, limite: number) =>
  invocar<CatalogoProducto[]>("panel_catalogo_buscar", { cfg, token, consulta, limite });
export const panelEscanear = (cfg: ConfigPanel, token: string, sesionId: string, codigo: string, idempotencyKey: string) =>
  invocar<EscanearResp>("panel_escanear", { cfg, token, sesionId, codigo, idempotencyKey });

export interface CodigoEnrolamientoResp {
  pc_id: string;
  codigo: string;
  expira_en: string;
  expira_en_seg: number;
}

/** Fase 11: genera un código de enrolamiento de un solo uso para una PC. */
export const panelCodigoEnrolamiento = (cfg: ConfigPanel, token: string, pcId: string, validezMin: number | null = null) =>
  invocar<CodigoEnrolamientoResp>("panel_codigo_enrolamiento", { cfg, token, pcId, validezMin });

/** Revoca los códigos de enrolamiento sin usar de una PC. */
export const panelRevocarCodigoEnrolamiento = (cfg: ConfigPanel, token: string, pcId: string) =>
  invocar<{ ok: boolean; revocados: number }>("panel_revocar_codigo_enrolamiento", { cfg, token, pcId });
