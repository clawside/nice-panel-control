import "./estilos/base.css";
import "./estilos/app.css";
import "./estilos/splash.css";

// Tema (claro/oscuro/sistema) lo antes posible: antes de pintar el shell y el
// splash, para que no haya destello blanco al arrancar en modo oscuro.
import { aplicarTemaGuardado, suscribirTema, getTema, etiquetaTema } from "./lib/tema";
aplicarTemaGuardado();
import { ahoraSim, finalizarPC, getEstado, iniciarPC, navegar, suscribir, guardarDemo } from "./lib/estado";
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
// Shell: barra lateral fija + cabecera + vista activa.
//
// Dos modos EXCLUYENTES:
//   - REAL (por defecto): datos del servidor LAN vía Rust (TLS con huella).
//   - DEMO: prototipo simulado local, etiquetado, sin servidor.
// Nunca se mezclan: `modo` decide qué estado y qué vistas se pintan.
// ---------------------------------------------------------------------------

const app = document.getElementById("app")!;

document.title = "Nice Panel Control · Nice Photo Store";

app.innerHTML = `
  <div class="app-shell">
    <aside class="barra" aria-label="Navegación principal">
      <div class="marca">
        <span class="marca-icono" aria-hidden="true">${cargarLogo()}</span>
        <span class="marca-texto"><strong>${MARCA_APP}</strong><span>Nice Photo Store</span></span>
      </div>
      <nav class="nav" id="nav"></nav>
      <div class="pie-barra" id="pie-barra"></div>
    </aside>
    <main class="contenido">
      <header class="cabecera" id="cabecera"></header>
      <div id="vista"></div>
      <footer class="pie" id="pie"></footer>
    </main>
  </div>
`;

const nav = document.getElementById("nav")!;
const pieBarra = document.getElementById("pie-barra")!;
const cabecera = document.getElementById("cabecera")!;
const vistaRaiz = document.getElementById("vista")!;
const pie = document.getElementById("pie")!;

type VistaActiva = VistaPanel | VistaReal;

let vistaMontada: VistaActiva | null = null;
let vistaMontadaModo: string | null = null;
let vistaMontadaNav: string | null = null;
let huellaVista = "";

/** Confirmación de finalización en el modo real (id de la PC). */
let confirmandoReal: string | null = null;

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
  nav.innerHTML = items
    .map(
      (it) => `
      <button class="nav-item ${actual === it.id ? "activo" : ""}" data-nav="${it.id}" ${actual === it.id ? 'aria-current="page"' : ""}>
        <span class="ico">${icono(it.ico, 17)}</span>${it.texto}
        ${it.cuenta ? `<span class="cuenta">${it.cuenta}</span>` : ""}
      </button>`,
    )
    .join("");
}

function pintarPieBarra() {
  const r = getReal();
  if (r.modo === "demo") {
    pieBarra.innerHTML = `
      <span class="demo-tag">${icono("alerta", 11)} Modo demo</span>
      <span>Datos simulados · sin servidor</span>
      <button class="btn btn-ghost chico" data-accion-global="ir-real" style="margin-top:6px">${icono("plug", 12)} Volver a modo real</button>`;
  } else {
    const conectado = r.token != null && r.estado != null;
    const sinRed = r.errorRed != null;
    pieBarra.innerHTML = `
      <span class="demo-tag ${conectado ? "ok" : sinRed ? "err" : ""}">${icono(conectado ? "wifi" : sinRed ? "wifi-off" : "info", 11)} ${conectado ? "Servidor LAN" : sinRed ? "Sin conexión" : "Modo real"}</span>
      <span>${conectado ? escapar(r.cfg.servidor || "") : "Configura el servidor en el Panel"}</span>
      ${
        r.token
          ? `<button class="btn btn-ghost chico" data-accion-global="salir" style="margin-top:6px">${icono("candado", 12)} Cerrar sesión</button>`
          : `<button class="btn btn-ghost chico" data-accion-global="ir-demo" style="margin-top:6px">${icono("alerta", 12)} Usar modo demo</button>`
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
      <span class="pill">${icono("alerta", 13)} Servidor <b>· demo sin conexión</b></span>
      <span class="pill pill-demo">${icono("alerta", 13)} Datos simulados</span>`;
  } else if (r.errorRed) {
    pills = `
      <span class="pill pill-demo">${icono("wifi-off", 13)} Sin conexión <b>· ${escapar(r.errorRed.slice(0, 40))}</b></span>`;
  } else if (r.token && r.estado) {
    const seg = r.ultimoSondeo != null ? Math.max(0, Math.floor((Date.now() - r.ultimoSondeo) / 1000)) : null;
    pills = `
      <span class="pill">${icono("wifi", 13)} Servidor <b>· ${escapar(r.cfg.servidor)}</b></span>
      <span class="pill">${icono("usuarios", 13)} ${escapar(r.cfg.usuario)} <b>· ${escapar(r.rol ?? "")}</b></span>
      ${seg != null ? `<span class="pill">${icono("reloj", 13)} hace <b>${seg} s</b></span>` : ""}`;
  } else {
    pills = `
      <span class="pill">${icono("wifi", 13)} Servidor <b>· sin sesión</b></span>`;
  }
  // Pill informativa del tema activo (claro / oscuro / sistema).
  const temaPill = `<span class="pill pill-tema" title="Tema de la interfaz (se cambia en Configuración)">${icono("monitor", 13)} ${escapar(etiquetaTema(getTema()))}</span>`;
  cabecera.innerHTML = `
    <div>
      <h1>${t.titulo}</h1>
      <p>${t.sub}</p>
    </div>
    <div class="cabecera-der">${pills}${temaPill}</div>`;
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
  if (r.modo === "demo") {
    const total = d.historial.reduce((a, s) => a + s.importe_ves, 0);
    pie.innerHTML = `<span>Nice Panel Control · modo demo (datos simulados) · v0.1.0</span><span>Historial: ${d.historial.length} sesiones · ${formatearBs(total)} (simulado)</span>`;
  } else {
    const h = r.historial;
    const total = h.reduce((a, s) => a + s.importe_ves, 0);
    pie.innerHTML = `<span>Nice Panel Control · v0.1.0 · servidor LAN</span><span>${r.token ? `Historial: ${h.length} sesiones · ${formatearBs(total)}` : "Sin sesión de administrador"}</span>`;
  }
}

function refrescar() {
  const r = getReal();
  const d = getEstado();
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

// Cronómetro: una vez por segundo, actualiza solo textos de tiempo/monto.
window.setInterval(() => {
  vistaMontada?.tick(vistaRaiz);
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
