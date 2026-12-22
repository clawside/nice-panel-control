// Vista "Historial" del MODO REAL (fase 4): sesiones del servidor.
//
// El historial real nunca se mezcla con el de la demo. Los importes son los
// definitivos que guardó el servidor (no estimados de UI).

import type { EstadoReal } from "../lib/real";
import { refrescarHistorial } from "../lib/real";
import { duracionLegible, formatearBs } from "../lib/tarifa";
import { icono } from "../lib/iconos";
import { escapar, toast } from "../lib/avisos";
import type { VistaReal } from "./panel-real";

/** Formatea una fecha ISO UTC en hora local del equipo (Caracas). */
export function fechaLocal(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getDate())}/${p(d.getMonth() + 1)} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function crearVistaHistorialReal(e: EstadoReal): VistaReal {
  let manejadores: Array<() => void> = [];

  function html(): string {
    if (!e.token) {
      return `<div class="banner-demo" role="note">${icono("info", 15)}<span>El historial real requiere sesión de administrador. Inicia sesión en el <b>Panel</b>.</span></div>`;
    }
    const h = [...e.historial].sort((a, b) => Date.parse(b.inicio) - Date.parse(a.inicio));
    const totalImporte = h.reduce((a, s) => a + s.importe_ves, 0);
    const totalSeg = h.reduce((a, s) => a + s.duracion_seg, 0);

    const filas = h
      .map(
        (s) => `
        <tr>
          <td><b>${escapar(s.pc_nombre)}</b></td>
          <td class="num">${fechaLocal(s.inicio)}</td>
          <td class="num">${fechaLocal(s.fin)}</td>
          <td class="num der">${duracionLegible(Math.floor(s.duracion_seg / 60))}</td>
          <td class="num der"><b>${formatearBs(s.importe_ves)}</b></td>
          <td><span class="chip">${icono("usuarios", 11)} ${escapar(s.operador_fin ?? s.operador_inicio ?? "—")}</span></td>
          <td><span class="chip">${s.estado}</span></td>
        </tr>`,
      )
      .join("");

    return `
      <div class="fila-botones" style="justify-content:flex-end">
        <button class="btn btn-secundario chico" data-accion="refrescar-historial">${icono("refrescar", 13)} Refrescar</button>
      </div>
      <section class="panel">
        <h2>Sesiones registradas en el servidor</h2>
        <p class="desc">Consumo registrado para cobrar en Saint. Nice Panel Control no cobra ni factura: solo muestra el importe.</p>
        ${
          h.length === 0
            ? `<div class="vacio"><strong>Sin sesiones todavía</strong>Inicia una sesión en el Panel y fínalizala para verla aquí.</div>`
            : `<table class="tabla" aria-label="Historial de sesiones del servidor">
                <thead><tr><th>PC</th><th>Inicio</th><th>Fin</th><th class="der">Duración</th><th class="der">Importe</th><th>Operador</th><th>Estado</th></tr></thead>
                <tbody>${filas}</tbody>
                <tfoot><tr><td colspan="3">Total (${h.length} ${h.length === 1 ? "sesión" : "sesiones"})</td><td class="num der">${duracionLegible(Math.floor(totalSeg / 60))}</td><td class="num der">${formatearBs(totalImporte)}</td><td colspan="2"></td></tr></tfoot>
              </table>`
        }
      </section>`;
  }

  function montar(raiz: HTMLElement) {
    const alClic = async (ev: Event) => {
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (el?.dataset.accion === "refrescar-historial") {
        await refrescarHistorial();
        toast("Historial actualizado");
      }
    };
    raiz.addEventListener("click", alClic);
    manejadores.push(() => raiz.removeEventListener("click", alClic));
  }

  function desmontar() {
    manejadores.forEach((f) => f());
    manejadores = [];
  }

  return { html, montar, tick: () => {}, desmontar };
}
