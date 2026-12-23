// Vista "Configuración" del MODO REAL (fase 4): tarifa del servidor,
// conexión, modo demo. La tarifa se cambia SOLO con rol admin y el servidor
// valida; aquí se muestra la última que devolvió.

import type { EstadoReal } from "../lib/real";
import { cambiarTarifaReal, refrescarHistorial, refrescarEstado } from "../lib/real";
import { formatearBs } from "../lib/tarifa";
import { icono } from "../lib/iconos";
import { toast } from "../lib/avisos";
import { htmlSeccionTema } from "../lib/seccion-tema";
import { setTema, type Tema } from "../lib/tema";
import type { VistaReal } from "./panel-real";

export function crearVistaConfigReal(e: EstadoReal): VistaReal {
  let manejadores: Array<() => void> = [];

  function html(): string {
    const t = e.estado?.tarifa_vigente ?? null;
    const esAdmin = e.rol === "admin";
    const demo = e.modo === "demo";

    const tarifaBlock =
      e.token && t
        ? `
      <section class="panel">
        <h2>Tarifa vigente en el servidor</h2>
        <p class="desc">Se aplica a las sesiones que se inicien desde ahora; las ya activas conservan su tarifa congelada.</p>
        <div class="form-grid">
          <div class="campo"><label>Precio por bloque (Bs.)</label><input type="number" min="1" step="1" data-campo="r_precio" value="${t.precio_bloque_ves}" ${esAdmin ? "" : "disabled"} /></div>
          <div class="campo"><label>Minutos por bloque</label><input type="number" min="1" step="1" data-campo="r_bloque" value="${t.minutos_bloque}" ${esAdmin ? "" : "disabled"} /></div>
          <div class="campo"><label>Tolerancia (min)</label><input type="number" min="0" step="1" data-campo="r_tol" value="${t.tolerancia_min}" ${esAdmin ? "" : "disabled"} /></div>
          <div class="campo"><label>Mínimo por sesión (Bs.)</label><input type="number" min="0" step="1" data-campo="r_min" value="${t.minimo_ves}" ${esAdmin ? "" : "disabled"} /></div>
        </div>
        <div class="fila-botones">
          <button class="btn btn-primario chico" data-accion="aplicar-tarifa-real" ${esAdmin ? "" : "disabled"}>${icono("check", 13)} Aplicar tarifa en el servidor</button>
          <button class="btn btn-secundario chico" data-accion="refrescar-estado">${icono("refrescar", 13)} Refrescar</button>
        </div>
        ${esAdmin ? "" : `<p class="desc">Solo el rol <b>admin</b> puede cambiar la tarifa.</p>`}
      </section>`
        : `<section class="panel"><h2>Tarifa</h2><p class="desc">Inicia sesión en el Panel para ver la tarifa vigente del servidor.</p></section>`;

    return `
      <div class="banner-demo" role="note">${icono("info", 15)}<span><b>${
        demo ? "Modo demo activo" : "Modo real"
      }:</b> ${
        demo
          ? "estás en el prototipo local con datos simulados; para usar el servidor pasa a modo real desde el Panel."
          : "los datos son del servidor LAN y se guardan en su base SQLite."
      }</span></div>

      <section class="panel">
        <h2>${icono("wifi", 16)} Conexión</h2>
        <p class="desc">Servidor: <b>${e.cfg.servidor || "sin configurar"}</b> · Usuario: <b>${e.cfg.usuario || "—"}</b> · Rol: <b>${e.rol ?? "—"}</b></p>
        <div class="fila-botones">
          <button class="btn btn-secundario chico" data-accion="ir-real">${icono("plug", 13)} Volver a modo real</button>
          <button class="btn btn-ghost chico" data-accion="ir-demo">${icono("alerta", 13)} Ir al modo demo</button>
        </div>
      </section>

      ${htmlSeccionTema("tema-real")}

      ${tarifaBlock}

      <section class="panel">
        <h2>Respaldo y auditoría</h2>
        <p class="desc">El respaldo de la base se hace en el servidor (VACUUM INTO). Desde aquí puedes pedir uno indicando la ruta local de la PC principal.</p>
        <div class="form-grid">
          <div class="campo">
            <label for="r-respaldo">Ruta del respaldo (absoluta, en la PC principal)</label>
            <input id="r-respaldo" type="text" data-campo="r_respaldo" placeholder="C:\\NicePanel\\backups\\nice-panel-2026-12-22.db" spellcheck="false" />
          </div>
        </div>
        <div class="fila-botones">
          <button class="btn btn-secundario chico" data-accion="respaldar">${icono("escudo", 13)} Crear respaldo</button>
        </div>
      </section>`;
  }

  function montar(raiz: HTMLElement) {
    // Selector de tema (Claro / Oscuro / Sistema): aplica al instante y se
    // persiste en localStorage; el CSS se resuelve con data-tema.
    const alCambioTema = (ev: Event) => {
      const el = ev.target as HTMLElement | null;
      if (!el || !(el instanceof HTMLInputElement) || !el.dataset.temaOpcion) return;
      setTema(el.dataset.temaOpcion as Tema);
    };
    raiz.addEventListener("change", alCambioTema);
    manejadores.push(() => raiz.removeEventListener("change", alCambioTema));

    const alClic = async (ev: Event) => {
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (!el) return;
      const accion = el.dataset.accion;
      if (accion === "aplicar-tarifa-real") {
        const val = (c: string, def: number) => {
          const i = raiz.querySelector<HTMLInputElement>(`[data-campo="${c}"]`);
          const n = Math.trunc(Number(i?.value ?? def));
          return Number.isFinite(n) && n >= 0 ? n : def;
        };
        const t = {
          precio_bloque_ves: val("r_precio", 250),
          minutos_bloque: Math.max(1, val("r_bloque", 15)),
          tolerancia_min: val("r_tol", 5),
          minimo_ves: val("r_min", 250),
        };
        const ok = await cambiarTarifaReal(t);
        toast(ok ? "Tarifa actualizada en el servidor" : "El servidor rechazó la tarifa (revisa valores)", ok ? "ok" : "info");
        return;
      }
      if (accion === "refrescar-estado") {
        await refrescarEstado();
        await refrescarHistorial();
        toast("Estado refrescado");
        return;
      }
      if (accion === "ir-real") {
        (window as unknown as { __niceIrReal?: () => void }).__niceIrReal?.();
        return;
      }
      if (accion === "ir-demo") {
        (window as unknown as { __niceIrDemo?: () => void }).__niceIrDemo?.();
        return;
      }
      if (accion === "respaldar") {
        const ruta = raiz.querySelector<HTMLInputElement>('[data-campo="r_respaldo"]')?.value.trim() ?? "";
        if (!ruta) {
          toast("Escribe la ruta absoluta del respaldo", "info");
          return;
        }
        const { hayTauri } = await import("../lib/red");
        if (!hayTauri()) {
          toast("Solo disponible en la app de escritorio", "info");
          return;
        }
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("panel_respaldo", { cfg: e.cfg, token: e.token, ruta });
          toast("Respaldo creado");
        } catch (err) {
          toast(String(err), "info");
        }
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

/** Muestra el resumen de tarifa en una línea (usado por la cabecera). */
export function resumenTarifa(e: EstadoReal): string {
  const t = e.estado?.tarifa_vigente;
  return t ? `${formatearBs(t.precio_bloque_ves)} / ${t.minutos_bloque} min` : "";
}
