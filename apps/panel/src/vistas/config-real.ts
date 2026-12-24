// Vista "Configuración" del MODO REAL (fase 4): tarifa del servidor,
// conexión, modo demo. La tarifa se cambia SOLO con rol admin y el servidor
// valida; aquí se muestra la última que devolvió.
//
// Organizada por categorías: Tarifa · Catálogo · Apariencia · Conexión y
// respaldo. Todas las secciones se renderizan (la barra de categorías lleva
// a cada una); así los selectores y pruebas existentes siguen funcionando.

import type { EstadoReal } from "../lib/real";
import {
  actualizarCatalogo,
  cambiarTarifaReal,
  cargarCatalogo,
  configurarCatalogo,
  descargarPlantilla,
  refrescarHistorial,
  refrescarEstado,
} from "../lib/real";
import {
  panelCodigoEnrolamiento,
  panelRevocarCodigoEnrolamiento,
  type CodigoEnrolamientoResp,
} from "../lib/red";
import { formatearBs } from "../lib/tarifa";
import { icono } from "../lib/iconos";
import { escapar, toast } from "../lib/avisos";
import { htmlSeccionTema } from "../lib/seccion-tema";
import { setTema, type Tema } from "../lib/tema";
import type { VistaReal } from "./panel-real";


/** Sección «Catálogo de productos (Excel)» (fase 7). */
function htmlCajaCodigo(cod: CodigoEnrolamientoResp | null): string {
  if (!cod) return `<p class="desc" style="margin-top:10px">No hay ningún código mostrado. El código es de un solo uso, vence (15 min por defecto) y puede revocarse.</p>`;
  const fecha = new Date(cod.expira_en);
  const hora = Number.isNaN(fecha.getTime()) ? cod.expira_en : fecha.toLocaleTimeString("es-VE", { hour: "2-digit", minute: "2-digit" });
  return `<div class="catalogo-import ok" role="status" data-codigo-box>
    <b>${icono("escudo", 14)} Código de instalación para ${escapar(cod.pc_id)}</b>
    <div style="font-size:22px;letter-spacing:2px;margin:8px 0"><code data-codigo-valor>${escapar(cod.codigo)}</code></div>
    <div class="desc">Vence a las ${escapar(hora)} · un solo uso · no se guarda en claro en el servidor.</div>
    <div class="fila-botones" style="margin-top:8px">
      <button class="btn btn-secundario chico" type="button" data-accion="copiar-codigo">${icono("lista", 13)} Copiar código</button>
      <button class="btn btn-ghost chico" type="button" data-accion="rev-codigo">Revocar códigos de ${escapar(cod.pc_id)}</button>
    </div>
  </div>`;
}

function htmlSeccionEstaciones(e: EstadoReal, esAdmin: boolean, cod: CodigoEnrolamientoResp | null): string {
  const pcs = e.estado?.pcs ?? [];
  const opciones = pcs.length
    ? `<select data-campo="cod_pc" ${esAdmin ? "" : "disabled"}>${pcs.map((p) => `<option value="${escapar(p.id)}">${escapar(p.id)} · ${escapar(p.nombre)}</option>`).join("")}</select>`
    : `<input type="text" data-campo="cod_pc" placeholder="PC-01" spellcheck="false" ${esAdmin ? "" : "disabled"} />`;
  return `
    <section class="panel" id="panel-estaciones">
      <h2>${icono("escudo", 16)} Estaciones e instalación del agente</h2>
      <p class="desc">El instalador <b>NicePanel-Agent-Setup.exe</b> ya no pide contraseñas de administrador. Genera aquí un <b>código de un solo uso</b> para la estación y escríbelo en el asistente. El código vence a los 15 minutos, solo sirve para esa PC y puede revocarse.</p>
      <div class="form-grid" style="margin-top:10px">
        <div class="campo"><label for="cod-pc">Estación a enrolar</label>${opciones}</div>
      </div>
      <div class="fila-botones">
        <button class="btn btn-primario chico" data-accion="gen-codigo" ${esAdmin ? "" : "disabled"}>${icono("escudo", 13)} Generar código de instalación</button>
      </div>
      <div data-codigo-zona>${htmlCajaCodigo(cod)}</div>
      <p class="desc" style="margin-top:8px">Reenrolar es seguro: la credencial anterior sigue funcionando hasta que la instalación nueva haga su primer heartbeat correcto.</p>
    </section>`;
}

function htmlSeccionCatalogo(e: EstadoReal, esAdmin: boolean): string {
  const c = e.catalogo;
  const imp = e.catalogoImport;
  const fecha = (iso: string | null | undefined) => {
    if (!iso) return "—";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return iso;
    const p = (n: number) => String(n).padStart(2, "0");
    return `${p(d.getDate())}/${p(d.getMonth() + 1)} ${p(d.getHours())}:${p(d.getMinutes())}`;
  };
  const yaImportado = c?.importado_en ?? null;
  const ruta = c?.ruta ?? "";
  const mapeo = c?.mapeo ?? null;
  const erroresFila = imp?.errores_fila ?? [];
  return `
      <section class="panel" id="panel-catalogo">
        <h2>${icono("lista", 16)} Catálogo de productos (Excel)</h2>
        <p class="desc">El servidor de esta PC importa <b>catalogo.xlsx</b> (Código · Descripción · Precio en Bs.) y lo guarda en su base. Las cajas consultan el mismo catálogo por la LAN; no hace falta tener Excel instalado.</p>
        ${
          c && yaImportado
            ? `<div class="catalogo-estado">
            <span class="chip">${icono("check", 11)} ${c.productos} productos</span>
            <span class="chip">${icono("reloj", 11)} Última importación: ${fecha(c.importado_en)}</span>
            ${c.errores ? `<span class="chip chip-error">${icono("alerta", 11)} ${c.errores} fila${c.errores === 1 ? "" : "s"} con problemas</span>` : `<span class="chip">${icono("check", 11)} Sin errores</span>`}
            ${c.archivo ? `<span class="chip">${icono("escudo", 11)} Archivo: ${c.archivo.existe ? `${Math.round(c.archivo.tamano_bytes / 1024)} KB` : "no encontrado"}</span>` : ""}
          </div>`
            : `<div class="catalogo-estado"><span class="chip">Sin catálogo importado todavía</span></div>`
        }
        ${
          imp
            ? `<div class="catalogo-import ${imp.resultado === "rechazado" ? "error" : "ok"}" role="status">
            ${
              imp.resultado === "importado"
                ? `${icono("check", 13)} Importado: <b>${imp.productos} productos</b>${imp.errores ? ` · ${imp.errores} filas con problemas` : ""}.`
                : imp.resultado === "sin_cambios"
                  ? `${icono("info", 13)} El archivo no cambió desde la última importación (${imp.productos} productos).`
                  : `${icono("alerta", 13)} <b>No se importó:</b> ${escapar(imp.motivo ?? "archivo inválido")}. Se conserva el catálogo anterior.`
            }
          </div>`
            : ""
        }
        ${
          erroresFila.length
            ? `<details class="catalogo-errores"><summary>Ver filas con problemas (${erroresFila.length})</summary><ul>${erroresFila
                .slice(0, 50)
                .map((x) => `<li>Fila ${x.fila}${x.codigo ? ` · código ${escapar(x.codigo)}` : ""}: ${escapar(x.motivo)}</li>`)
                .join("")}</ul></details>`
            : ""
        }
        <div class="form-grid">
          <div class="campo">
            <label for="cat-ruta">Ruta del archivo (en la PC principal)</label>
            <input id="cat-ruta" type="text" data-campo="cat_ruta" value="${escapar(ruta)}" placeholder="C:\\NicePanel\\catalogo.xlsx" spellcheck="false" ${esAdmin ? "" : "disabled"} />
          </div>
        </div>
        <div class="form-grid" style="margin-top:12px">
          <div class="campo"><label for="cat-cod">Columna «Código» (nº)</label><input id="cat-cod" type="number" min="1" step="1" data-campo="cat_cod" value="${(mapeo?.codigo ?? 0) + 1}" ${esAdmin ? "" : "disabled"} /></div>
          <div class="campo"><label for="cat-desc">Columna «Descripción» (nº)</label><input id="cat-desc" type="number" min="1" step="1" data-campo="cat_desc" value="${(mapeo?.descripcion ?? 1) + 1}" ${esAdmin ? "" : "disabled"} /></div>
          <div class="campo"><label for="cat-precio">Columna «Precio» (nº)</label><input id="cat-precio" type="number" min="1" step="1" data-campo="cat_precio" value="${(mapeo?.precio ?? 2) + 1}" ${esAdmin ? "" : "disabled"} /></div>
        </div>
        <p class="desc" style="margin-top:10px">Si tu Excel tiene otros encabezados, ajusta los números de columna (1 = primera columna). El código se guarda como texto: conserva ceros iniciales (000101).</p>
        <div class="fila-botones">
          <button class="btn btn-primario chico" data-accion="cat-importar" ${esAdmin ? "" : "disabled"}>${icono("check", 13)} Importar catálogo</button>
          <button class="btn btn-secundario chico" data-accion="cat-actualizar" ${esAdmin ? "" : "disabled"}>${icono("refrescar", 13)} Actualizar catálogo</button>
          <button class="btn btn-secundario chico" data-accion="cat-forzar" ${esAdmin ? "" : "disabled"} title="Reimporta aunque el archivo no haya cambiado">${icono("rayo", 13)} Reimportar forzado</button>
          <button class="btn btn-ghost chico" data-accion="cat-plantilla" ${esAdmin ? "" : "disabled"}>${icono("descargar", 13)} Descargar plantilla</button>
          <button class="btn btn-ghost chico" data-accion="cat-refrescar">${icono("refrescar", 13)} Refrescar estado</button>
        </div>
        <p class="desc" style="margin-top:10px">Cuando reemplaces <b>catalogo.xlsx</b> en la carpeta, el servidor lo detecta solo (cada ~10 s) y lo importa de forma atómica si es válido. Si el archivo está dañado o bloqueado por Excel, se conserva el último catálogo válido.</p>
      </section>`;
}

export function crearVistaConfigReal(e: EstadoReal): VistaReal {
  let manejadores: Array<() => void> = [];
  /** Último código de enrolamiento generado (se muestra una sola vez). */
  let codigoEnrol: CodigoEnrolamientoResp | null = null;

  function html(): string {
    const t = e.estado?.tarifa_vigente ?? null;
    const esAdmin = e.rol === "admin";
    const demo = e.modo === "demo";

    const tarifaBlock =
      e.token && t
        ? `
      <section class="panel">
        <h2>${icono("dinero", 16)} Tarifa vigente en el servidor</h2>
        <p class="desc">Se aplica a las sesiones que se inicien desde ahora; las ya activas conservan su tarifa congelada.</p>
        <div class="previa">
          <span>${icono("dinero", 14)} <b>${formatearBs(t.precio_bloque_ves)}</b> cada ${t.minutos_bloque} min</span>
          <span>${icono("reloj", 14)} Tolerancia ${t.tolerancia_min} min</span>
          <span>${icono("rayo", 14)} Mínimo ${formatearBs(t.minimo_ves)}</span>
        </div>
        <div class="form-grid" style="margin-top:12px">
          <div class="campo"><label>Precio por bloque (Bs.)</label><input type="number" min="1" step="1" data-campo="r_precio" value="${t.precio_bloque_ves}" ${esAdmin ? "" : "disabled"} /></div>
          <div class="campo"><label>Minutos por bloque</label><input type="number" min="1" step="1" data-campo="r_bloque" value="${t.minutos_bloque}" ${esAdmin ? "" : "disabled"} /></div>
          <div class="campo"><label>Tolerancia (min)</label><input type="number" min="0" step="1" data-campo="r_tol" value="${t.tolerancia_min}" ${esAdmin ? "" : "disabled"} /></div>
          <div class="campo"><label>Mínimo por sesión (Bs.)</label><input type="number" min="0" step="1" data-campo="r_min" value="${t.minimo_ves}" ${esAdmin ? "" : "disabled"} /></div>
        </div>
        <div class="fila-botones">
          <button class="btn btn-primario chico" data-accion="aplicar-tarifa-real" ${esAdmin ? "" : "disabled"}>${icono("check", 13)} Aplicar tarifa en el servidor</button>
          <button class="btn btn-secundario chico" data-accion="refrescar-estado">${icono("refrescar", 13)} Refrescar</button>
        </div>
        ${esAdmin ? "" : `<p class="desc" style="margin-top:10px">Solo el rol <b>admin</b> puede cambiar la tarifa.</p>`}
      </section>`
        : `<section class="panel"><h2>${icono("dinero", 16)} Tarifa</h2><p class="desc">Inicia sesión en el Panel para ver la tarifa vigente del servidor.</p></section>`;

    return `
      <div class="banner-demo" role="note">${icono("info", 15)}<span><b>${
        demo ? "Modo demo activo" : "Modo real"
      }:</b> ${
        demo
          ? "estás en el prototipo local con datos simulados; para usar el servidor pasa a modo real desde el Panel."
          : "los datos son del servidor LAN y se guardan en su base SQLite."
      }</span></div>

      <nav class="cat-nav" aria-label="Categorías de configuración">
        <button class="cat-btn activo" type="button" data-cat-ir="cat-tarifa">${icono("dinero", 14)} Tarifa</button>
        <button class="cat-btn" type="button" data-cat-ir="cat-catalogo">${icono("lista", 14)} Catálogo XLSX</button>
        <button class="cat-btn" type="button" data-cat-ir="cat-estaciones">${icono("escudo", 14)} Estaciones</button>
        <button class="cat-btn" type="button" data-cat-ir="cat-apariencia">${icono("monitor", 14)} Apariencia</button>
        <button class="cat-btn" type="button" data-cat-ir="cat-conexion">${icono("wifi", 14)} Conexión y respaldo</button>
      </nav>

      <div class="cat-secciones">
        <div class="cat-seccion" id="cat-tarifa">${tarifaBlock}</div>

        <div class="cat-seccion" id="cat-catalogo">${htmlSeccionCatalogo(e, esAdmin)}</div>

        <div class="cat-seccion" id="cat-estaciones">${htmlSeccionEstaciones(e, esAdmin, codigoEnrol)}</div>

        <div class="cat-seccion" id="cat-apariencia">${htmlSeccionTema("tema-real")}</div>

        <div class="cat-seccion cat-grupo" id="cat-conexion">
          <section class="panel">
            <h2>${icono("wifi", 16)} Conexión</h2>
            <p class="desc">Servidor: <b>${e.cfg.servidor || "sin configurar"}</b> · Usuario: <b>${e.cfg.usuario || "—"}</b> · Rol: <b>${e.rol ?? "—"}</b></p>
            <div class="fila-botones" style="margin-top:0">
              <button class="btn btn-secundario chico" data-accion="ir-real">${icono("plug", 13)} Volver a modo real</button>
              <button class="btn btn-ghost chico" data-accion="ir-demo">${icono("alerta", 13)} Ir al modo demo</button>
            </div>
          </section>

          <section class="panel">
            <h2>${icono("escudo", 16)} Respaldo y auditoría</h2>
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
          </section>
        </div>
      </div>`;
  }

  function montar(raiz: HTMLElement) {
    if (e.token && !e.catalogo) void cargarCatalogo();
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
      const cat = (ev.target as HTMLElement).closest("[data-cat-ir]") as HTMLElement | null;
      if (cat) {
        const destino = raiz.querySelector<HTMLElement>(`#${cat.dataset.catIr}`);
        raiz.querySelectorAll<HTMLElement>(".cat-btn").forEach((b) => b.classList.toggle("activo", b === cat));
        destino?.scrollIntoView({ block: "start" });
        return;
      }
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (!el) return;
      const accion = el.dataset.accion;
      const pintarCodigo = () => {
        const zona = raiz.querySelector<HTMLElement>("[data-codigo-zona]");
        if (zona) zona.innerHTML = htmlCajaCodigo(codigoEnrol);
      };
      if (accion === "gen-codigo") {
        const pcId = (raiz.querySelector<HTMLInputElement | HTMLSelectElement>('[data-campo="cod_pc"]')?.value ?? "").trim();
        if (!pcId) {
          toast("Indica la estación (p. ej. PC-01)", "info");
          return;
        }
        if (!e.token) {
          toast("Inicia sesión como administrador para generar códigos", "info");
          return;
        }
        try {
          codigoEnrol = await panelCodigoEnrolamiento(e.cfg, e.token, pcId);
          pintarCodigo();
          toast(`Código generado para ${codigoEnrol.pc_id} · vence en ${Math.round(codigoEnrol.expira_en_seg / 60)} min`);
        } catch (err) {
          toast(String(err), "info");
        }
        return;
      }
      if (accion === "rev-codigo") {
        if (!e.token || !codigoEnrol) return;
        try {
          const r = await panelRevocarCodigoEnrolamiento(e.cfg, e.token, codigoEnrol.pc_id);
          codigoEnrol = null;
          pintarCodigo();
          toast(r.revocados > 0 ? "Código revocado" : "No había códigos activos", "info");
        } catch (err) {
          toast(String(err), "info");
        }
        return;
      }
      if (accion === "copiar-codigo") {
        if (codigoEnrol) {
          void navigator.clipboard?.writeText(codigoEnrol.codigo);
          toast("Código copiado");
        }
        return;
      }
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
      if (accion === "cat-actualizar") {
        const r = await actualizarCatalogo(false);
        toast(
          r?.resultado === "importado"
            ? `Catálogo importado: ${r.productos} productos`
            : r?.resultado === "sin_cambios"
              ? "El archivo no cambió"
              : `No se importó: ${r?.motivo ?? "error"}`,
          r?.resultado === "rechazado" ? "info" : "ok",
        );
        return;
      }
      if (accion === "cat-forzar") {
        const r = await actualizarCatalogo(true);
        toast(r?.resultado === "importado" ? `Catálogo reimportado: ${r.productos} productos` : `No se importó: ${r?.motivo ?? "error"}`, r?.resultado === "importado" ? "ok" : "info");
        return;
      }
      if (accion === "cat-refrescar") {
        await cargarCatalogo();
        toast("Estado del catálogo actualizado");
        return;
      }
      if (accion === "cat-plantilla") {
        const ruta = raiz.querySelector<HTMLInputElement>('[data-campo="cat_ruta"]')?.value.trim() ?? "";
        const destino = ruta || "catalogo.xlsx";
        const r = await descargarPlantilla(destino);
        toast(r ? `Plantilla guardada en ${r}` : "No se pudo guardar la plantilla", r ? "ok" : "info");
        return;
      }
      if (accion === "cat-importar") {
        const ruta = raiz.querySelector<HTMLInputElement>('[data-campo="cat_ruta"]')?.value.trim() ?? "";
        const n = (c: string, def: number) => {
          const v = Number(raiz.querySelector<HTMLInputElement>(`[data-campo="${c}"]`)?.value ?? "");
          return Number.isFinite(v) && v >= 1 ? Math.trunc(v) - 1 : def;
        };
        const mapeo = { codigo: n("cat_cod", 0), descripcion: n("cat_desc", 1), precio: n("cat_precio", 2) };
        const r = await configurarCatalogo(ruta || null, mapeo, false, true);
        toast(
          r?.resultado === "importado"
            ? `Catálogo importado: ${r.productos} productos${r.errores ? ` (${r.errores} filas con problemas)` : ""}`
            : `No se importó: ${r?.motivo ?? "error"}`,
          r?.resultado === "importado" ? "ok" : "info",
        );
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
