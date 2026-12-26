import "./estilos/base.css";
import "./estilos/app.css";
import "./estilos/splash.css";

// Tema (claro/oscuro/sistema) lo antes posible: antes de pintar el shell y el
// splash, para que no haya destello blanco al arrancar en modo oscuro.
import { aplicarTemaGuardado, suscribirTema, getTema, etiquetaTema } from "./lib/tema";
aplicarTemaGuardado();
import { actualizar, ahoraSim, finalizarPC, getEstado, iniciarPC, navegar, suscribir, guardarDemo } from "./lib/estado";
import { calcular, formatearBs } from "./lib/tarifa";
import { icono } from "./lib/iconos";
import { toast, escapar } from "./lib/avisos";
import { crearVistaPanel } from "./vistas/panel";
import { crearVistaHistorial } from "./vistas/historial";
import { crearVistaConfig } from "./vistas/config";
import { crearVistaPanelReal, type VistaReal } from "./vistas/panel-real";
import { crearVistaHistorialReal } from "./vistas/historial-real";
import { crearVistaConfigReal } from "./vistas/config-real";
import { crearSplash } from "./splash";
import { tarifaDelBackend } from "./lib/tauri";
import { cargarLogo, MARCA_APP } from "./lib/marca";
import { cambiarModo, cargarConfig, getReal, suscribirReal, type EstadoReal } from "./lib/real";
import type { VistaPanel } from "./vistas/panel";
import type { EstadoApp } from "./lib/estado";

// ---------------------------------------------------------------------------
// Shell: barra lateral plegable + cabecera + vista activa.
//
// Dos modos EXCLUYENTES:
//   - REAL (por defecto): datos del servidor LAN vía Rust (TLS con huella).
//   - DEMO: prototipo simulado local, etiquetado, sin servidor.
// Nunca se mezclan: `modo` decide qué estado y qué vistas se pintan.
// ---------------------------------------------------------------------------

const app = document.getElementById("app")!;

document.title = "Nice Panel Control · Nice Photo Store";

// Preferencia de barra plegada (solo UI local del panel).
const CLAVE_BARRA = "nice-panel-barra";
function leerBarraPlegada(): boolean {
  try {
    return localStorage.getItem(CLAVE_BARRA) === "plegada";
  } catch {
    return false;
  }
}
function guardarBarraPlegada(plegada: boolean) {
  try {
    localStorage.setItem(CLAVE_BARRA, plegada ? "plegada" : "abierta");
  } catch {
    /* sin localStorage: solo afecta a esta sesión */
  }
}

function horaTexto(): string {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

app.innerHTML = `
  <div class="app-shell" id="shell">
    <aside class="barra" aria-label="Navegación principal">
      <div class="marca">
        <span class="marca-icono" aria-hidden="true">${cargarLogo()}</span>
        <span class="marca-texto"><strong>${MARCA_APP}</strong><span>Nice Photo Store</span></span>
        <button class="barra-toggle" id="barra-toggle" type="button" aria-label="Plegar barra lateral" aria-expanded="true" title="Plegar barra lateral (Ctrl+B)">
          ${icono("panel", 16)}
        </button>
      </div>
      <nav class="nav" id="nav" aria-label="Secciones"></nav>
      <div class="pie-barra" id="pie-barra"></div>
    </aside>
    <main class="contenido">
      <header class="cabecera" id="cabecera"></header>
      <div id="vista"></div>
      <footer class="pie" id="pie"></footer>
    </main>
  </div>
`;

const shell = document.getElementById("shell")!;
const btnBarra = document.getElementById("barra-toggle")!;
const nav = document.getElementById("nav")!;
const pieBarra = document.getElementById("pie-barra")!;
const cabecera = document.getElementById("cabecera")!;
const vistaRaiz = document.getElementById("vista")!;
const pie = document.getElementById("pie")!;

let barraPlegada = leerBarraPlegada();
function aplicarBarra(plegada: boolean) {
  shell.classList.toggle("barra-plegada", plegada);
  btnBarra.setAttribute("aria-expanded", String(!plegada));
  btnBarra.setAttribute("aria-label", plegada ? "Expandir barra lateral" : "Plegar barra lateral");
  btnBarra.title = plegada ? "Expandir barra lateral (Ctrl+B)" : "Plegar barra lateral (Ctrl+B)";
}
aplicarBarra(barraPlegada);
btnBarra.addEventListener("click", () => {
  barraPlegada = !barraPlegada;
  guardarBarraPlegada(barraPlegada);
  aplicarBarra(barraPlegada);
});

// ---------------------------------------------------------------------------
// Zoom de interfaz: Ctrl + rueda del ratón, Ctrl + "+" / "-", Ctrl + 0 = 100 %.
// Preferencia local del equipo (no se sincroniza con el servidor).
// ---------------------------------------------------------------------------
const CLAVE_ZOOM = "nice-panel-zoom";
const ZOOM_MIN = 0.75;
const ZOOM_MAX = 1.5;
const ZOOM_PASO = 0.1;

function limitarZoom(n: number): number {
  return Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, Math.round(n * 100) / 100));
}
function leerZoom(): number {
  try {
    const v = parseFloat(localStorage.getItem(CLAVE_ZOOM) ?? "1");
    return Number.isFinite(v) ? limitarZoom(v) : 1;
  } catch {
    return 1;
  }
}
let zoomActual = leerZoom();
let zoomNativo: boolean | null = null;
let zoomNativoSet: ((escala: number) => Promise<void>) | null = null;
let zoomAvisoTimer: number | null = null;
let ruedaZoomBloqueada = false;

function pintarZoomCSS() {
  const raiz = document.documentElement;
  if (zoomActual === 1) raiz.style.removeProperty("zoom");
  else raiz.style.zoom = String(zoomActual);
  raiz.dataset.zoom = String(Math.round(zoomActual * 100));
}
function guardarZoom() {
  try {
    localStorage.setItem(CLAVE_ZOOM, String(zoomActual));
  } catch {
    /* preferencia solo de esta sesión */
  }
}
function avisarZoom() {
  if (zoomAvisoTimer != null) window.clearTimeout(zoomAvisoTimer);
  zoomAvisoTimer = window.setTimeout(() => {
    toast(`Zoom ${Math.round(zoomActual * 100)} %`, "info");
  }, 140);
}
function aplicarZoom(avisar = true) {
  guardarZoom();
  if (zoomNativo === true && zoomNativoSet) {
    document.documentElement.style.removeProperty("zoom");
    void zoomNativoSet(zoomActual).catch(() => {
      zoomNativo = false;
      pintarZoomCSS();
    });
  } else if (zoomNativo === false) {
    pintarZoomCSS();
  } else {
    pintarZoomCSS();
    if (!zoomNativoSet) {
      void import("@tauri-apps/api/webview")
        .then(async ({ getCurrentWebview }) => {
          const setter = (escala: number) => getCurrentWebview().setZoom(escala);
          zoomNativoSet = setter;
          await setter(zoomActual);
          zoomNativo = true;
          document.documentElement.style.removeProperty("zoom");
        })
        .catch(() => {
          zoomNativo = false;
          pintarZoomCSS();
        });
    }
  }
  document.documentElement.dataset.zoom = String(Math.round(zoomActual * 100));
  if (avisar) avisarZoom();
}
function cambiarZoom(delta: number) {
  const nuevo = limitarZoom(zoomActual + delta);
  if (nuevo === zoomActual) return;
  zoomActual = nuevo;
  aplicarZoom(true);
}
function fijarZoom(nuevo: number) {
  const n = limitarZoom(nuevo);
  if (n === zoomActual) return;
  zoomActual = n;
  aplicarZoom(true);
}
if (zoomActual !== 1) pintarZoomCSS();
void import("@tauri-apps/api/webview")
  .then(async ({ getCurrentWebview }) => {
    const setter = (escala: number) => getCurrentWebview().setZoom(escala);
    zoomNativoSet = setter;
    await setter(zoomActual);
    zoomNativo = true;
    document.documentElement.style.removeProperty("zoom");
    document.documentElement.dataset.zoom = String(Math.round(zoomActual * 100));
  })
  .catch(() => {
    zoomNativo = false;
    pintarZoomCSS();
  });

window.addEventListener(
  "wheel",
  (ev) => {
    if (!(ev.ctrlKey || ev.metaKey)) return;
    ev.preventDefault();
    if (ev.deltaY === 0 || ruedaZoomBloqueada) return;
    ruedaZoomBloqueada = true;
    window.setTimeout(() => {
      ruedaZoomBloqueada = false;
    }, 45);
    cambiarZoom(ev.deltaY < 0 ? ZOOM_PASO : -ZOOM_PASO);
  },
  { passive: false },
);
(window as unknown as Record<string, unknown>).__niceZoom = {
  get: () => zoomActual,
  set: (n: number) => fijarZoom(n),
};

type VistaActiva = VistaPanel | VistaReal;

let vistaMontada: VistaActiva | null = null;
let vistaMontadaModo: string | null = null;
let vistaMontadaNav: string | null = null;
let huellaVista = "";

/** Confirmación de finalización en el modo real (id de la PC). */
let confirmandoReal: string | null = null;

/** PC seleccionada con clic o teclas 1-4 (solo UI, para atajos). */
let pcSeleccionada: string | null = null;

function huellaDemo(e: EstadoApp): string {
  return JSON.stringify({ nav: e.navegacion, pcs: e.pcs, hist: e.historial, tar: e.tarifa, desf: e.desfaseSimMs, conf: e.confirmando });
}

function huellaReal(e: EstadoReal): string {
  return JSON.stringify({
    nav: getEstado().navegacion,
    rol: e.rol,
    estado: e.estado,
    err: e.errorRed,
    hist: e.historial.length,
    cfg: e.cfg,
    conf: confirmandoReal,
    av: e.aviso,
    // Cuenta de consumo (fase 6): abrir/cerrar el panel lateral y su contenido.
    cuentaAbierta: e.cuentaAbierta,
    cuenta: e.cuenta,
    cambiosCuenta: e.cambiosCuenta.length,
    errorCuenta: e.errorCuenta,
    cuentasActivas: e.cuentasPorSesion,
    cuentasPendientes: e.cuentasPendientes.length,
    cuentaEditando: e.cuentaEditando,
    // Catálogo y escaneo (fase 7).
    ultimoEscaneo: e.ultimoEscaneo,
    busquedaCatalogo: e.busquedaCatalogo,
    catalogo: e.catalogo,
    catalogoImport: e.catalogoImport,
  });
}

function modo(): "real" | "demo" {
  return getReal().modo;
}

function pintarNav() {
  const actual = getEstado().navegacion;
  const r = getReal();
  const d = getEstado();
  const items = [
    { id: "panel" as const, texto: "Panel", ico: "monitor" as const, cuenta: undefined as number | undefined },
    {
      id: "historial" as const,
      texto: "Historial",
      ico: "historial" as const,
      cuenta: (modo() === "demo" ? d.historial.length : r.historial.length) || undefined,
    },
    { id: "config" as const, texto: "Configuración", ico: "ajustes" as const, cuenta: undefined as number | undefined },
  ];
  nav.innerHTML = `
    <div class="nav-seccion" aria-hidden="true">Operación</div>
    ${items
      .map(
        (it) => `
      <button class="nav-item ${actual === it.id ? "activo" : ""}" data-nav="${it.id}" ${actual === it.id ? 'aria-current="page"' : ""} title="${it.texto}">
        <span class="ico">${icono(it.ico, 17)}</span><span class="nav-texto">${it.texto}</span>
        ${it.cuenta ? `<span class="cuenta">${it.cuenta}</span>` : ""}
      </button>`,
      )
      .join("")}`;
}

function pintarPieBarra() {
  const r = getReal();
  if (r.modo === "demo") {
    pieBarra.innerHTML = `
      <span class="demo-tag ante-tag">${icono("alerta", 11)} <span class="pie-texto">Modo demo</span></span>
      <span class="pie-texto">Datos simulados · sin servidor</span>
      <button class="btn btn-ghost chico" data-accion-global="ir-real" title="Volver a modo real">${icono("plug", 12)}<span class="nav-texto"> Volver a modo real</span></button>`;
  } else {
    const conectado = r.token != null && r.estado != null;
    const sinRed = r.errorRed != null;
    pieBarra.innerHTML = `
      <span class="demo-tag ${conectado ? "ok" : sinRed ? "err" : ""}">${icono(conectado ? "wifi" : sinRed ? "wifi-off" : "info", 11)} <span class="pie-texto">${conectado ? "Servidor LAN" : sinRed ? "Sin conexión" : "Modo real"}</span></span>
      <span class="pie-texto pie-servidor" title="${escapar(conectado ? r.cfg.servidor || "" : "")}">${conectado ? escapar(r.cfg.servidor || "") : "Configura el servidor en el Panel"}</span>
      ${
        r.token
          ? `<button class="btn btn-ghost chico" data-accion-global="salir" title="Cerrar sesión">${icono("candado", 12)}<span class="nav-texto"> Cerrar sesión</span></button>`
          : `<button class="btn btn-ghost chico" data-accion-global="ir-demo" title="Usar modo demo">${icono("monitor", 12)}<span class="nav-texto"> Usar modo demo</span></button>`
      }`;
  }
}

function tituloVista(navActual: EstadoApp["navegacion"], demo: boolean): { titulo: string; sub: string } {
  if (navActual === "panel") {
    return demo
      ? { titulo: "Panel", sub: "Estado de las 4 computadoras (demo simulada, sin servidor)" }
      : { titulo: "Panel", sub: "Estado de las computadoras según el servidor LAN" };
  }
  if (navActual === "historial") {
    return demo
      ? { titulo: "Historial", sub: "Sesiones finalizadas en la demo y su importe" }
      : { titulo: "Historial", sub: "Sesiones registradas por el servidor y su importe definitivo" };
  }
  return demo
    ? { titulo: "Configuración", sub: "Tarifa, tolerancia y datos de la simulación" }
    : { titulo: "Configuración", sub: "Tarifa del servidor, conexión LAN, respaldo y diagnóstico" };
}

function pintarCabecera() {
  const d = getEstado();
  const r = getReal();
  const t = tituloVista(d.navegacion, r.modo === "demo");
  let pills: string;
  if (r.modo === "demo") {
    pills = `
      <span class="pill pill-servidor">${icono("alerta", 13)} Servidor <b>· demo sin conexión</b></span>
      <span class="pill pill-demo">${icono("alerta", 13)} Datos simulados</span>`;
  } else if (r.errorRed) {
    pills = `
      <span class="pill pill-servidor err">${icono("wifi-off", 13)} Sin conexión <b>· ${escapar(r.errorRed.slice(0, 40))}</b></span>`;
  } else if (r.token && r.estado) {
    const seg = r.ultimoSondeo != null ? Math.max(0, Math.floor((Date.now() - r.ultimoSondeo) / 1000)) : null;
    const rolTxt = r.rol === "admin" ? "Administrador" : r.rol === "operador" ? "Operador" : (r.rol ?? "");
    pills = `
      <span class="pill pill-servidor ok" title="Conexión LAN activa">${icono("wifi", 13)} Servidor <b>· ${escapar(r.cfg.servidor)}</b></span>
      <span class="pill" title="Usuario y rol de la sesión">${icono("usuarios", 13)} ${escapar(r.cfg.usuario)} <b>· ${escapar(rolTxt)}</b></span>
      ${seg != null ? `<span class="pill" title="Último sondeo correcto">${icono("reloj", 13)} hace <b>${seg} s</b></span>` : ""}`;
  } else {
    pills = `
      <span class="pill pill-servidor">${icono("wifi", 13)} Servidor <b>· sin sesión</b></span>`;
  }
  // Pill informativa del tema activo (claro / oscuro / sistema).
  const temaPill = `<span class="pill pill-tema" title="Tema de la interfaz (se cambia en Configuración)">${icono("monitor", 13)} ${escapar(etiquetaTema(getTema()))}</span>`;
  // Reloj local: se actualiza cada segundo sin repintar la vista.
  const relojPill = `<span class="pill pill-reloj" title="Hora local">${icono("reloj", 13)}<b id="reloj-cab">${horaTexto()}</b></span>`;
  cabecera.innerHTML = `
    <div class="cabecera-titulo">
      <h1>${t.titulo}</h1>
      <p>${t.sub}</p>
    </div>
    <div class="cabecera-der">${pills}${temaPill}${relojPill}</div>`;
}

function crearVista(): VistaActiva {
  const d = getEstado();
  const r = getReal();
  if (r.modo === "demo") {
    if (d.navegacion === "historial") return crearVistaHistorial(d);
    if (d.navegacion === "config") return crearVistaConfig(d);
    return crearVistaPanel(d);
  }
  if (d.navegacion === "historial") return crearVistaHistorialReal(r);
  if (d.navegacion === "config") return crearVistaConfigReal(r);
  return crearVistaPanelReal(r, confirmandoReal);
}

function pintarVista() {
  vistaMontada?.desmontar();
  const d = getEstado();
  vistaMontada = crearVista();
  vistaRaiz.innerHTML = vistaMontada.html();
  vistaMontada.montar(vistaRaiz);
  vistaMontadaModo = getReal().modo;
  vistaMontadaNav = d.navegacion;
  huellaVista = getReal().modo === "demo" ? huellaDemo(getEstado()) : huellaReal(getReal());
}

function pintarPie() {
  const r = getReal();
  const d = getEstado();
  const atajos =
    d.navegacion === "panel"
      ? `<span class="pie-atajos" aria-hidden="true"><span><span class="kbd">1</span>–<span class="kbd">4</span> PC</span><span><span class="kbd">Enter</span> iniciar</span><span><span class="kbd">F</span> finalizar</span><span><span class="kbd">C</span> cuenta</span><span><span class="kbd">Esc</span> cerrar</span></span>`
      : "";
  if (r.modo === "demo") {
    const total = d.historial.reduce((a, s) => a + s.importe_ves, 0);
    pie.innerHTML = `<span>Nice Panel Control · modo demo (datos simulados) · v0.1.0</span>${atajos}<span>Historial: ${d.historial.length} sesiones · ${formatearBs(total)} (simulado)</span>`;
  } else {
    const h = r.historial;
    const total = h.reduce((a, s) => a + s.importe_ves, 0);
    pie.innerHTML = `<span>Nice Panel Control · v0.1.0 · servidor LAN</span>${atajos}<span>${r.token ? `Historial: ${h.length} sesiones · ${formatearBs(total)}` : "Sin sesión de administrador"}</span>`;
  }
}

function aplicarSeleccion() {
  document.querySelectorAll<HTMLElement>(".pc-demo").forEach((el) => {
    const sel = pcSeleccionada != null && el.dataset.pc === pcSeleccionada;
    el.classList.toggle("seleccionada", sel);
    if (sel) el.setAttribute("data-seleccionada", "true");
    else el.removeAttribute("data-seleccionada");
  });
}

function seleccionarPc(id: string | null) {
  pcSeleccionada = id;
  aplicarSeleccion();
}

function refrescar() {
  const r = getReal();
  const d = getEstado();
  if (d.navegacion !== "panel") pcSeleccionada = null;
  pintarNav();
  pintarCabecera();
  pintarPieBarra();
  const cambioAlgo =
    vistaMontadaModo !== r.modo ||
    vistaMontadaNav !== d.navegacion ||
    (r.modo === "demo" ? huellaDemo(d) !== huellaVista : huellaReal(r) !== huellaVista);
  if (cambioAlgo) {
    const foco = (document.activeElement as HTMLElement | null)?.dataset?.campo ?? null;
    pintarVista();
    aplicarSeleccion();
    if (foco) {
      const el = vistaRaiz.querySelector<HTMLInputElement>(`[data-campo="${foco}"]`);
      el?.focus();
    }
  }
  pintarPie();
}

nav.addEventListener("click", (ev) => {
  const el = (ev.target as HTMLElement).closest("[data-nav]") as HTMLElement | null;
  if (el) navegar(el.dataset.nav as EstadoApp["navegacion"]);
});

// Selección de estación con clic en la tarjeta (fuera de botones/campos).
document.addEventListener("click", (ev) => {
  const target = ev.target as HTMLElement | null;
  if (!target) return;
  const card = target.closest<HTMLElement>(".pc-demo");
  if (!card) return;
  if (target.closest("button, a, input, select, textarea, label")) return;
  seleccionarPc(card.dataset.pc ?? null);
});

// Acciones globales del pie de la barra lateral (cambio de modo / cierre de sesión).
document.addEventListener("click", async (ev) => {
  const el = (ev.target as HTMLElement).closest("[data-accion-global]") as HTMLElement | null;
  if (!el) return;
  const accion = el.dataset.accionGlobal;
  if (accion === "ir-demo") cambiarModo("demo");
  else if (accion === "ir-real") cambiarModo("real");
  else if (accion === "salir") {
    const m = await import("./lib/real");
    m.salir();
    toast("Sesión cerrada", "info");
  }
});

// La vista real pide confirmación de fin; el modal la devuelve aquí.
(window as unknown as Record<string, unknown>).__niceConfirmar = (id: string | null) => {
  confirmandoReal = id;
  refrescar();
};
(window as unknown as Record<string, unknown>).__niceIrDemo = () => cambiarModo("demo");
(window as unknown as Record<string, unknown>).__niceCuentaActual = () => getReal().cuenta;
(window as unknown as Record<string, unknown>).__niceIrReal = () => cambiarModo("real");

/** Busca un botón de acción de la tarjeta de una PC concreta. */
function botonPcDe(accion: string, pc: string): HTMLButtonElement | null {
  const botones = vistaRaiz.querySelectorAll<HTMLButtonElement>(`[data-accion="${accion}"]`);
  for (const b of botones) if (b.dataset.pc === pc) return b;
  return null;
}

/**
 * Atajos de teclado (documentados en el pie y en la ayuda del Panel):
 *   1–4  seleccionar PC        Enter  iniciar sesión de la PC seleccionada
 *   F    finalizar sesión     C      abrir cuenta de consumo (modo real)
 *   Esc  cerrar modal/panel lateral/limpiar selección
 *   Ctrl+B  plegar/expandir barra lateral
 * Se ignoran mientras se escribe en un formulario y cuando hay un modal o
 * panel lateral abierto (salvo Esc). Nunca se disparan con Ctrl/Alt/Meta.
 */
document.addEventListener("keydown", (ev) => {
  if ((ev.ctrlKey || ev.metaKey) && !ev.altKey) {
    if (ev.key === "=" || ev.key === "+") {
      ev.preventDefault();
      cambiarZoom(ZOOM_PASO);
      return;
    }
    if (ev.key === "-" || ev.key === "_") {
      ev.preventDefault();
      cambiarZoom(-ZOOM_PASO);
      return;
    }
    if (ev.key === "0") {
      ev.preventDefault();
      fijarZoom(1);
      return;
    }
    if (ev.key === "b" || ev.key === "B") {
      ev.preventDefault();
      barraPlegada = !barraPlegada;
      guardarBarraPlegada(barraPlegada);
      aplicarBarra(barraPlegada);
      return;
    }
  }
  if (ev.ctrlKey || ev.metaKey || ev.altKey) return;

  const r = getReal();
  const d = getEstado();
  const target = ev.target as HTMLElement | null;
  const escribiendo =
    !!target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT" || target.isContentEditable);
  const enControl = !!target && (target.tagName === "BUTTON" || target.tagName === "A");

  if (ev.key === "Escape") {
    if (r.modo === "real") {
      if (r.cuentaAbierta) {
        ev.preventDefault();
        void import("./lib/real").then((m) => m.cerrarCuenta());
        return;
      }
      if (confirmandoReal) {
        ev.preventDefault();
        confirmandoReal = null;
        refrescar();
        return;
      }
    } else if (d.confirmando != null) {
      ev.preventDefault();
      actualizar((e) => {
        e.confirmando = null;
      });
      return;
    }
    if (pcSeleccionada) seleccionarPc(null);
    return;
  }

  if (escribiendo || d.navegacion !== "panel") return;
  if (r.modo === "real" && (confirmandoReal != null || r.cuentaAbierta != null)) return;
  if (r.modo === "demo" && d.confirmando != null) return;

  if (/^[1-4]$/.test(ev.key)) {
    const cards = vistaRaiz.querySelectorAll<HTMLElement>(".pc-demo");
    const card = cards[Number(ev.key) - 1];
    if (card) {
      ev.preventDefault();
      seleccionarPc(card.dataset.pc ?? null);
    }
    return;
  }
  if (!pcSeleccionada) return;
  const demo = r.modo === "demo";

  if (ev.key === "Enter") {
    if (enControl) return; // deja que el botón enfocado reciba su propio Enter
    const btn = botonPcDe(demo ? "iniciar" : "iniciar-real", pcSeleccionada);
    if (btn) {
      ev.preventDefault();
      btn.click();
    }
    return;
  }
  if (ev.key === "f" || ev.key === "F") {
    const btn = botonPcDe(demo ? "finalizar" : "finalizar-real", pcSeleccionada);
    if (btn) {
      ev.preventDefault();
      btn.click();
    }
    return;
  }
  if (ev.key === "c" || ev.key === "C") {
    if (demo) return;
    const btn = botonPcDe("abrir-cuenta", pcSeleccionada);
    if (btn) {
      ev.preventDefault();
      btn.click();
    }
  }
});

suscribir(refrescar);
suscribirReal(refrescar);

// Cambios de tema: el CSS se aplica solo (data-tema); aquí solo se repinta la
// cabecera para refrescar la pill del tema (y en "Sistema" el efectivo).
suscribirTema(() => refrescar());

// Primera pintura (la app queda lista DEBAJO del splash; no se bloquea).
refrescar();

// Pantalla de carga inicial: ligera, con CSS. La "carga real" consulta la
// tarifa a Rust (Tauri) y la configuración guardada del panel.
crearSplash({
  alCargar: async () => {
    await tarifaDelBackend();
    await cargarConfig();
    refrescar();
  },
  alListo: () => {
    document.body.dataset.cargado = "1";
  },
});

// Cronómetro y reloj de cabecera: una vez por segundo, actualiza solo textos.
window.setInterval(() => {
  vistaMontada?.tick(vistaRaiz);
  const reloj = document.getElementById("reloj-cab");
  if (reloj) reloj.textContent = horaTexto();
}, 1000);

// Guardar la foto de la demo al cerrar (localStorage: no es la base real).
window.addEventListener("beforeunload", guardarDemo);

// Utilidades expuestas para pruebas manuales desde la consola del WebView.
(window as unknown as Record<string, unknown>).__cyberDemo = {
  iniciarPC,
  finalizarPC,
  ahoraSim,
  calcular,
  toast,
};
