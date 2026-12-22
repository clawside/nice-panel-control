// Puente con el backend Tauri. En FASE 1 solo se usa para consultar la
// tarifa real (Rust). Si la app se abre en un navegador normal (sin Tauri),
// se usa el espejo TS de la misma fórmula. NO hay red ni servidor.

import type { Consumo, Tarifa } from "./tipos";
import { TARIFA_DEFECTO, calcular, calcularSegundos } from "./tarifa";

function hayTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function invocar<T>(cmd: string, args?: Record<string, unknown>): Promise<T | null> {
  if (!hayTauri()) return null;
  try {
    const mod = await import("@tauri-apps/api/core");
    return await mod.invoke<T>(cmd, args);
  } catch {
    return null;
  }
}

/** Consumo usando Rust cuando está disponible; si no, el espejo TS. */
export async function consumo(tarifa: Tarifa, activa: boolean, minutos: number): Promise<Consumo> {
  if (hayTauri()) {
    const r = await invocar<Consumo>("tarifa_demo", { minutos, sesionActiva: activa });
    if (r) return r;
  }
  return calcular(tarifa, activa, minutos);
}

/** Consumo por segundos usando Rust cuando está disponible; si no, espejo TS. */
export async function consumoSegundos(tarifa: Tarifa, activa: boolean, segundos: number): Promise<Consumo> {
  if (hayTauri()) {
    const r = await invocar<Consumo>("tarifa_demo_segundos", { segundos, sesionActiva: activa });
    if (r) return r;
  }
  return calcularSegundos(tarifa, activa, segundos);
}

export async function tarifaDelBackend(): Promise<Tarifa> {
  const r = await invocar<Tarifa>("tarifa_actual");
  return r ?? TARIFA_DEFECTO;
}

export { hayTauri };
