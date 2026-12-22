// Estado global del prototipo (FASE 1 — datos simulados, en memoria).
//
// IMPORTANTE: no hay servidor real, no hay WebSocket/IPC de red. Todo lo que
// dice "simulada" o "DEMO" es ficción para validar el diseño visual y las
// interacciones. Al recargar la app, el estado vuelve a los valores iniciales.

import { TARIFA_DEFECTO, calcularSegundos } from "./tarifa";
import type { Consumo, PC, SesionHistorial, Tarifa } from "./tipos";

// Clave nueva para la marca Nice Panel Control: evita arrastrar la foto de
// demo de la marca anterior (Cyber Control) que quedó en localStorage.
const CLAVE_DEMO = "nice-panel-control:demo";

export interface EstadoApp {
  pcs: PC[];
  tarifa: Tarifa;
  historial: SesionHistorial[];
  /** Reloj de la simulación: `Date.now()` real, solo se usa para cronómetros. */
  navegacion: "panel" | "historial" | "config";
  /** PC cuya finalización está esperando confirmación en el modal (solo UI). */
  confirmando: number | null;
  /**
   * Segundos simulados que se suman a las sesiones activas. Permite probar
   * saltos de bloque sin esperar 20 minutos reales (botón "Adelantar 5 min").
   */
  desfaseSimMs: number;
}

type Oyente = () => void;

const oyentes = new Set<Oyente>();

function crearPCs(nombres: string[]): PC[] {
  const ahora = Date.now();
  return nombres.map((nombre, i) => ({
    // Datos de arranque de la demo: mezcla de estados para ver la UI completa.
    id: i,
    nombre,
    estado: "disponible",
    inicioSesion: null,
    ultimoLatido: ahora,
  }));
}

function estadoInicial(): EstadoApp {
  return {
    pcs: crearPCs(["PC-01", "PC-02", "PC-03", "PC-04"]),
    tarifa: { ...TARIFA_DEFECTO },
    historial: [],
    navegacion: "panel",
    confirmando: null,
    desfaseSimMs: 0,
  };
}

let estado: EstadoApp = cargar();

export function getEstado(): EstadoApp {
  return estado;
}

export function suscribir(fn: Oyente): () => void {
  oyentes.add(fn);
  return () => oyentes.delete(fn);
}

function emitir() {
  for (const fn of oyentes) fn();
}

export function actualizar(mutador: (e: EstadoApp) => void) {
  mutador(estado);
  emitir();
}

export function navegar(destino: EstadoApp["navegacion"]) {
  actualizar((e) => {
    e.navegacion = destino;
  });
}

/** Ahora efectivo de la demo = tiempo real + desfase simulado. */
export function ahoraSim(): number {
  return Date.now() + estado.desfaseSimMs;
}

/** Suma tiempo simulado a la línea de tiempo de la demo. */
export function adelantarSim(ms: number) {
  actualizar((e) => {
    e.desfaseSimMs += ms;
  });
}

export function iniciarPC(id: number) {
  actualizar((e) => {
    const pc = e.pcs.find((p) => p.id === id);
    if (!pc || pc.estado !== "disponible") return;
    pc.estado = "en_uso";
    pc.inicioSesion = ahoraSim();
  });
}

/** Finaliza una sesión y devuelve el consumo congelado para el historial. */
export function finalizarPC(id: number): { pc: string; consumo: Consumo } | null {
  const pc = estado.pcs.find((p) => p.id === id);
  if (!pc || pc.estado !== "en_uso" || pc.inicioSesion == null) return null;
  const fin = ahoraSim();
  const segundos = Math.max(0, Math.floor((fin - pc.inicioSesion) / 1000));
  const minutos = Math.max(0, Math.floor(segundos / 60));
  const consumo = calcularSegundos(estado.tarifa, true, segundos);
  const sesion: SesionHistorial = {
    id: estado.historial.length + 1,
    pc: pc.nombre,
    inicio: pc.inicioSesion,
    fin,
    minutos,
    importe_ves: consumo.importe_ves,
    simulada: true,
  };
  actualizar((e) => {
    const p = e.pcs.find((x) => x.id === id)!;
    p.estado = "disponible";
    p.inicioSesion = null;
    e.historial.unshift(sesion);
  });
  return { pc: pc.nombre, consumo };
}

/** Alterna una PC entre disponible y desconectada (solo en la demo). */
export function alternarConexion(id: number) {
  actualizar((e) => {
    const pc = e.pcs.find((p) => p.id === id);
    if (!pc || pc.estado === "en_uso") return;
    pc.estado = pc.estado === "desconectada" ? "disponible" : "desconectada";
    pc.ultimoLatido = pc.estado === "disponible" ? ahoraSim() : pc.ultimoLatido;
  });
}

export function reiniciarDemo() {
  estado = estadoInicial();
  emitir();
}

export function cambiarTarifa(parcial: Partial<Tarifa>) {
  actualizar((e) => {
    e.tarifa = { ...e.tarifa, ...parcial };
  });
}

// ---------------------------------------------------------------------------
// Persistencia SOLO de la demo (localStorage del WebView, no es la base del
// servidor). Permite recargar y ver la misma foto de la demo. En la fase 2
// se elimina: la fuente de verdad será la SQLite del servidor.
// ---------------------------------------------------------------------------
function cargar(): EstadoApp {
  try {
    const raw = localStorage.getItem(CLAVE_DEMO);
    if (!raw) return estadoInicial();
    const parsed = JSON.parse(raw) as Partial<EstadoApp>;
    const base = estadoInicial();
    return {
      ...base,
      ...parsed,
      tarifa: { ...base.tarifa, ...(parsed.tarifa ?? {}) },
      pcs: parsed.pcs?.length === 4 ? parsed.pcs : base.pcs,
      historial: parsed.historial ?? [],
      navegacion: "panel",
      confirmando: null,
    };
  } catch {
    return estadoInicial();
  }
}

export function guardarDemo() {
  try {
    const { pcs, tarifa, historial } = estado;
    localStorage.setItem(CLAVE_DEMO, JSON.stringify({ pcs, tarifa, historial }));
  } catch {
    /* almacenamiento no disponible: la demo funciona igual en memoria */
  }
}
