// Tema de la interfaz (fase 7): Claro / Oscuro / Sistema.
//
// Reglas:
// - El tema vive en `localStorage` con clave propia (`nice-panel-tema`), aparte
//   del modo real/demo. La config del panel en Rust (ConfigPanel) no guarda
//   tema, así que no se toca Rust ni `panel_guardar_config`.
// - `document.documentElement.dataset.tema` = "claro" | "oscuro" (tema
//   efectivo). En "sistema" se escucha `prefers-color-scheme` y se recalcula.
// - Se aplica lo antes posible: `aplicarTemaGuardado()` se llama al inicio de
//   main.ts, antes de pintar el shell, para que el splash no salga en blanco.
// - `color-scheme` en <html> hace que los controles nativos (inputs, scroll)
//   sigan el tema oscuro.

export type Tema = "claro" | "oscuro" | "sistema";
export type TemaEfectivo = "claro" | "oscuro";

export const CLAVE_TEMA = "nice-panel-tema";

const MQ_OSCURO = "(prefers-color-scheme: dark)";

let actual: Tema = "claro";
let inicializado = false;
let mq: MediaQueryList | null = null;
const oyentes = new Set<(t: Tema) => void>();

function esTema(v: unknown): v is Tema {
  return v === "claro" || v === "oscuro" || v === "sistema";
}

/** Lee la preferencia guardada; si no hay o está corrupta, usa "claro". */
function leerGuardado(): Tema {
  try {
    const raw = localStorage.getItem(CLAVE_TEMA);
    return esTema(raw) ? raw : "claro";
  } catch {
    return "claro";
  }
}

function guardar(t: Tema) {
  try {
    localStorage.setItem(CLAVE_TEMA, t);
  } catch {
    /* sin localStorage: el tema queda solo en memoria */
  }
}

function sistemaOscuro(): boolean {
  try {
    return typeof window.matchMedia === "function" && window.matchMedia(MQ_OSCURO).matches;
  } catch {
    return false;
  }
}

/** Tema efectivo que corresponde a una preferencia (resuelve "sistema"). */
export function temaEfectivo(t: Tema = actual): TemaEfectivo {
  if (t === "sistema") return sistemaOscuro() ? "oscuro" : "claro";
  return t;
}

function aplicarAlDocumento(t: Tema) {
  const efectivo = temaEfectivo(t);
  const raiz = document.documentElement;
  raiz.dataset.tema = efectivo;
  raiz.style.colorScheme = efectivo;
  raiz.dataset.temaPreferido = t;
}

function notificar() {
  for (const f of oyentes) f(actual);
}

/** Aplica el tema guardado y engancha el listener del sistema. Idempotente. */
export function aplicarTemaGuardado(): Tema {
  actual = leerGuardado();
  aplicarAlDocumento(actual);
  if (!inicializado) {
    inicializado = true;
    try {
      if (typeof window.matchMedia === "function") {
        mq = window.matchMedia(MQ_OSCURO);
        const alCambiar = () => {
          if (actual === "sistema") {
            aplicarAlDocumento(actual);
            notificar();
          }
        };
        if (typeof mq.addEventListener === "function") mq.addEventListener("change", alCambiar);
        else if (typeof mq.addListener === "function") mq.addListener(alCambiar);
      }
    } catch {
      /* sin matchMedia: "sistema" cae en claro */
    }
  }
  return actual;
}

/** Preferencia actual (claro | oscuro | sistema). */
export function getTema(): Tema {
  return actual;
}

/** Cambia la preferencia, la persiste y la aplica al instante. */
export function setTema(t: Tema) {
  if (!esTema(t)) return;
  actual = t;
  guardar(t);
  aplicarAlDocumento(t);
  notificar();
}

/** Suscripción a cambios de tema. Devuelve la función para desuscribirse. */
export function suscribirTema(f: (t: Tema) => void): () => void {
  oyentes.add(f);
  return () => oyentes.delete(f);
}

/** Texto legible para la cabecera (incluye el efectivo si es "sistema"). */
export function etiquetaTema(t: Tema = actual): string {
  if (t === "sistema") return `Sistema · ${temaEfectivo(t)}`;
  return t === "oscuro" ? "Oscuro" : "Claro";
}
