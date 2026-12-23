// Vista "Configuración": tarifa y tolerancia editables solo en la demo.
// En la fase 2 estos valores vivirán en la SQLite del servidor y esta vista
// los pedirá por la red; aquí se aplican en memoria para probar la fórmula.
//
// Organizada por categorías: Tarifa · Simulación · Apariencia · Datos demo.

import type { EstadoApp } from "../lib/estado";
import { actualizar, reiniciarDemo } from "../lib/estado";
import { calcular, formatearBs } from "../lib/tarifa";
import { icono } from "../lib/iconos";
import { htmlSeccionTema } from "../lib/seccion-tema";
import { setTema, type Tema } from "../lib/tema";
import type { VistaPanel } from "./panel";

const EJEMPLOS = [0, 15, 20, 21, 35, 36, 50, 51, 65, 66];

export function crearVistaConfig(estado: EstadoApp): VistaPanel {
  let limpiar: (() => void) | null = null;

  function html(): string {
    const t = estado.tarifa;
    const filas = EJEMPLOS.map((m) => {
      const c = calcular(t, true, m);
      return `<tr><td class="num">${m} min</td><td class="num der">${c.bloques}</td><td class="num der"><b>${formatearBs(c.importe_ves)}</b></td></tr>`;
    }).join("");

    return `
      <div class="banner-demo" role="note">${icono("alerta", 15)}<span><b>Configuración de demo:</b> los cambios aplican solo a este prototipo y no se guardan en ningún servidor.</span></div>

      <nav class="cat-nav" aria-label="Categorías de configuración">
        <button class="cat-btn activo" type="button" data-cat-ir="cat-tarifa">${icono("dinero", 14)} Tarifa</button>
        <button class="cat-btn" type="button" data-cat-ir="cat-simulacion">${icono("rayo", 14)} Simulación</button>
        <button class="cat-btn" type="button" data-cat-ir="cat-apariencia">${icono("monitor", 14)} Apariencia</button>
        <button class="cat-btn" type="button" data-cat-ir="cat-demo">${icono("ajustes", 14)} Datos demo</button>
      </nav>

      <div class="cat-secciones">
        <div class="cat-seccion" id="cat-tarifa">
          <section class="panel">
            <h2>${icono("dinero", 16)} Tarifa por bloque</h2>
            <p class="desc">Precio en bolívares por cada bloque de tiempo. Los importes se guardan como enteros, nunca como decimales.</p>
            <div class="form-grid">
              <div class="campo">
                <label for="c-precio">Precio por bloque (Bs.)</label>
                <input id="c-precio" type="number" min="0" step="1" value="${t.precio_bloque_ves}" data-campo="precio_bloque_ves" />
                <div class="ayuda">Valor por defecto: 250 Bs.</div>
              </div>
              <div class="campo">
                <label for="c-bloque">Minutos por bloque</label>
                <input id="c-bloque" type="number" min="1" step="1" value="${t.minutos_bloque}" data-campo="minutos_bloque" />
                <div class="ayuda">Duración base del bloque: 15 min.</div>
              </div>
              <div class="campo">
                <label for="c-tol">Tolerancia (min)</label>
                <input id="c-tol" type="number" min="0" step="1" value="${t.tolerancia_min}" data-campo="tolerancia_min" />
                <div class="ayuda">Minutos extra antes de cobrar otro bloque: 5 min.</div>
              </div>
              <div class="campo">
                <label for="c-min">Mínimo por sesión (Bs.)</label>
                <input id="c-min" type="number" min="0" step="1" value="${t.minimo_ves}" data-campo="minimo_ves" />
                <div class="ayuda">Se cobra al iniciar una sesión: 250 Bs.</div>
              </div>
            </div>
            <div class="previa">
              <span>${icono("reloj", 14)} Bloque ${t.minutos_bloque} min + ${t.tolerancia_min} de tolerancia por bloque</span>
              <span>${icono("dinero", 14)} 20 min = <b>${formatearBs(calcular(t, true, 20).importe_ves)}</b></span>
              <span>21 min = <b>${formatearBs(calcular(t, true, 21).importe_ves)}</b></span>
              <span>50 min = <b>${formatearBs(calcular(t, true, 50).importe_ves)}</b></span>
              <span>65 min = <b>${formatearBs(calcular(t, true, 65).importe_ves)}</b></span>
            </div>
            <div class="fila-botones">
              <button class="btn btn-primario chico" data-accion="aplicar">${icono("check", 13)} Aplicar tarifa</button>
              <button class="btn btn-secundario chico" data-accion="restaurar">${icono("refrescar", 13)} Restaurar valores (250 / 15 / 5)</button>
            </div>
          </section>
        </div>

        <div class="cat-seccion" id="cat-simulacion">
          <section class="panel">
            <h2>${icono("rayo", 16)} Simulación de la fórmula</h2>
            <p class="desc">Misma función que corre en Rust (<code>ciber-tarifa</code>) con la tarifa de arriba.</p>
            <table class="tabla-mini" aria-label="Ejemplos de tarifa">
              <thead><tr><th>Duración</th><th class="der">Bloques</th><th class="der">Importe</th></tr></thead>
              <tbody>${filas}</tbody>
            </table>
          </section>
        </div>

        <div class="cat-seccion" id="cat-apariencia">${htmlSeccionTema("tema-demo")}</div>

        <div class="cat-seccion" id="cat-demo">
          <section class="panel">
            <h2>${icono("ajustes", 16)} Datos de la demo</h2>
            <p class="desc">Reinicia las 4 PC, el historial y la tarifa a los valores iniciales. No afecta a ningún dato real.</p>
            <div class="fila-botones" style="margin-top:0">
              <button class="btn btn-peligro chico" data-accion="reiniciar">${icono("refrescar", 13)} Reiniciar datos de demo</button>
            </div>
          </section>
        </div>
      </div>`;
  }

  function leerCampos(raiz: HTMLElement) {
    const val = (campo: string, def: number) => {
      const el = raiz.querySelector<HTMLInputElement>(`[data-campo="${campo}"]`);
      if (!el) return def;
      const n = Math.trunc(Number(el.value));
      return Number.isFinite(n) && n >= 0 ? n : def;
    };
    return {
      precio_bloque_ves: val("precio_bloque_ves", estado.tarifa.precio_bloque_ves),
      minutos_bloque: Math.max(1, val("minutos_bloque", estado.tarifa.minutos_bloque)),
      tolerancia_min: val("tolerancia_min", estado.tarifa.tolerancia_min),
      minimo_ves: val("minimo_ves", estado.tarifa.minimo_ves),
    };
  }

  function montar(raiz: HTMLElement) {
    const alCambioTema = (ev: Event) => {
      const el = ev.target as HTMLElement | null;
      if (!el || !(el instanceof HTMLInputElement) || !el.dataset.temaOpcion) return;
      setTema(el.dataset.temaOpcion as Tema);
    };
    raiz.addEventListener("change", alCambioTema);
    const alClic = (ev: Event) => {
      const cat = (ev.target as HTMLElement).closest("[data-cat-ir]") as HTMLElement | null;
      if (cat) {
        const destino = raiz.querySelector<HTMLElement>(`#${cat.dataset.catIr}`);
        raiz.querySelectorAll<HTMLElement>(".cat-btn").forEach((b) => b.classList.toggle("activo", b === cat));
        destino?.scrollIntoView({ block: "start" });
        return;
      }
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (!el) return;
      if (el.dataset.accion === "aplicar") {
        const nueva = leerCampos(raiz);
        actualizar((e) => { e.tarifa = nueva; });
      } else if (el.dataset.accion === "restaurar") {
        actualizar((e) => {
          e.tarifa = { precio_bloque_ves: 250, minutos_bloque: 15, tolerancia_min: 5, minimo_ves: 250 };
        });
      } else if (el.dataset.accion === "reiniciar") {
        reiniciarDemo();
      }
    };
    raiz.addEventListener("click", alClic);
    limpiar = () => {
      raiz.removeEventListener("click", alClic);
      raiz.removeEventListener("change", alCambioTema);
    };
  }

  function desmontar() {
    limpiar?.();
    limpiar = null;
  }

  return { html, montar, tick: () => {}, desmontar };
}
