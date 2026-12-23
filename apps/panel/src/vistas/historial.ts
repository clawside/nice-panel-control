// Vista "Historial": sesiones finalizadas en la demo (datos simulados).
//
// Incluye filtros y búsqueda SOLO de interfaz sobre el historial ya cargado
// (PC, texto y fecha). No altera el estado ni la persistencia de la demo.

import type { EstadoApp } from "../lib/estado";
import { actualizar } from "../lib/estado";
import { duracionLegible, fechaHora, formatearBs } from "../lib/tarifa";
import { icono } from "../lib/iconos";
import { escapar } from "../lib/avisos";
import type { VistaPanel } from "./panel";

type FiltroDemo = { texto: string; pc: string; fecha: string };
const filtro: FiltroDemo = { texto: "", pc: "", fecha: "" };

function claveFecha(ms: number): string {
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return "";
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

function filtrar(hist: EstadoApp["historial"]): EstadoApp["historial"] {
  return hist.filter((s) => {
    if (filtro.pc && s.pc !== filtro.pc) return false;
    if (filtro.fecha && claveFecha(s.inicio) !== filtro.fecha) return false;
    const q = filtro.texto.trim().toLowerCase();
    if (q && !`${s.pc} demo ${fechaHora(s.inicio)}`.toLowerCase().includes(q)) return false;
    return true;
  });
}

function tabla(visibles: EstadoApp["historial"]): string {
  if (visibles.length === 0) {
    return `<div class="vacio"><strong>Sin resultados</strong>Ajusta los filtros o limpia la búsqueda para ver las sesiones.</div>`;
  }
  const total = visibles.reduce((acc, s) => acc + s.importe_ves, 0);
  const totalMin = visibles.reduce((acc, s) => acc + s.minutos, 0);
  const filas = visibles
    .map(
      (s) => `
        <tr>
          <td><b>${escapar(s.pc)}</b></td>
          <td class="num">${fechaHora(s.inicio)}</td>
          <td class="num">${fechaHora(s.fin)}</td>
          <td class="num der">${duracionLegible(s.minutos)}</td>
          <td class="num der"><b>${formatearBs(s.importe_ves)}</b></td>
          <td><span class="chip">${icono("alerta", 11)} demo</span></td>
        </tr>`,
    )
    .join("");
  return `<table class="tabla" aria-label="Historial de sesiones">
      <thead><tr><th>PC</th><th>Inicio</th><th>Fin</th><th class="der">Duración</th><th class="der">Importe</th><th>Origen</th></tr></thead>
      <tbody>${filas}</tbody>
      <tfoot><tr><td colspan="3">Total (${visibles.length} ${visibles.length === 1 ? "sesión" : "sesiones"})</td><td class="num der">${duracionLegible(totalMin)}</td><td class="num der">${formatearBs(total)}</td><td></td></tr></tfoot>
    </table>`;
}

export function crearVistaHistorial(estado: EstadoApp): VistaPanel {
  let limpiar: (() => void) | null = null;

  function html(): string {
    const e = estado;
    const visibles = filtrar(e.historial);
    const pcs = [...new Set(e.historial.map((s) => s.pc))].sort((a, b) => a.localeCompare(b, "es"));
    if (filtro.pc && !pcs.includes(filtro.pc)) pcs.push(filtro.pc);
    const opcionesPc = `<option value="">Todas las PC</option>${pcs
      .map((p) => `<option value="${escapar(p)}" ${p === filtro.pc ? "selected" : ""}>${escapar(p)}</option>`)
      .join("")}`;

    return `
      <div class="banner-demo" role="note">${icono("alerta", 15)}<span><b>Historial simulado:</b> solo las sesiones finalizadas en este prototipo. La persistencia real llega con el servidor en la fase 2.</span></div>

      <section class="panel">
        <h2>${icono("historial", 16)} Sesiones finalizadas</h2>
        <p class="desc">Se guarda el consumo con el que se cobraría en Saint. Nada de esto se envía a Saint ni a caja.</p>
        <div class="hist-barra" role="search" aria-label="Filtrar historial de demo">
          <label class="hist-buscador">
            ${icono("buscar", 14)}
            <input type="search" data-filtro="texto" value="${escapar(filtro.texto)}" placeholder="Buscar por PC o fecha…" aria-label="Buscar en el historial de demo" />
          </label>
          <select class="hist-select" data-filtro="pc" aria-label="Filtrar por PC">${opcionesPc}</select>
          <input class="hist-fecha" type="date" data-filtro="fecha" value="${escapar(filtro.fecha)}" aria-label="Filtrar por fecha de inicio" title="Fecha de inicio" />
          <button class="btn btn-ghost chico" type="button" data-accion="limpiar-filtros" title="Quitar todos los filtros">${icono("x", 12)} Limpiar</button>
          <span class="hist-conteo" id="hist-conteo">${visibles.length} de ${e.historial.length} sesiones</span>
        </div>
        <div class="tabla-wrap" id="hist-cuerpo">${
          e.historial.length === 0
            ? `<div class="vacio"><strong>Sin sesiones todavía</strong>Inicia una sesión en el Panel y fínalizala para verla aquí.</div>`
            : tabla(visibles)
        }</div>
      </section>

      <div class="fila-botones">
        <button class="btn btn-secundario chico" data-accion="limpiar-historial">${icono("x", 13)} Vaciar historial de demo</button>
      </div>`;
  }

  function repintarTabla(raiz: HTMLElement) {
    if (estado.historial.length === 0) return;
    const visibles = filtrar(estado.historial);
    const cuerpo = raiz.querySelector<HTMLElement>("#hist-cuerpo");
    const conteo = raiz.querySelector<HTMLElement>("#hist-conteo");
    if (cuerpo) cuerpo.innerHTML = tabla(visibles);
    if (conteo) conteo.textContent = `${visibles.length} de ${estado.historial.length} sesiones`;
  }

  function montar(raiz: HTMLElement) {
    const alFiltro = (ev: Event) => {
      const el = ev.target as HTMLElement | null;
      const campo = el?.dataset?.filtro;
      if (!el || !campo || !(el instanceof HTMLInputElement || el instanceof HTMLSelectElement)) return;
      if (campo in filtro) {
        filtro[campo as keyof FiltroDemo] = el.value;
        repintarTabla(raiz);
      }
    };
    const alClic = (ev: Event) => {
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (el?.dataset.accion === "limpiar-filtros") {
        filtro.texto = "";
        filtro.pc = "";
        filtro.fecha = "";
        raiz.querySelectorAll<HTMLInputElement | HTMLSelectElement>("[data-filtro]").forEach((i) => {
          i.value = "";
        });
        repintarTabla(raiz);
        return;
      }
      if (el?.dataset.accion === "limpiar-historial") {
        actualizar((e) => { e.historial = []; });
      }
    };
    raiz.addEventListener("input", alFiltro);
    raiz.addEventListener("change", alFiltro);
    raiz.addEventListener("click", alClic);
    limpiar = () => {
      raiz.removeEventListener("input", alFiltro);
      raiz.removeEventListener("change", alFiltro);
      raiz.removeEventListener("click", alClic);
    };
  }

  function desmontar() {
    limpiar?.();
    limpiar = null;
  }

  return { html, montar, tick: () => {}, desmontar };
}
