// Sección HTML del selector de tema (fase 7): Claro / Oscuro / Sistema.
// Se usa en Configuración (modo real y modo demo).
//
// El selector es un <input type="radio"> por opción, con delegación en el
// contenedor (`data-tema-opcion`). El estado inicial lo pinta quien llama.

import { etiquetaTema, getTema, type Tema } from "../lib/tema";
import { icono } from "./iconos";

const OPCIONES: Array<{ valor: Tema; texto: string; detalle: string }> = [
  { valor: "claro", texto: "Claro", detalle: "Fondo claro con acentos azul y naranja" },
  { valor: "oscuro", texto: "Oscuro", detalle: "Fondo carbón con tarjetas oscuras" },
  { valor: "sistema", texto: "Sistema", detalle: "Sigue la preferencia del sistema operativo" },
];

/** Devuelve el HTML de la tarjeta de tema; `opciones` = id de campo único. */
export function htmlSeccionTema(idBase = "tema"): string {
  const actual = getTema();
  const opciones = OPCIONES.map((o) => {
    const marcado = actual === o.valor;
    const id = `${idBase}-${o.valor}`;
    return `
      <label class="tema-opcion ${marcado ? "activa" : ""}" for="${id}">
        <input type="radio" id="${id}" name="${idBase}" value="${o.valor}" data-tema-opcion="${o.valor}" ${marcado ? "checked" : ""} />
        <span class="tema-punto tema-punto-${o.valor}" aria-hidden="true"></span>
        <span class="tema-texto"><b>${o.texto}</b><span>${o.detalle}</span></span>
      </label>`;
  }).join("");

  return `
    <section class="panel" aria-label="Tema de la interfaz">
      <h2>${icono("monitor", 16)} Tema de la interfaz</h2>
      <p class="desc">Aplica al instante y se recuerda en este equipo. Actualmente: <b>${etiquetaTema()}</b>.</p>
      <div class="tema-opciones" role="radiogroup" aria-label="Elige el tema">${opciones}</div>
      <p class="ayuda-tema">Si eliges <b>Sistema</b>, el tema cambia solo cuando el sistema operativo pasa entre claro y oscuro.</p>
    </section>`;
}
