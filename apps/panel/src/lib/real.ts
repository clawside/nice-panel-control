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
  panelConfig,
  panelEstado,
  panelFinalizar,
  panelGuardarConfig,
  panelHistorial,
  panelIniciar,
  panelLogin,
  panelProbarConexion,
  type ConfigPanel,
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
export function estadoPcReal(pc: PcServidor): "disponible" | "en_uso" | "desconectada" | "interrumpida" {
  return pc.estado;
}

/** Segundos transcurridos desde el inicio de la sesión (solo para el reloj). */
export function segundosDesde(inicioIso: string): number {
  const t = Date.parse(inicioIso);
  if (Number.isNaN(t)) return 0;
  return Math.max(0, Math.floor((Date.now() - t) / 1000));
}
