// Vista "Historial": sesiones finalizadas en la demo (datos simulados).

import type { EstadoApp } from "../lib/estado";
import { actualizar } from "../lib/estado";
import { duracionLegible, fechaHora, formatearBs } from "../lib/tarifa";
import { icono } from "../lib/iconos";
import type { VistaPanel } from "./panel";

export function crearVistaHistorial(estado: EstadoApp): VistaPanel {
  let limpiar: (() => void) | null = null;

  function html(): string {
    const e = estado;
    const total = e.historial.reduce((acc, s) => acc + s.importe_ves, 0);
    const totalMin = e.historial.reduce((acc, s) => acc + s.minutos, 0);

    const filas = e.historial
      .map(
        (s) => `
        <tr>
          <td><b>${s.pc}</b></td>
          <td class="num">${fechaHora(s.inicio)}</td>
          <td class="num">${fechaHora(s.fin)}</td>
          <td class="num der">${duracionLegible(s.minutos)}</td>
          <td class="num der"><b>${formatearBs(s.importe_ves)}</b></td>
          <td><span class="chip">${icono("alerta", 11)} demo</span></td>
        </tr>`,
      )
      .join("");

    return `
      <div class="banner-demo" role="note">${icono("alerta", 15)}<span><b>Historial simulado:</b> solo las sesiones finalizadas en este prototipo. La persistencia real llega con el servidor en la fase 2.</span></div>

      <section class="panel">
        <h2>Sesiones finalizadas</h2>
        <p class="desc">Se guarda el consumo con el que se cobraría en Saint. Nada de esto se envía a Saint ni a caja.</p>
        ${
          e.historial.length === 0
            ? `<div class="vacio"><strong>Sin sesiones todavía</strong>Inicia una sesión en el Panel y fínalizala para verla aquí.</div>`
            : `<table class="tabla" aria-label="Historial de sesiones">
                <thead><tr><th>PC</th><th>Inicio</th><th>Fin</th><th class="der">Duración</th><th class="der">Importe</th><th>Origen</th></tr></thead>
                <tbody>${filas}</tbody>
                <tfoot><tr><td colspan="3">Total (${e.historial.length} ${e.historial.length === 1 ? "sesión" : "sesiones"})</td><td class="num der">${duracionLegible(totalMin)}</td><td class="num der">${formatearBs(total)}</td><td></td></tr></tfoot>
              </table>`
        }
      </section>

      <div class="fila-botones">
        <button class="btn btn-secundario chico" data-accion="limpiar-historial">${icono("x", 13)} Vaciar historial de demo</button>
      </div>`;
  }

  function montar(raiz: HTMLElement) {
    const alClic = (ev: Event) => {
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (el?.dataset.accion === "limpiar-historial") {
        actualizar((e) => { e.historial = []; });
      }
    };
    raiz.addEventListener("click", alClic);
    limpiar = () => raiz.removeEventListener("click", alClic);
  }

  function desmontar() {
    limpiar?.();
    limpiar = null;
  }

  return { html, montar, tick: () => {}, desmontar };
}
