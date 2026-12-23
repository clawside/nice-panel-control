// Splash / pantalla de carga inicial de Nice Panel Control.
//
// Reglas:
// - NO bloquea el arranque: la carga real corre en paralelo; el splash se
//   oculta en cuanto termina. Si la animación (video) sigue, se corta.
// - Video local opcional (intro de 4 s, silenciado, sin internet). Si falla o
//   no puede reproducirse, queda el SVG animado con CSS como respaldo.
// - En FASE 1 NO existe servidor: los estados son honestos ("Preparando panel
//   (modo demo, sin servidor)"), nunca anuncian una conexión real.

import { cargarLogo, MARCA_APP, MARCA_TIENDA } from "./lib/marca";
import introSrc from "./assets/intro-marca-4s.mp4";

export type EstadoSplash = "iniciando" | "preparando" | "listo" | "error";

export interface SplashOpciones {
  /** Ejecuta la carga real. Si rechaza, el splash muestra el error. */
  alCargar: () => Promise<void>;
  /** Se llama cuando la carga terminó bien y el splash ya se ocultó. */
  alListo: () => void;
}

const TEXTOS: Record<EstadoSplash, string> = {
  iniciando: "Iniciando aplicación",
  // Fase 1: no hay servidor. No decimos "Conectando al servidor" para no
  // simular una conexión que no existe.
  preparando: "Preparando panel (modo demo, sin servidor)",
  listo: "Listo · modo demo",
  error: "No se pudo iniciar",
};

const ANCHO: Record<EstadoSplash, string> = {
  iniciando: "20%",
  preparando: "66%",
  listo: "100%",
  error: "100%",
};

const DURACION_INTRO_MS = 4000;

// Retardo SOLO para QA visual manual: ?qa_splash=ms en la URL o
// window.__NICE_QA_SPLASH_MS. En uso normal es 0 y nunca bloquea el arranque.
function retardoQa(): number {
  try {
    const q = new URLSearchParams(window.location.search).get("qa_splash");
    if (q) return Math.max(0, Math.min(10000, Number(q) || 0));
    const w = (window as unknown as { __NICE_QA_SPLASH_MS?: number }).__NICE_QA_SPLASH_MS;
    return typeof w === "number" && Number.isFinite(w) ? Math.max(0, Math.min(10000, w)) : 0;
  } catch {
    return 0;
  }
}

/** Pide al backend (si está) el retardo de QA por variable de entorno. */
async function retardoQaBackend(): Promise<number> {
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const n = await invoke<number>("qa_splash_ms");
    return typeof n === "number" && Number.isFinite(n) ? Math.max(0, Math.min(10000, n)) : 0;
  } catch {
    return 0;
  }
}

export function crearSplash(opts: SplashOpciones): void {
  const raiz = document.createElement("div");
  raiz.className = "splash";
  raiz.id = "splash";
  raiz.setAttribute("role", "status");
  raiz.setAttribute("aria-live", "polite");
  raiz.innerHTML = `
    <div class="splash-rejilla" aria-hidden="true"></div>
    <div class="splash-tarjeta">
      <div class="splash-pantalla" id="splash-pantalla">
        <div class="splash-logo" id="splash-logo" aria-hidden="true">${cargarLogo()}</div>
        <video class="splash-video" id="splash-video" muted playsinline preload="auto" aria-hidden="true" tabindex="-1">
          <source src="${introSrc}" type="video/mp4" />
        </video>
      </div>
      <div class="splash-marca">${MARCA_APP}</div>
      <div class="splash-sub">${MARCA_TIENDA.toUpperCase()}</div>
      <div class="splash-tienda">Control de computadoras y cobro por sesión</div>

      <div class="splash-progreso" aria-hidden="true"><div class="splash-progreso-barra" id="splash-barra"></div></div>
      <div class="splash-estado" id="splash-estado">
        <span class="splash-estado-msg" id="splash-msg">Iniciando aplicación</span>
        <span id="splash-pct">20%</span>
      </div>

      <div class="splash-error" id="splash-error" role="alert"></div>
      <div class="splash-acciones" id="splash-acciones">
        <button class="btn btn-primario chico" id="splash-reintentar">Reintentar</button>
        <button class="btn btn-secundario chico" id="splash-local">Continuar en modo local</button>
      </div>
      <div class="splash-nota">100% local · sin Internet · v0.1.0</div>
    </div>`;
  document.body.appendChild(raiz);

  const barra = raiz.querySelector<HTMLElement>("#splash-barra")!;
  const estadoEl = raiz.querySelector<HTMLElement>("#splash-estado")!;
  const msgEl = raiz.querySelector<HTMLElement>("#splash-msg")!;
  const pctEl = raiz.querySelector<HTMLElement>("#splash-pct")!;
  const errorEl = raiz.querySelector<HTMLElement>("#splash-error")!;
  const acciones = raiz.querySelector<HTMLElement>("#splash-acciones")!;
  const pantalla = raiz.querySelector<HTMLElement>("#splash-pantalla")!;
  const video = raiz.querySelector<HTMLVideoElement>("#splash-video")!;

  // --- Video opcional: 4 s, silenciado. Si falla, el SVG (CSS) queda visible.
  let videoVisible = false;
  const mostrarVideo = () => {
    videoVisible = true;
    pantalla.classList.add("con-video");
  };
  const quitarVideo = () => {
    videoVisible = false;
    pantalla.classList.remove("con-video");
    try {
      video.pause();
    } catch {
      /* noop */
    }
  };
  const puedeVideo =
    typeof video.play === "function" &&
    typeof video.canPlayType === "function" &&
    video.canPlayType('video/mp4; codecs="avc1.42E01E"') !== "";

  if (puedeVideo) {
    video.addEventListener("playing", mostrarVideo, { once: true });
    video.addEventListener("error", () => quitarVideo(), { once: true });
    video.muted = true;
    video.volume = 0;
    try {
      video.currentTime = 0;
      const p = video.play();
      if (p && typeof p.catch === "function") p.catch(() => quitarVideo());
    } catch {
      quitarVideo();
    }
  } else {
    quitarVideo();
  }

  function pintar(estado: EstadoSplash) {
    estadoEl.classList.remove("estado-listo", "estado-error");
    if (estado === "listo") estadoEl.classList.add("estado-listo");
    if (estado === "error") estadoEl.classList.add("estado-error");
    msgEl.textContent = TEXTOS[estado];
    barra.style.width = ANCHO[estado];
    pctEl.textContent = estado === "listo" ? "100%" : estado === "iniciando" ? "20%" : estado === "preparando" ? "66%" : "—";
  }

  function mostrarError(mensaje: string) {
    pintar("error");
    errorEl.innerHTML = `<b>No se pudo iniciar el panel</b>${mensaje}`;
    errorEl.classList.add("visible");
    acciones.classList.add("visible");
  }

  function ocultar() {
    quitarVideo();
    raiz.classList.add("saliendo");
    window.setTimeout(() => raiz.remove(), 320);
  }

  let ocultado = false;
  function terminar() {
    if (ocultado) return;
    ocultado = true;
    ocultar();
    window.setTimeout(() => opts.alListo(), 300);
  }

  async function ejecutar() {
    ocultado = false;
    errorEl.classList.remove("visible");
    acciones.classList.remove("visible");
    pintar("iniciando");
    try {
      // 1) Carga real (tarifa desde Rust, estado de la demo).
      await opts.alCargar();
      // 2) Fase 1: no hay servidor LAN. Estado honesto de "preparando".
      pintar("preparando");
      pintar("listo");
      // 3) Pausa mínima para que "Listo" se lea; no espera al video.
      const qa = Math.max(retardoQa(), await retardoQaBackend());
      window.setTimeout(terminar, 260 + qa);
    } catch (e) {
      const detalle = e instanceof Error ? e.message : String(e);
      mostrarError(`<span style="display:block;margin-top:4px;color:var(--error-detalle)">Detalle: ${detalle}</span>`);
    }
  }

  // Tope duro del video: si no emite "playing" ni "error", a los 4 s se
  // descarta y queda el SVG. Nunca bloquea el arranque.
  window.setTimeout(() => {
    if (!videoVisible) quitarVideo();
  }, DURACION_INTRO_MS + 600);

  raiz.querySelector<HTMLButtonElement>("#splash-reintentar")!.addEventListener("click", () => void ejecutar());
  raiz.querySelector<HTMLButtonElement>("#splash-local")!.addEventListener("click", terminar);

  void ejecutar();
}
