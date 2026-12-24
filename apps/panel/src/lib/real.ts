// Estado del MODO REAL (fase 4): datos que vienen del servidor LAN.
//
// Reglas:
// - Este estado NUNCA se mezcla con `estado.ts` (la demo simulada vive en
//   localStorage y está etiquetada). Son dos fuentes distintas y excluyentes:
//   el modo activo (`modo`) decide cuál se pinta.
// - El servidor es la autoridad: el panel guarda lo que devuelve
//   `panel_estado` / `panel_historial` y solo calcula la vista del reloj
//   transcurrido desde `inicio`; el importe que muestra la tarjeta es el que
//   manda el servidor (`importe_ves` de la sesión activa).
// - El token admin se mantiene SOLO en memoria (no localStorage).
// - Si el servidor no responde, se muestra "sin conexión" y no se inventa
//   estado: la última foto queda marcada como desactualizada.

import {
  hayTauri,
  panelCambiarTarifa,
  panelCatalogoActualizar,
  panelCatalogoBuscar,
  panelCatalogoConfigurar,
  panelCatalogoEstado,
  panelCatalogoPlantilla,
  panelConfig,
  panelEscanear,
  panelConsumoAgregar,
  panelConsumoAnular,
  panelConsumoCorregir,
  panelConsumoMarcarPagado,
  panelConsumoRevertirPago,
  panelCuenta,
  panelCuentaCambios,
  panelCuentaPago,
  panelCuentasPendientes,
  panelEstado,
  panelFinalizar,
  panelGuardarConfig,
  panelHistorial,
  panelIniciar,
  panelLogin,
  panelProbarConexion,
  type CambioConsumo,
  type CatalogoColumnas,
  type CatalogoEstado,
  type CatalogoImportacion,
  type CatalogoProducto,
  type ConfigPanel,
  type EscanearResp,
  type CuentaHistorial,
  type CuentaResp,
  type CuentaSesion,
  type EstadoResp,
  type PcServidor,
  type SaludResp,
  type SesionHistorial,
  type TarifaDto,
} from "./red";

export type ModoPanel = "real" | "demo";

export interface EstadoReal {
  modo: ModoPanel;
  /** Configuración persistida (servidor, huella, usuario). */
  cfg: ConfigPanel;
  /** Token admin en memoria (nunca en disco/localStorage). */
  token: string | null;
  /** Rol de la sesión admin. */
  rol: "admin" | "operador" | null;
  /** Último estado recibido del servidor. */
  estado: EstadoResp | null;
  /** Marca local del último sondeo correcto (ms epoch local). */
  ultimoSondeo: number | null;
  /** Error de red de la última petición (null si fue bien). */
  errorRed: string | null;
  /** Historial real ya cargado. */
  historial: SesionHistorial[];
  /** Configuración guardada correctamente. */
  guardando: boolean;
  /** Último aviso de la UI. */
  aviso: string | null;
  /** Cuenta de consumo abierta en el panel lateral (null = cerrado). */
  cuentaAbierta: { pcId: string; sesionId: string } | null;
  /** Última cuenta recibida del servidor para la sesión abierta. */
  cuenta: CuentaSesion | null;
  /** Auditoría de cambios de la cuenta abierta. */
  cambiosCuenta: CambioConsumo[];
  /** Último error de operación de cuenta (para mostrar en el panel lateral). */
  errorCuenta: string | null;
  /** Cuentas de sesiones cerradas (pendientes o historial). */
  cuentasPendientes: CuentaHistorial[];
  /** Línea de consumo que se está editando (corrección inline). */
  cuentaEditando: string | null;
  /** Resumen de cuenta por sesión activa (para la tarjeta). */
  cuentasPorSesion: Record<string, CuentaSesion>;
  /** Estado del catálogo XLSX (fase 7). */
  catalogo: CatalogoEstado | null;
  /** Última importación/actualización de catálogo (avisos de la vista). */
  catalogoImport: CatalogoImportacion | null;
  /** Último resultado de escaneo (confirmación visual). */
  ultimoEscaneo: EscanearResp | null;
  /** Búsqueda manual del catálogo (cuando el código no existe). */
  busquedaCatalogo: { consulta: string; resultados: CatalogoProducto[] } | null;
}

type Oyente = () => void;
const oyentes = new Set<Oyente>();

let estado: EstadoReal = {
  modo: "real",
  cfg: { servidor: "", huella_cert: "", usuario: "", modo_demo: false },
  token: null,
  rol: null,
  estado: null,
  ultimoSondeo: null,
  errorRed: null,
  historial: [],
  guardando: false,
  aviso: null,
  cuentaAbierta: null,
  cuenta: null,
  cambiosCuenta: [],
  errorCuenta: null,
  cuentasPendientes: [],
  cuentasPorSesion: {},
  cuentaEditando: null,
  catalogo: null,
  catalogoImport: null,
  ultimoEscaneo: null,
  busquedaCatalogo: null,
};

let sondeoTimer: number | null = null;

export function getReal(): EstadoReal {
  return estado;
}

export function suscribirReal(fn: Oyente): () => void {
  oyentes.add(fn);
  return () => oyentes.delete(fn);
}

function emitir() {
  for (const fn of oyentes) fn();
}

function actualizar(mut: (e: EstadoReal) => void) {
  mut(estado);
  emitir();
}

/** Cambia entre modo real y demo (exclusivo: nunca mezcla datos). */
export function cambiarModo(m: ModoPanel) {
  actualizar((e) => {
    e.modo = m;
    e.aviso = null;
  });
  if (m === "real") iniciarSondeo();
  else pararSondeo();
}

export function hayBackend(): boolean {
  return hayTauri();
}

/** Carga la configuración guardada del panel (Rust). */
export async function cargarConfig() {
  if (!hayTauri()) return;
  try {
    const cfg = await panelConfig();
    actualizar((e) => {
      e.cfg = cfg;
      if (cfg.modo_demo) e.modo = "demo";
    });
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
  }
}

/** Guarda la configuración (servidor, huella, usuario). */
export async function guardarConfig(parcial: Partial<ConfigPanel>) {
  actualizar((e) => {
    e.cfg = { ...e.cfg, ...parcial };
    e.guardando = true;
    e.aviso = null;
  });
  try {
    await panelGuardarConfig(estado.cfg);
    actualizar((e) => {
      e.guardando = false;
      e.aviso = "Configuración guardada";
    });
  } catch (err) {
    actualizar((e) => {
      e.guardando = false;
      e.errorRed = String(err);
    });
  }
}

/** Prueba la conexión TLS + huella contra el servidor (sin token). */
export async function probarConexion(): Promise<SaludResp | null> {
  actualizar((e) => {
    e.errorRed = null;
  });
  try {
    const r = await panelProbarConexion(estado.cfg);
    actualizar((e) => {
      e.aviso = `Servidor ${r.servidor_version} · API v${r.api_version} · ${r.modo_inseguro ? "MODO INSEGURO" : "TLS con huella verificada"}`;
    });
    return r;
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
    return null;
  }
}

/** Inicia sesión admin; el token queda solo en memoria. */
export async function entrar(usuario: string, password: string): Promise<boolean> {
  actualizar((e) => {
    e.errorRed = null;
  });
  try {
    const r = await panelLogin(estado.cfg, usuario, password);
    actualizar((e) => {
      e.token = r.token;
      e.rol = r.rol;
      e.cfg = { ...e.cfg, usuario: r.usuario };
      e.aviso = `Sesión iniciada como ${r.usuario} (${r.rol})`;
    });
    void refrescarEstado();
    void refrescarHistorial();
    iniciarSondeo();
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
    return false;
  }
}

export function salir() {
  pararSondeo();
  actualizar((e) => {
    e.token = null;
    e.rol = null;
    e.estado = null;
    e.historial = [];
  });
}

/** Pide el estado completo al servidor (autoridad). */
export async function refrescarEstado() {
  const token = estado.token;
  if (!token) return;
  try {
    const r = await panelEstado(estado.cfg, token);
    actualizar((e) => {
      e.estado = r;
      e.ultimoSondeo = Date.now();
      e.errorRed = null;
    });
    // Resúmenes de cuenta de las sesiones activas (para la tarjeta).
    await refrescarCuentasActivas();
    // Si hay un panel lateral abierto, refrescarlo también.
    if (estado.cuentaAbierta) {
      await refrescarCuentaAbierta();
    }
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
  }
}

export async function refrescarHistorial() {
  const token = estado.token;
  if (!token) return;
  try {
    const h = await panelHistorial(estado.cfg, token);
    actualizar((e) => {
      e.historial = h;
    });
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
  }
}

/** Inicia sesión en una PC (idempotente: clave generada aquí). */
export async function iniciarEnPc(pcId: string): Promise<boolean> {
  const token = estado.token;
  if (!token) return false;
  try {
    await panelIniciar(estado.cfg, token, pcId, nuevaClave());
    await refrescarEstado();
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
    return false;
  }
}

/** Finaliza la sesión de una PC y devuelve el importe definitivo del servidor. */
export async function finalizarEnPc(pcId: string): Promise<{ importe: number; duracion: number; bloques: number } | null> {
  const token = estado.token;
  if (!token) return null;
  const pc = estado.estado?.pcs.find((p) => p.id === pcId);
  const sesion = pc?.sesion_activa;
  if (!sesion) return null;
  try {
    const r = await panelFinalizar(estado.cfg, token, sesion.id, nuevaClave());
    await refrescarEstado();
    await refrescarHistorial();
    return { importe: r.importe_final_ves, duracion: r.duracion_seg, bloques: r.bloques };
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
    return null;
  }
}

/** Cambia la tarifa en el servidor (solo admin). */
export async function cambiarTarifaReal(t: TarifaDto): Promise<boolean> {
  const token = estado.token;
  if (!token) return false;
  try {
    await panelCambiarTarifa(estado.cfg, token, t);
    await refrescarEstado();
    actualizar((e) => {
      e.aviso = "Tarifa actualizada (afecta sesiones nuevas)";
    });
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
    return false;
  }
}


// ---------------------------------------------------------------------------
// Cuenta de consumo por sesión (fase 6). Todo importe viene del servidor.
// ---------------------------------------------------------------------------

function nuevaClaveConsumo(prefix = "c"): string {
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

/** Carga (o refresca) el resumen de cuenta de las sesiones activas. */
export async function refrescarCuentasActivas() {
  const token = estado.token;
  const pcs = estado.estado?.pcs ?? [];
  if (!token) return;
  const activas = pcs.filter((p) => p.sesion_activa != null);
  const porSesion: Record<string, CuentaSesion> = {};
  for (const pc of activas) {
    const s = pc.sesion_activa!;
    try {
      porSesion[s.id] = await panelCuenta(estado.cfg, token, s.id);
    } catch {
      // Si falla una, se conserva la última foto para esa sesión.
      if (estado.cuentasPorSesion[s.id]) porSesion[s.id] = estado.cuentasPorSesion[s.id];
    }
  }
  actualizar((e) => {
    e.cuentasPorSesion = porSesion;
  });
}

/** Abre el panel lateral de cuenta de una PC (debe tener sesión activa). */
export async function abrirCuenta(pcId: string): Promise<boolean> {
  const token = estado.token;
  const pc = estado.estado?.pcs.find((p) => p.id === pcId);
  const sesion = pc?.sesion_activa;
  if (!token || !sesion) return false;
  try {
    const c = await panelCuenta(estado.cfg, token, sesion.id);
    const cambios = await panelCuentaCambios(estado.cfg, token, sesion.id);
    actualizar((e) => {
      e.cuentaAbierta = { pcId, sesionId: sesion.id };
      e.cuenta = c;
      e.cambiosCuenta = cambios;
      e.errorCuenta = null;
    });
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return false;
  }
}

/** Tras finalizar la sesión: abre el panel lateral con la cuenta congelada
 *  (resumen del cierre: tiempo, productos, saldo final a cobrar en Saint). */
export async function abrirCuentaCerrada(pcId: string, sesionId: string): Promise<boolean> {
  const token = estado.token;
  if (!token) return false;
  try {
    const c = await panelCuenta(estado.cfg, token, sesionId);
    const cambios = await panelCuentaCambios(estado.cfg, token, sesionId);
    actualizar((e) => {
      e.cuentaAbierta = { pcId, sesionId };
      e.cuenta = c;
      e.cambiosCuenta = cambios;
      e.errorCuenta = null;
    });
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return false;
  }
}

/** Cierra el panel lateral. */
export function cerrarCuenta() {
  actualizar((e) => {
    e.cuentaAbierta = null;
    e.cuenta = null;
    e.cambiosCuenta = [];
    e.errorCuenta = null;
    e.cuentaEditando = null;
  });
}

/** Marca una línea de consumo como "en edición" (corrección inline). */
export function editarConsumo(consumoId: string | null) {
  actualizar((e) => {
    e.cuentaEditando = consumoId;
  });
}

/** Refresca la cuenta abierta y su auditoría. */
export async function refrescarCuentaAbierta() {
  const token = estado.token;
  const abierta = estado.cuentaAbierta;
  if (!token || !abierta) return;
  try {
    const c = await panelCuenta(estado.cfg, token, abierta.sesionId);
    const cambios = await panelCuentaCambios(estado.cfg, token, abierta.sesionId);
    actualizar((e) => {
      e.cuenta = c;
      e.cambiosCuenta = cambios;
      e.errorCuenta = null;
      e.cuentasPorSesion = { ...e.cuentasPorSesion, [abierta.sesionId]: c };
    });
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
  }
}

function aplicarCuenta(r: CuentaResp, sesionId: string) {
  actualizar((e) => {
    e.cuenta = r.cuenta;
    e.errorCuenta = null;
    e.cuentasPorSesion = { ...e.cuentasPorSesion, [sesionId]: r.cuenta };
  });
}

/** Agrega un producto/servicio a la cuenta abierta. */
export async function agregarConsumo(
  nombre: string,
  cantidad: number,
  precioUnitarioCentavos: number,
): Promise<boolean> {
  const token = estado.token;
  const abierta = estado.cuentaAbierta;
  if (!token || !abierta) return false;
  try {
    const r = await panelConsumoAgregar(
      estado.cfg,
      token,
      abierta.sesionId,
      nombre,
      cantidad,
      precioUnitarioCentavos,
      nuevaClaveConsumo("add"),
    );
    aplicarCuenta(r, abierta.sesionId);
    await refrescarCuentaAbierta();
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return false;
  }
}

/** Corrige cantidad/precio de una línea (queda en auditoría). */
export async function corregirConsumo(
  consumoId: string,
  cantidad: number,
  precioUnitarioCentavos: number,
  motivo: string | null,
): Promise<boolean> {
  const token = estado.token;
  const abierta = estado.cuentaAbierta;
  if (!token || !abierta) return false;
  try {
    const r = await panelConsumoCorregir(estado.cfg, token, consumoId, cantidad, precioUnitarioCentavos, motivo);
    aplicarCuenta(r, abierta.sesionId);
    await refrescarCuentaAbierta();
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return false;
  }
}

/** Anula una línea (no se borra; queda en auditoría). */
export async function anularConsumo(consumoId: string, motivo: string): Promise<boolean> {
  const token = estado.token;
  const abierta = estado.cuentaAbierta;
  if (!token || !abierta) return false;
  try {
    const r = await panelConsumoAnular(estado.cfg, token, consumoId, motivo);
    aplicarCuenta(r, abierta.sesionId);
    await refrescarCuentaAbierta();
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return false;
  }
}

/** Marca una línea como pagada en Saint (registra operador y fecha). */
export async function marcarPagado(consumoId: string, referencia: string | null): Promise<boolean> {
  const token = estado.token;
  const abierta = estado.cuentaAbierta;
  if (!token || !abierta) return false;
  try {
    const r = await panelConsumoMarcarPagado(estado.cfg, token, consumoId, referencia);
    aplicarCuenta(r, abierta.sesionId);
    await refrescarCuentaAbierta();
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return false;
  }
}

/** Revierte el pago de una línea. */
export async function revertirPagoLinea(consumoId: string, motivo: string | null): Promise<boolean> {
  const token = estado.token;
  const abierta = estado.cuentaAbierta;
  if (!token || !abierta) return false;
  try {
    const r = await panelConsumoRevertirPago(estado.cfg, token, consumoId, motivo);
    aplicarCuenta(r, abierta.sesionId);
    await refrescarCuentaAbierta();
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return false;
  }
}

/** Registra un pago manual (cobrado en Saint) sobre el saldo de la sesión. */
export async function registrarPagoCuenta(
  sesionId: string,
  importeCentavos: number,
  referencia: string | null,
): Promise<boolean> {
  const token = estado.token;
  if (!token) return false;
  try {
    const r = await panelCuentaPago(estado.cfg, token, sesionId, importeCentavos, referencia, nuevaClaveConsumo("pago"));
    aplicarCuenta(r, sesionId);
    if (estado.cuentaAbierta?.sesionId === sesionId) await refrescarCuentaAbierta();
    else actualizar((e) => {
      e.cuentasPorSesion = { ...e.cuentasPorSesion, [sesionId]: r.cuenta };
    });
    return true;
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return false;
  }
}

/** Carga cuentas de sesiones cerradas (pendientes o historial). */
export async function cargarCuentasPendientes(soloPendientes = true) {
  const token = estado.token;
  if (!token) return;
  try {
    const v = await panelCuentasPendientes(estado.cfg, token, soloPendientes, 200);
    actualizar((e) => {
      e.cuentasPendientes = v;
    });
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
  }
}

/** Detiene o reanuda el sondeo de cuentas activas (bajo costo). */
export function cuentaResumenDeSesion(sesionId: string): CuentaSesion | null {
  return estado.cuentasPorSesion[sesionId] ?? null;
}

function nuevaClave(): string {
  // Walsh–32 + tiempo: suficiente para deduplicar reintentos de esta UI.
  const a = Date.now().toString(36);
  const b = Math.random().toString(36).slice(2, 10);
  return `${a}-${b}`;
}

// --- Sondeo periódico (sin WebSocket; simple y fiable) -------------------
export function iniciarSondeo() {
  pararSondeo();
  if (!estado.token) return;
  void refrescarEstado();
  sondeoTimer = window.setInterval(() => {
    if (estado.token && !document.hidden) void refrescarEstado();
  }, 3000);
}

export function pararSondeo() {
  if (sondeoTimer !== null) {
    window.clearInterval(sondeoTimer);
    sondeoTimer = null;
  }
}

/** ¿La PC está disponible según el servidor? Solo con latido reciente. */
export function estadoPcReal(pc: PcServidor): "disponible" | "en_uso" | "desconectada" | "interrumpida" | "sin_interfaz" {
  return pc.estado;
}

/** Segundos transcurridos desde el inicio de la sesión (solo para el reloj). */
export function segundosDesde(inicioIso: string): number {
  const t = Date.parse(inicioIso);
  if (Number.isNaN(t)) return 0;
  return Math.max(0, Math.floor((Date.now() - t) / 1000));
}


// ---------------------------------------------------------------------------
// Catálogo XLSX y escaneo de códigos (fase 7).
// ---------------------------------------------------------------------------

/** Carga el estado del catálogo (fecha, cantidad, errores, archivo). */
export async function cargarCatalogo() {
  const token = estado.token;
  if (!token) return;
  try {
    const c = await panelCatalogoEstado(estado.cfg, token);
    actualizar((e) => {
      e.catalogo = c;
    });
  } catch (err) {
    actualizar((e) => {
      e.errorRed = String(err);
    });
  }
}

/** Guarda ruta/mapeo y opcionalmente importa («Configurar catálogo»). */
export async function configurarCatalogo(
  ruta: string | null,
  mapeo: CatalogoColumnas | null,
  forzar: boolean,
  importar: boolean,
): Promise<CatalogoImportacion | null> {
  const token = estado.token;
  if (!token) return null;
  try {
    const r = await panelCatalogoConfigurar(estado.cfg, token, ruta, mapeo, forzar, importar);
    actualizar((e) => {
      e.catalogo = r.estado;
      e.catalogoImport = r;
    });
    return r;
  } catch (err) {
    actualizar((e) => {
      e.catalogoImport = {
        resultado: "rechazado",
        motivo: String(err),
        productos: 0, errores: 0, ignorados: 0, errores_fila: [],
        encabezados: [], mapeo: null,
        estado: estado.catalogo ?? {
          ruta: null, archivo_sha: null, importado_en: null, actualizado_en: null,
          productos: 0, errores: 0, ignorados: 0, mapeo: null, archivo: null, sha_archivo: null,
        },
      };
    });
    return null;
  }
}

/** «Actualizar catálogo» manual. */
export async function actualizarCatalogo(forzar = false): Promise<CatalogoImportacion | null> {
  const token = estado.token;
  if (!token) return null;
  try {
    const r = await panelCatalogoActualizar(estado.cfg, token, forzar);
    actualizar((e) => {
      e.catalogo = r.estado;
      e.catalogoImport = r;
    });
    return r;
  } catch (err) {
    actualizar((e) => {
      e.catalogoImport = {
        resultado: "rechazado",
        motivo: String(err),
        productos: 0, errores: 0, ignorados: 0, errores_fila: [],
        encabezados: [], mapeo: null,
        estado: estado.catalogo ?? {
          ruta: null, archivo_sha: null, importado_en: null, actualizado_en: null,
          productos: 0, errores: 0, ignorados: 0, mapeo: null, archivo: null, sha_archivo: null,
        },
      };
    });
    return null;
  }
}

/** Descarga la plantilla XLSX en la ruta indicada (en la PC del panel). */
export async function descargarPlantilla(rutaDestino: string): Promise<string | null> {
  const token = estado.token;
  if (!token) return null;
  try {
    return await panelCatalogoPlantilla(estado.cfg, token, rutaDestino);
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return null;
  }
}

/** Escanea un código en la sesión abierta en el panel lateral. */
export async function escanearCodigo(codigo: string): Promise<EscanearResp | null> {
  const token = estado.token;
  const abierta = estado.cuentaAbierta;
  if (!token || !abierta) return null;
  const limpio = codigo.trim();
  if (!limpio) return null;
  try {
    const r = await panelEscanear(estado.cfg, token, abierta.sesionId, limpio, nuevaClaveConsumo("scan"));
    actualizar((e) => {
      e.cuenta = r.cuenta;
      e.cuentasPorSesion = { ...e.cuentasPorSesion, [abierta.sesionId]: r.cuenta };
      e.ultimoEscaneo = r;
      e.errorCuenta = r.encontrado ? null : (r.aviso ?? "Producto no encontrado");
    });
    await refrescarCuentaAbierta();
    return r;
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
    return null;
  }
}

/** Búsqueda manual por código o descripción (cuando el código no existe). */
export async function buscarEnCatalogo(consulta: string) {
  const token = estado.token;
  if (!token) return;
  try {
    const res = await panelCatalogoBuscar(estado.cfg, token, consulta, 20);
    actualizar((e) => {
      e.busquedaCatalogo = { consulta, resultados: res };
    });
  } catch (err) {
    actualizar((e) => {
      e.errorCuenta = String(err);
    });
  }
}

/** Limpia el resultado del último escaneo (para ocultar el overlay). */
export function limpiarEscaneo() {
  actualizar((e) => {
    e.ultimoEscaneo = null;
    e.busquedaCatalogo = null;
  });
}
