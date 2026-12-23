// Vista "Historial" del MODO REAL (fase 4): sesiones del servidor.
//
// El historial real nunca se mezcla con el de la demo. Los importes son los
// definitivos que guardó el servidor (no estimados de UI).

import type { EstadoReal } from "../lib/real";
import { cargarCuentasPendientes, refrescarHistorial } from "../lib/real";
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

    // Cuentas de sesiones cerradas con saldo pendiente / historial de cuentas.
    const pend = e.cuentasPendientes ?? [];
    const pendientes = pend.filter((c) => c.saldo_pendiente_ves > 0);
    const filasPend = pendientes
      .map(
        (c) => `
        <tr>
          <td><b>${escapar(c.pc_nombre)}</b><div class="pc-extra">${escapar(c.sesion_id)}</div></td>
          <td class="num">${fechaLocal(c.inicio)}</td>
          <td class="num">${c.fin ? fechaLocal(c.fin) : "—"}</td>
          <td class="num der">${formatearBs(c.importe_tiempo_ves)}</td>
          <td class="num der">${formatearBs(c.subtotal_productos_ves)}${c.productos_vigentes ? ` <span class="cuenta-pill">${c.productos_vigentes} prod.</span>` : ""}</td>
          <td class="num der">${formatearBs(c.total_ves)}</td>
          <td class="num der">− ${formatearBs(c.pagado_ves)}</td>
          <td class="num der"><b class="saldo-pill">${formatearBs(c.saldo_pendiente_ves)}</b></td>
          <td><button class="btn btn-secundario chico" data-accion="ver-cuenta-cerrada" data-sesion="${escapar(c.sesion_id)}" data-pc="${escapar(c.pc_id)}">Ver cuenta</button></td>
        </tr>`,
      )
      .join("");
    const totalPend = pendientes.reduce((a, c) => a + c.saldo_pendiente_ves, 0);

    return `
      <div class="fila-botones" style="justify-content:flex-end">
        <button class="btn btn-secundario chico" data-accion="abrir-cuenta-historico" title="Sesiones cerradas con saldo pendiente (y su cuenta)">${icono("lista", 13)} Cuentas con saldo pendiente${pendientes.length ? ` (${pendientes.length})` : ""}</button>
        <button class="btn btn-secundario chico" data-accion="refrescar-historial">${icono("refrescar", 13)} Refrescar</button>
      </div>
      ${
        pendientes.length
          ? `<section class="panel panel-pendientes" aria-label="Cuentas con saldo pendiente">
              <h2>${icono("dinero", 16)} Cuentas con saldo pendiente</h2>
              <p class="desc">Sesiones ya cerradas (el tiempo se detuvo) que aún tienen saldo a cobrar manualmente en Saint. El saldo no se arrastra a la próxima sesión de la PC.</p>
              <table class="tabla" aria-label="Cuentas con saldo pendiente">
                <thead><tr><th>PC / Sesión</th><th>Inicio</th><th>Fin</th><th class="der">Tiempo</th><th class="der">Productos</th><th class="der">Total</th><th class="der">Pagado</th><th class="der">Saldo</th><th></th></tr></thead>
                <tbody>${filasPend}</tbody>
                <tfoot><tr><td colspan="7">Saldo pendiente total</td><td class="num der"><b>${formatearBs(totalPend)}</b></td><td></td></tr></tfoot>
              </table>
            </section>`
          : ""
      }
      <div id="cuenta-historico-ancla"></div>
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
    // Al entrar al historial se cargan las cuentas pendientes (si hay sesión).
    if (e.token && (e.cuentasPendientes?.length ?? 0) === 0) void cargarCuentasPendientes(true);
    const alClic = async (ev: Event) => {
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (el?.dataset.accion === "refrescar-historial") {
        await refrescarHistorial();
        await cargarCuentasPendientes(true);
        toast("Historial actualizado");
      }
      if (el?.dataset.accion === "ver-cuenta-cerrada") {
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
      if (el?.dataset.accion === "abrir-cuenta-historico") {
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
