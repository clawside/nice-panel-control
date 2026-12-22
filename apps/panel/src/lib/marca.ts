// Marca provisional de Nice Panel Control (Nice Photo Store).
//
// El SVG vive en `src/assets/marca-provisional.svg` y se importa con `?raw`.
// Sustituir el archivo por el logo oficial no requiere tocar código.
//
// Este módulo centraliza el acceso para que el splash y la barra lateral usen
// exactamente el mismo recurso, y para marcar claramente que es provisional.
// No afirma ser el logo oficial.

import logoSvg from "../assets/marca-provisional.svg?raw";

/** Devuelve el SVG de la marca provisional (string listo para innerHTML). */
export function cargarLogo(): string {
  return logoSvg;
}

/** Nombre visible de la aplicación. */
export const MARCA_APP = "Nice Panel Control";
export const MARCA_TIENDA = "Nice Photo Store";
