// Vista "Historial" del MODO REAL (fase 4): sesiones del servidor.
//
// El historial real nunca se mezcla con el de la demo. Los importes son los
// definitivos que guardó el servidor (no estimados de UI).
//
// Filtros y búsqueda son SOLO de interfaz sobre el historial ya cargado
// (PC, estado, texto y fecha); no cambian la API ni la base.

import type { EstadoReal } from "../lib/real";
import { cargarCuentasPendientes, refrescarHistorial } from "../lib/real";
import { duracionLegible, formatearBs, formatearCentavos } from "../lib/tarifa";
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

/** Clave local YYYY-MM-DD para comparar con <input type="date">. */
function claveFecha(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

type FiltroHistorial = { texto: string; pc: string; estado: string; fecha: string };
// Se conserva entre repintados de la vista (solo UI, en memoria).
const filtro: FiltroHistorial = { texto: "", pc: "", estado: "", fecha: "" };

function coincideTexto(s: { pc_nombre: string; operador_fin: string | null; operador_inicio: string | null; estado: string }, texto: string): boolean {
  const q = texto.trim().toLowerCase();
  if (!q) return true;
  return [s.pc_nombre, s.estado, s.operador_fin ?? "", s.operador_inicio ?? ""].some((v) => v.toLowerCase().includes(q));
}

function htmlOpciones(valores: string[], actual: string, etiquetaTodas: string): string {
  const set = new Set(valores.filter(Boolean));
  if (actual && !set.has(actual)) set.add(actual);
  const ops = [...set]
    .sort((a, b) => a.localeCompare(b, "es"))
    .map((v) => `<option value="${escapar(v)}" ${v === actual ? "selected" : ""}>${escapar(v)}</option>`)
    .join("");
  return `<option value="">${escapar(etiquetaTodas)}</option>${ops}`;
}

function tablaSesiones(visibles: EstadoReal["historial"]): string {
  if (visibles.length === 0) {
    return `<div class="vacio"><strong>Sin resultados</strong>Ajusta los filtros o limpia la búsqueda para ver las sesiones.</div>`;
  }
  const totalImporte = visibles.reduce((a, s) => a + s.importe_ves, 0);
  const totalSeg = visibles.reduce((a, s) => a + s.duracion_seg, 0);
  const filas = visibles
    .map(
      (s) => `
        <tr>
          <td><b>${escapar(s.pc_nombre)}</b></td>
          <td class="num">${fechaLocal(s.inicio)}</td>
          <td class="num">${fechaLocal(s.fin)}</td>
          <td class="num der">${duracionLegible(Math.floor(s.duracion_seg / 60))}</td>
          <td class="num der"><b>${formatearBs(s.importe_ves)}</b></td>
          <td><span class="chip">${icono("usuarios", 11)} ${escapar(s.operador_fin ?? s.operador_inicio ?? "—")}</span></td>
          <td><span class="chip">${escapar(s.estado)}</span></td>
        </tr>`,
    )
    .join("");
  return `<table class="tabla" aria-label="Historial de sesiones del servidor">
      <thead><tr><th>PC</th><th>Inicio</th><th>Fin</th><th class="der">Duración</th><th class="der">Importe</th><th>Operador</th><th>Estado</th></tr></thead>
      <tbody>${filas}</tbody>
      <tfoot><tr><td colspan="3">Total (${visibles.length} ${visibles.length === 1 ? "sesión" : "sesiones"})</td><td class="num der">${duracionLegible(Math.floor(totalSeg / 60))}</td><td class="num der">${formatearBs(totalImporte)}</td><td colspan="2"></td></tr></tfoot>
    </table>`;
}

function filtrarSesiones(h: EstadoReal["historial"]): EstadoReal["historial"] {
  return h.filter((s) => {
    if (filtro.pc && s.pc_nombre !== filtro.pc) return false;
    if (filtro.estado && s.estado !== filtro.estado) return false;
    if (filtro.fecha && claveFecha(s.inicio) !== filtro.fecha) return false;
    return coincideTexto(s, filtro.texto);
  });
}

export function crearVistaHistorialReal(e: EstadoReal): VistaReal {
  let manejadores: Array<() => void> = [];

  function html(): string {
    if (!e.token) {
      return `<div class="banner-demo" role="note">${icono("info", 15)}<span>El historial real requiere sesión de administrador. Inicia sesión en el <b>Panel</b>.</span></div>`;
    }
    const h = [...e.historial].sort((a, b) => Date.parse(b.inicio) - Date.parse(a.inicio));
    const visibles = filtrarSesiones(h);

    // Cuentas de sesiones cerradas con saldo pendiente / historial de cuentas.
    const pend = e.cuentasPendientes ?? [];
    const pendientes = pend.filter((c) => c.saldo_pendiente_centavos > 0);
    const filasPend = pendientes
      .map(
        (c) => `
        <tr>
          <td><b>${escapar(c.pc_nombre)}</b><div class="pc-extra">${escapar(c.sesion_id)}</div></td>
          <td class="num">${fechaLocal(c.inicio)}</td>
          <td class="num">${c.fin ? fechaLocal(c.fin) : "—"}</td>
          <td class="num der">${formatearBs(c.importe_tiempo_ves)}</td>
          <td class="num der">${formatearCentavos(c.subtotal_productos_centavos)}${c.productos_vigentes ? ` <span class="cuenta-pill">${c.productos_vigentes} prod.</span>` : ""}</td>
          <td class="num der">${formatearCentavos(c.total_centavos)}</td>
          <td class="num der">− ${formatearCentavos(c.pagado_centavos)}</td>
          <td class="num der"><b class="saldo-pill">${formatearCentavos(c.saldo_pendiente_centavos)}</b></td>
          <td><button class="btn btn-secundario chico" data-accion="ver-cuenta-cerrada" data-sesion="${escapar(c.sesion_id)}" data-pc="${escapar(c.pc_id)}">Ver cuenta</button></td>
        </tr>`,
      )
      .join("");
    const totalPend = pendientes.reduce((a, c) => a + c.saldo_pendiente_centavos, 0);

    const pcs = [...new Set(h.map((s) => s.pc_nombre))];
    const estados = [...new Set(h.map((s) => s.estado))];

    return `
      <div class="fila-botones" style="justify-content:flex-end;margin-top:0;margin-bottom:10px">
        <button class="btn btn-secundario chico" data-accion="abrir-cuenta-historico" title="Sesiones cerradas con saldo pendiente (y su cuenta)">${icono("lista", 13)} Cuentas con saldo pendiente${pendientes.length ? ` (${pendientes.length})` : ""}</button>
        <button class="btn btn-secundario chico" data-accion="refrescar-historial">${icono("refrescar", 13)} Refrescar</button>
      </div>
      ${
        pendientes.length
          ? `<section class="panel panel-pendientes" aria-label="Cuentas con saldo pendiente">
              <h2>${icono("dinero", 16)} Cuentas con saldo pendiente</h2>
              <p class="desc">Sesiones ya cerradas (el tiempo se detuvo) que aún tienen saldo a cobrar manualmente en Saint. El saldo no se arrastra a la próxima sesión de la PC.</p>
              <div class="tabla-wrap">
              <table class="tabla" aria-label="Cuentas con saldo pendiente">
                <thead><tr><th>PC / Sesión</th><th>Inicio</th><th>Fin</th><th class="der">Tiempo</th><th class="der">Productos</th><th class="der">Total</th><th class="der">Pagado</th><th class="der">Saldo</th><th></th></tr></thead>
                <tbody>${filasPend}</tbody>
                <tfoot><tr><td colspan="7">Saldo pendiente total</td><td class="num der"><b>${formatearCentavos(totalPend)}</b></td><td></td></tr></tfoot>
              </table>
              </div>
            </section>`
          : ""
      }
      <div id="cuenta-historico-ancla"></div>
      <section class="panel">
        <h2>${icono("historial", 16)} Sesiones registradas en el servidor</h2>
        <p class="desc">Consumo registrado para cobrar en Saint. Nice Panel Control no cobra ni factura: solo muestra el importe.</p>
        <div class="hist-barra" role="search" aria-label="Filtrar historial">
          <label class="hist-buscador">
            ${icono("buscar", 14)}
            <input type="search" data-filtro="texto" value="${escapar(filtro.texto)}" placeholder="Buscar por PC, operador o estado…" aria-label="Buscar en el historial" />
          </label>
          <select class="hist-select" data-filtro="pc" aria-label="Filtrar por PC">
            ${htmlOpciones(pcs, filtro.pc, "Todas las PC")}
          </select>
          <select class="hist-select" data-filtro="estado" aria-label="Filtrar por estado">
            ${htmlOpciones(estados, filtro.estado, "Todos los estados")}
          </select>
          <input class="hist-fecha" type="date" data-filtro="fecha" value="${escapar(filtro.fecha)}" aria-label="Filtrar por fecha de inicio" title="Fecha de inicio" />
          <button class="btn btn-ghost chico" type="button" data-accion="limpiar-filtros" title="Quitar todos los filtros">${icono("x", 12)} Limpiar</button>
          <span class="hist-conteo" id="hist-conteo">${visibles.length} de ${h.length} sesiones</span>
        </div>
        <div class="tabla-wrap" id="hist-cuerpo">${
          h.length === 0
            ? `<div class="vacio"><strong>Sin sesiones todavía</strong>Inicia una sesión en el Panel y fínalizala para verla aquí.</div>`
            : tablaSesiones(visibles)
        }</div>
      </section>`;
  }

  /** Repinta solo la tabla y el contador con los filtros actuales. */
  function repintarTabla(raiz: HTMLElement) {
    const h = [...e.historial].sort((a, b) => Date.parse(b.inicio) - Date.parse(a.inicio));
    if (h.length === 0) return;
    const visibles = filtrarSesiones(h);
    const cuerpo = raiz.querySelector<HTMLElement>("#hist-cuerpo");
    const conteo = raiz.querySelector<HTMLElement>("#hist-conteo");
    if (cuerpo) cuerpo.innerHTML = tablaSesiones(visibles);
    if (conteo) conteo.textContent = `${visibles.length} de ${h.length} sesiones`;
  }

  function montar(raiz: HTMLElement) {
    // Al entrar al historial se cargan las cuentas pendientes (si hay sesión).
    if (e.token && (e.cuentasPendientes?.length ?? 0) === 0) void cargarCuentasPendientes(true);

    const alFiltro = (ev: Event) => {
      const el = ev.target as HTMLElement | null;
      const campo = el?.dataset?.filtro;
      if (!el || !campo) return;
      if (!(el instanceof HTMLInputElement || el instanceof HTMLSelectElement)) return;
      if (campo in filtro) {
        filtro[campo as keyof FiltroHistorial] = el.value;
        repintarTabla(raiz);
      }
    };
    raiz.addEventListener("input", alFiltro);
    raiz.addEventListener("change", alFiltro);
    manejadores.push(() => {
      raiz.removeEventListener("input", alFiltro);
      raiz.removeEventListener("change", alFiltro);
    });

    const alClic = async (ev: Event) => {
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (!el) return;
      if (el.dataset.accion === "limpiar-filtros") {
        filtro.texto = "";
        filtro.pc = "";
        filtro.estado = "";
        filtro.fecha = "";
        raiz.querySelectorAll<HTMLInputElement | HTMLSelectElement>("[data-filtro]").forEach((i) => {
          i.value = "";
        });
        repintarTabla(raiz);
        return;
      }
      if (el.dataset.accion === "refrescar-historial") {
        await refrescarHistorial();
        await cargarCuentasPendientes(true);
        toast("Historial actualizado");
      }
      if (el.dataset.accion === "ver-cuenta-cerrada") {
        const sid = el.dataset.sesion;
        const pc = el.dataset.pc;
        if (sid) {
          const m = await import("../lib/real");
          await m.abrirCuentaCerrada(pc ?? "", sid);
          const est = await import("../lib/estado");
          est.navegar("panel");
        }
        return;
      }
      if (el.dataset.accion === "abrir-cuenta-historico") {
        await cargarCuentasPendientes(false);
        toast("Cuentas actualizadas");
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
