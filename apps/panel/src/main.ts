import "./estilos/base.css";
import "./estilos/app.css";
import "./estilos/splash.css";

import { ahoraSim, finalizarPC, getEstado, iniciarPC, navegar, suscribir, guardarDemo } from "./lib/estado";
import { calcular, formatearBs } from "./lib/tarifa";
import { icono } from "./lib/iconos";
import { toast } from "./lib/avisos";
import { crearVistaPanel } from "./vistas/panel";
import { crearVistaHistorial } from "./vistas/historial";
import { crearVistaConfig } from "./vistas/config";
import { crearSplash } from "./splash";
import { tarifaDelBackend } from "./lib/tauri";
import { cargarLogo, MARCA_APP } from "./lib/marca";
import type { VistaPanel } from "./vistas/panel";
import type { EstadoApp } from "./lib/estado";

// ---------------------------------------------------------------------------
// Shell: barra lateral fija + cabecera + vista activa.
// La vista se repinta solo cuando cambia algo relevante. El cronómetro corre
// cada segundo y actualiza únicamente los textos de tiempo/monto.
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
      <div class="pie-barra">
        <span class="demo-tag">${icono("alerta", 11)} Prototipo · fase 1</span>
        <span>Datos simulados · sin servidor</span>
      </div>
    </aside>
    <main class="contenido">
      <header class="cabecera" id="cabecera"></header>
      <div id="vista"></div>
      <footer class="pie" id="pie"></footer>
    </main>
  </div>
`;

const nav = document.getElementById("nav")!;
const cabecera = document.getElementById("cabecera")!;
const vistaRaiz = document.getElementById("vista")!;
const pie = document.getElementById("pie")!;

let vistaMontada: VistaPanel | null = null;
let vistaActual: EstadoApp["navegacion"] | null = null;
let huellaVista = "";

function huella(e: EstadoApp): string {
  return JSON.stringify({ nav: e.navegacion, pcs: e.pcs, hist: e.historial, tar: e.tarifa, desf: e.desfaseSimMs, conf: e.confirmando });
}

function pintarNav(e: EstadoApp) {
  const items: Array<{ id: EstadoApp["navegacion"]; texto: string; ico: Parameters<typeof icono>[0]; cuenta?: number }> = [
    { id: "panel", texto: "Panel", ico: "monitor" },
    { id: "historial", texto: "Historial", ico: "historial", cuenta: e.historial.length || undefined },
    { id: "config", texto: "Configuración", ico: "ajustes" },
  ];
  nav.innerHTML = items
    .map(
      (it) => `
      <button class="nav-item ${e.navegacion === it.id ? "activo" : ""}" data-nav="${it.id}" ${e.navegacion === it.id ? 'aria-current="page"' : ""}>
        <span class="ico">${icono(it.ico, 17)}</span>${it.texto}
        ${it.cuenta ? `<span class="cuenta">${it.cuenta}</span>` : ""}
      </button>`,
    )
    .join("");
}

function pintarCabecera(e: EstadoApp) {
  const datos: Record<EstadoApp["navegacion"], { titulo: string; sub: string }> = {
    panel: { titulo: "Panel", sub: "Estado de las 4 computadoras y cobro estimado por sesión" },
    historial: { titulo: "Historial", sub: "Sesiones finalizadas en la demo y su importe" },
    config: { titulo: "Configuración", sub: "Tarifa, tolerancia y datos de la simulación" },
  };
  const d = datos[e.navegacion];
  cabecera.innerHTML = `
    <div>
      <h1>${d.titulo}</h1>
      <p>${d.sub}</p>
    </div>
    <div class="cabecera-der">
      <span class="pill" title="En la fase 2 este indicador mostrará la conexión real al servidor">${icono("wifi", 13)} Servidor <b>· demo sin conexión</b></span>
      <span class="pill pill-demo">${icono("alerta", 13)} Datos simulados</span>
    </div>`;
}

function crearVista(e: EstadoApp): VistaPanel {
  if (e.navegacion === "historial") return crearVistaHistorial(e);
  if (e.navegacion === "config") return crearVistaConfig(e);
  return crearVistaPanel(e);
}

function pintarVista(e: EstadoApp) {
  vistaMontada?.desmontar();
  vistaMontada = crearVista(e);
  vistaRaiz.innerHTML = vistaMontada.html();
  vistaMontada.montar(vistaRaiz);
  vistaActual = e.navegacion;
  huellaVista = huella(e);
}

function pintarPie(e: EstadoApp) {
  const total = e.historial.reduce((a, s) => a + s.importe_ves, 0);
  pie.innerHTML = `<span>Nice Panel Control · prototipo visual fase 1 · v0.1.0</span><span>Historial: ${e.historial.length} sesiones · ${formatearBs(total)} (simulado)</span>`;
}

function refrescar() {
  const e = getEstado();
  pintarNav(e);
  pintarCabecera(e);
  if (e.navegacion !== vistaActual) {
    pintarVista(e);
  } else if (huella(e) !== huellaVista) {
    // Cambios de estado: reconstruir vista. Si el foco estaba en un campo de
    // Configuración, se conserva por `data-campo`.
    const foco = (document.activeElement as HTMLElement | null)?.dataset?.campo ?? null;
    pintarVista(e);
    if (foco) {
      const el = vistaRaiz.querySelector<HTMLInputElement>(`[data-campo="${foco}"]`);
      el?.focus();
    }
  }
  pintarPie(e);
}

nav.addEventListener("click", (ev) => {
  const el = (ev.target as HTMLElement).closest("[data-nav]") as HTMLElement | null;
  if (el) navegar(el.dataset.nav as EstadoApp["navegacion"]);
});

suscribir(refrescar);

// Primera pintura (la app queda lista DEBAJO del splash; no se bloquea).
refrescar();

// Pantalla de carga inicial: ligera, con CSS. La "carga real" consulta la
// tarifa a Rust (Tauri) y, en fase 1, no hay servidor LAN al que conectarse.
// Si algo falla, el splash muestra el error con Reintentar / modo local.
crearSplash({
  alCargar: async () => {
    await tarifaDelBackend();
    refrescar();
  },
  alListo: () => {
    // La app ya estaba montada; solo se deja notar que el arranque terminó.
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
