// Espejo TypeScript de `ciber-tarifa` (Rust) SOLO PARA EL PROTOTIPO (fase 1).
//
// En la fase 2 el cálculo vive únicamente en Rust (servidor como fuente de
// verdad) y el panel consume los importes que devuelve el servidor. Aquí se
// replica la misma fórmula con enteros para que el prototipo visual pueda
// funcionar aunque se abra en un navegador sin Tauri.
//
// Regla: 250 VES por bloque de 15 min; cada bloque tiene 5 min de tolerancia
// (el bloque N cubre hasta N*15+5 → 20, 35, 50, 65…). Mínimo 1 bloque si hay
// sesión; 0 si no hay sesión. Importes SIEMPRE enteros (nunca floats).

import type { Consumo, Tarifa } from "./tipos";

export const TARIFA_DEFECTO: Tarifa = {
  precio_bloque_ves: 250,
  minutos_bloque: 15,
  tolerancia_min: 5,
  minimo_ves: 250,
};

/** Calcula bloques e importe para `minutos` transcurridos. */
export function calcular(tarifa: Tarifa, sesionActiva: boolean, minutos: number): Consumo {
  if (!sesionActiva) return { minutos, bloques: 0, importe_ves: 0 };
  // Bloque N cubre hasta N*minutos_bloque + tolerancia (20, 35, 50, 65…).
  let bloques = 1;
  if (minutos > 0) {
    let n = 1;
    for (;;) {
      const limite = n * tarifa.minutos_bloque + tarifa.tolerancia_min;
      if (minutos <= limite) {
        bloques = n;
        break;
      }
      n++;
      if (n > 10_000_000) {
        bloques = n;
        break;
      }
    }
  }
  bloques = Math.max(1, bloques);
  let importe = bloques * tarifa.precio_bloque_ves;
  if (importe < tarifa.minimo_ves) importe = tarifa.minimo_ves;
  return { minutos, bloques, importe_ves: importe };
}

/**
 * Calcula bloques e importe a partir de SEGUNDOS transcurridos.
 * Espejo de `calcular_segundos` en Rust: la tarifa es por bloques, no por
 * minuto. El bloque N cubre hasta (N*bloque + tolerancia) * 60 s; el primer
 * segundo después del límite cruza al bloque siguiente (20:00 → 1 bloque,
 * 20:01 → 2 bloques). Enteros siempre.
 */
export function calcularSegundos(tarifa: Tarifa, sesionActiva: boolean, segundos: number): Consumo {
  if (!sesionActiva) return { minutos: 0, bloques: 0, importe_ves: 0 };
  const s = Math.max(0, Math.floor(segundos));
  const minutos = Math.floor(s / 60);
  if (s === 0) return { minutos: 0, bloques: 1, importe_ves: Math.max(tarifa.minimo_ves, tarifa.precio_bloque_ves) };
  const segBloque = tarifa.minutos_bloque * 60;
  const segTol = tarifa.tolerancia_min * 60;
  let bloques = 1;
  for (let n = 1; n <= 10_000_000; n++) {
    if (s <= n * segBloque + segTol) {
      bloques = n;
      break;
    }
    bloques = n;
  }
  const importe = Math.max(bloques * tarifa.precio_bloque_ves, tarifa.minimo_ves);
  return { minutos, bloques, importe_ves: importe };
}

/** Formato venezolano de entero: 1250 → "1.250". */
export function formatearMiles(n: number): string {
  return Math.trunc(n).toString().replace(/\B(?=(\d{3})+(?!\d))/g, ".");
}

/** Etiqueta de importe: "Bs. 1.250". */
export function formatearBs(importe: number): string {
  return `Bs. ${formatearMiles(importe)}`;
}

/** Reloj digital mm:ss (o h:mm:ss si pasa de una hora). */
export function formatearCronometro(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const mm = String(m).padStart(2, "0");
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}

/** Minutos completos transcurridos (truncado). */
export function minutosTranscurridos(inicioMs: number, ahoraMs: number): number {
  return Math.max(0, Math.floor((ahoraMs - inicioMs) / 60000));
}

export function fechaHora(ms: number): string {
  const d = new Date(ms);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getDate())}/${p(d.getMonth() + 1)} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function duracionLegible(min: number): string {
  const h = Math.floor(min / 60);
  const m = min % 60;
  return h > 0 ? `${h} h ${m} min` : `${m} min`;
}

/** Formatea céntimos exactos sin float: 12050 → "Bs. 120,50". */
export function formatearCentavos(centavos: number): string {
  const c = Math.max(0, Math.trunc(centavos));
  const ent = Math.floor(c / 100);
  const dec = String(c % 100).padStart(2, "0");
  return `Bs. ${formatearMiles(ent)},${dec}`;
}

/** Texto editable (decimal con punto) desde céntimos: 12050 → "120.50". */
export function centavosATexto(centavos: number): string {
  const c = Math.max(0, Math.trunc(centavos));
  return `${Math.floor(c / 100)}.${String(c % 100).padStart(2, "0")}`;
}

/** Convierte un monto en Bs. escrito por el usuario a céntimos SIN float. */
export function parsearBsACentavos(texto: string): number | null {
  const t = texto.trim().replace(/\s/g, "").replace(/^Bs\.?/i, "");
  if (!/^[0-9]+([.,][0-9]{1,2})?$/.test(t)) return null;
  const norm = t.replace(",", ".");
  const [ent, dec = ""] = norm.split(".");
  const cent = parseInt(ent, 10) * 100 + parseInt((dec + "00").slice(0, 2), 10);
  return Number.isSafeInteger(cent) && cent > 0 ? cent : null;
}
