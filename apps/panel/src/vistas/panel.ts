// Vista "Panel": cuadrícula de las 4 PC, resumen y acciones de demo.

import type { EstadoApp } from "../lib/estado";
import { actualizar, adelantarSim, ahoraSim, finalizarPC, iniciarPC, alternarConexion } from "../lib/estado";
import { calcularSegundos, formatearCronometro, formatearBs } from "../lib/tarifa";
import { icono } from "../lib/iconos";
import { toast } from "../lib/avisos";
import type { PC } from "../lib/tipos";

const ETIQUETA: Record<PC["estado"], string> = {
  disponible: "Disponible",
  en_uso: "En uso",
  desconectada: "Desconectada",
};
export interface VistaPanel {
  html(): string;
  montar(raiz: HTMLElement): void;
  /** Se llama cada segundo: actualiza solo los cronómetros y montos. */
  tick(raiz: HTMLElement): void;
  desmontar(): void;
}

function numeroCorto(nombre: string): string {
  const digitos = nombre.replace(/[^0-9]/g, "");
  return (digitos || nombre).slice(-2).padStart(2, "0");
}

export function crearVistaPanel(estado: EstadoApp): VistaPanel {
  const confirmando = estado.confirmando;
  let manejadores: Array<() => void> = [];

  function tarjeta(pc: PC, e: EstadoApp, indice: number): string {
    const activa = pc.estado === "en_uso" && pc.inicioSesion != null;
    const ms = activa ? Math.max(0, ahoraSim() - (pc.inicioSesion as number)) : 0;
    const segundos = Math.floor(ms / 1000);
    const minutos = Math.floor(ms / 60000);
    const c = activa ? calcularSegundos(e.tarifa, true, segundos) : { minutos: 0, bloques: 0, importe_ves: 0 };
    const bloqueActual = c.bloques;
    // Minuto límite del bloque actual: N*bloque + tolerancia (20, 35, 50…).
    const limiteBloque = bloqueActual * e.tarifa.minutos_bloque + e.tarifa.tolerancia_min;
    const segRestantes = activa ? Math.max(0, limiteBloque * 60 - Math.floor(ms / 1000)) : 0;

    const etiquetaBotonConexion =
      pc.estado === "desconectada" ? "Simular reconexión de la PC (demo)" : "Simular desconexión de la PC (demo)";

    const sub =
      pc.estado === "en_uso"
        ? `${minutos} min · bloque ${bloqueActual} · faltan ${formatearCronometro(segRestantes * 1000)} para el siguiente bloque`
        : pc.estado === "disponible"
          ? "Sin sesión · lista para usar"
          : "Sin señal de la PC (simulado)";

    return `
      <article class="pc-demo" data-pc="${pc.id}" data-estado="${pc.estado}" role="group" aria-label="Estación ${pc.nombre} · ${ETIQUETA[pc.estado]}">
        <span class="franja-estado" aria-hidden="true"></span>
        <div class="pc-top">
          <div class="estacion-monitor" aria-hidden="true">
            <div class="monitor-marco">
              <div class="monitor-pantalla">
                <span class="monitor-id">${numeroCorto(pc.nombre)}</span>
                <span class="monitor-lineas"><i></i><i></i><i></i></span>
              </div>
            </div>
            <div class="monitor-cuello"></div>
            <div class="monitor-base"></div>
          </div>
          <div class="pc-id">
            <span class="pc-nombre">${pc.nombre}<span class="pc-tecla" title="Tecla de acceso rápido: ${indice}">${indice}</span></span>
            <span class="pc-extra">CybeRetail W10 · Demo</span>
          </div>
          <span class="estado ${pc.estado}" role="status" aria-label="Estado: ${ETIQUETA[pc.estado]}">
            ${icono(pc.estado === "disponible" ? "check" : pc.estado === "en_uso" ? "reloj" : "wifi-off", 11)}<span>${ETIQUETA[pc.estado]}</span>
          </span>
        </div>

        <div class="pc-cuerpo">
          <div class="reloj-bloque">
            <div class="rotulo-tiempo">Tiempo de uso</div>
            <div class="reloj-cifra" data-reloj="${pc.id}" aria-live="off">${formatearCronometro(ms)}</div>
            <div class="reloj-sub" data-sub="${pc.id}">${icono(pc.estado === "disponible" ? "check" : pc.estado === "en_uso" ? "reloj" : "wifi-off", 13)}<span>${sub}</span></div>
          </div>
          <div class="monto-caja">
            <div class="rotulo">A cobrar en Saint</div>
            <div class="monto" data-monto="${pc.id}">${formatearBs(c.importe_ves)}</div>
          </div>
        </div>

        <div class="pc-meta">
          <span class="chip">${icono("dinero", 12)} ${formatearBs(e.tarifa.precio_bloque_ves)} / ${e.tarifa.minutos_bloque} min</span>
          <span class="chip">${icono("reloj", 12)} Tolerancia ${e.tarifa.tolerancia_min} min</span>
          ${pc.estado === "en_uso" ? `<span class="chip">${icono("rayo", 12)} ${c.bloques} ${c.bloques === 1 ? "bloque" : "bloques"}</span>` : ""}
        </div>

        <div class="pc-acciones">
          ${
            pc.estado === "disponible"
              ? `<button class="btn btn-primario btn-ancho" data-accion="iniciar" data-pc="${pc.id}">${icono("play", 14)} Iniciar sesión</button>`
              : ""
          }
          ${
            pc.estado === "en_uso"
              ? `<button class="btn btn-peligro btn-ancho" data-accion="finalizar" data-pc="${pc.id}">${icono("cuadrado", 14)} Finalizar</button>`
              : ""
          }
          ${
            pc.estado === "desconectada"
              ? `<button class="btn btn-primario btn-ancho" data-accion="reconectar" data-pc="${pc.id}">${icono("conectar", 14)} Reconectar</button>`
              : ""
          }
          ${
            pc.estado !== "en_uso"
              ? `<button class="btn btn-secundario" data-accion="desconectar" data-pc="${pc.id}" title="${etiquetaBotonConexion}">${icono(pc.estado === "desconectada" ? "conectar" : "plug", 14)}<span class="etiqueta-btn">${pc.estado === "desconectada" ? "Reconectar" : "Desconectar"}</span></button>`
              : ""
          }
        </div>
      </article>`;
  }

  function html(): string {
    const e = estado;
    const libres = e.pcs.filter((p) => p.estado === "disponible").length;
    const ocupadas = e.pcs.filter((p) => p.estado === "en_uso").length;
    const desconectadas = e.pcs.filter((p) => p.estado === "desconectada").length;
    const foco = ocupadas === 1;
    const totalEnCurso = e.pcs.reduce((acc, p) => {
      if (p.estado !== "en_uso" || p.inicioSesion == null) return acc;
      return acc + calcularSegundos(e.tarifa, true, Math.floor(Math.max(0, ahoraSim() - p.inicioSesion) / 1000)).importe_ves;
    }, 0);

    const modal =
      confirmando !== null
        ? (() => {
            const pc = e.pcs.find((p) => p.id === confirmando)!;
            const segundos = pc.inicioSesion != null ? Math.floor(Math.max(0, ahoraSim() - pc.inicioSesion) / 1000) : 0;
            const minutos = Math.floor(segundos / 60);
            const c = calcularSegundos(e.tarifa, true, segundos);
            return `
            <div class="modal-fondo" data-modal-fondo>
              <div class="modal" role="dialog" aria-modal="true" aria-labelledby="modal-titulo">
                <div class="modal-cab">
                  <span class="modal-icono">${icono("alerta", 18)}</span>
                  <div>
                    <h3 id="modal-titulo">¿Finalizar la sesión de ${pc.nombre}?</h3>
                    <p class="modal-desc">Se guardará el consumo para cobrarlo en Saint. En esta demo el cobro es simulado y no se puede deshacer.</p>
                  </div>
                </div>
                <div class="modal-resumen">
                  <span>Tiempo total</span><span class="der">${minutos} min</span>
                  <span>Bloques facturados</span><span class="der">${c.bloques}</span>
                  <span>Importe a cobrar</span><span class="der">${formatearBs(c.importe_ves)}</span>
                </div>
                <div class="modal-acciones">
                  <button class="btn btn-secundario" data-accion="modal-cancelar">Cancelar</button>
                  <button class="btn btn-peligro" data-accion="modal-confirmar" data-pc="${pc.id}">${icono("check", 14)} Finalizar y cobrar</button>
                </div>
              </div>
            </div>`;
          })()
        : "";

    return `
      <div class="banner-demo" role="note">
        ${icono("alerta", 15)}
        <span><b>Modo demo:</b> los datos son simulados y se guardan solo en este equipo. No hay conexión real al servidor LAN ni a las PC.</span>
        <button class="btn btn-ghost chico" data-accion="admite-demo" style="margin-left:auto">${icono("rayo", 13)} Adelantar 5 min</button>
      </div>

      <section class="resumen" aria-label="Resumen de las computadoras">
        <div class="tarjeta-resumen">
          <span class="icono-caja verde">${icono("check", 16)}</span>
          <div class="cuerpo"><div class="rotulo">Disponibles</div><div class="valor">${libres} de ${e.pcs.length}</div><div class="detalle">Listas para iniciar</div></div>
        </div>
        <div class="tarjeta-resumen">
          <span class="icono-caja azul">${icono("usuarios", 16)}</span>
          <div class="cuerpo"><div class="rotulo">Equipos activos</div><div class="valor">${ocupadas} de ${e.pcs.length}</div><div class="detalle">Sesiones en curso</div></div>
        </div>
        <div class="tarjeta-resumen">
          <span class="icono-caja gris">${icono("wifi-off", 16)}</span>
          <div class="cuerpo"><div class="rotulo">Desconectadas</div><div class="valor">${desconectadas}</div><div class="detalle">Simuladas sin señal</div></div>
        </div>
        <div class="tarjeta-resumen">
          <span class="icono-caja ambar">${icono("dinero", 16)}</span>
          <div class="cuerpo"><div class="rotulo">Monto acumulado</div><div class="valor">${formatearBs(totalEnCurso)}</div><div class="detalle">En curso · estimado</div></div>
        </div>
      </section>

      <section class="pc-grid${foco ? " pc-grid-foco" : ""}" aria-label="Computadoras">
        ${e.pcs.map((pc, i) => tarjeta(pc, e, i + 1)).join("")}
      </section>
      ${modal}
    `;
  }

  function montar(raiz: HTMLElement) {
    const alClic = (ev: Event) => {
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (!el) return;
      const accion = el.dataset.accion!;
      const id = el.dataset.pc != null ? Number(el.dataset.pc) : null;

      if (accion === "iniciar" && id !== null) iniciarPC(id);
      else if (accion === "finalizar" && id !== null) {
        actualizar((e) => { e.confirmando = id; });
      } else if (accion === "modal-cancelar") {
        actualizar((e) => { e.confirmando = null; });
      } else if (accion === "modal-confirmar" && id !== null) {
        actualizar((e) => { e.confirmando = null; });
        const r = finalizarPC(id);
        if (r) toast(`Sesión de ${r.pc} finalizada: ${formatearBs(r.consumo.importe_ves)} (demo)`);
      } else if (accion === "desconectar" && id !== null) alternarConexion(id);
      else if (accion === "reconectar" && id !== null) alternarConexion(id);
      else if (accion === "admite-demo") {
        adelantarSim(5 * 60000);
        toast("Se adelantaron 5 minutos en la simulación");
      }
    };
    raiz.addEventListener("click", alClic);
    manejadores.push(() => raiz.removeEventListener("click", alClic));
  }

  function tick(raiz: HTMLElement) {
    const e = estado;
    const ahora = ahoraSim();
    for (const pc of e.pcs) {
      const activa = pc.estado === "en_uso" && pc.inicioSesion != null;
      const inicio = pc.inicioSesion ?? 0;
      const ms = activa ? Math.max(0, ahora - inicio) : 0;
      const reloj = raiz.querySelector<HTMLElement>(`[data-reloj="${pc.id}"]`);
      const sub = raiz.querySelector<HTMLElement>(`[data-sub="${pc.id}"] span`);
      const monto = raiz.querySelector<HTMLElement>(`[data-monto="${pc.id}"]`);
      if (!reloj || !sub || !monto) continue;

      if (activa) {
        const segundos = Math.floor(ms / 1000);
        const minutos = Math.floor(ms / 60000);
        const c = calcularSegundos(e.tarifa, true, segundos);
        const limiteBloque = c.bloques * e.tarifa.minutos_bloque + e.tarifa.tolerancia_min;
        const segRestantes = Math.max(0, limiteBloque * 60 - Math.floor(ms / 1000));
        const texto = `${minutos} min · bloque ${c.bloques} · faltan ${formatearCronometro(segRestantes * 1000)} para el siguiente bloque`;
        reloj.textContent = formatearCronometro(ms);
        if (sub.textContent !== texto) sub.textContent = texto;
        monto.textContent = formatearBs(c.importe_ves);
      }
    }
  }

  function desmontar() {
    manejadores.forEach((fn) => fn());
    manejadores = [];
  }

  return { html, montar, tick, desmontar };
}
