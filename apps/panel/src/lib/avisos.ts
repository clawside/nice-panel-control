// Utilidades pequeñas de DOM/avisos compartidas por las vistas.

import { icono } from "./iconos";

/** Escapa texto para insertarlo con innerHTML sin riesgo de inyección. */
export function escapar(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

/** Aviso efímero abajo a la derecha (sin animaciones). */
export function toast(mensaje: string, tipo: "ok" | "info" = "ok") {
  let zona = document.querySelector<HTMLElement>(".toast-zona");
  if (!zona) {
    zona = document.createElement("div");
    zona.className = "toast-zona";
    document.body.appendChild(zona);
  }
  const el = document.createElement("div");
  el.className = `toast ${tipo}`;
  el.setAttribute("role", "status");
  el.innerHTML = `${icono(tipo === "ok" ? "check" : "info", 14)}<span>${escapar(mensaje)}</span>`;
  zona.appendChild(el);
  window.setTimeout(() => el.remove(), 3600);
}
