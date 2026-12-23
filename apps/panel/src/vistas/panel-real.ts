// Vista "Panel" del MODO REAL (fase 4): datos del servidor LAN.
//
// - Los importes y estados vienen del servidor; aquí solo se pinta el reloj
//   transcurrido desde `inicio` y el monto que mandó el servidor.
// - Si no hay token admin, muestra el formulario de conexión (servidor,
//   huella, usuario, contraseña) o el botón para pasar a modo demo.
// - Confirmación antes de finalizar (modal) con importe definitivo que
//   devuelve el servidor antes de volver a "Disponible".

import type { EstadoReal } from "../lib/real";
import {
  abrirCuenta,
  entrar,
  estadoPcReal,
  finalizarEnPc,
  guardarConfig,
  iniciarEnPc,
  probarConexion,
  refrescarEstado,
  refrescarHistorial,
  segundosDesde,
  salir,
} from "../lib/real";
import { htmlPanelCuenta, montarPanelCuenta } from "./cuenta-panel";
import { formatearCronometro, formatearBs } from "../lib/tarifa";
import { icono } from "../lib/iconos";
import { escapar, toast } from "../lib/avisos";
import type { PcServidor, TarifaDto } from "../lib/red";

const ETIQUETA: Record<string, string> = {
  disponible: "Disponible",
  en_uso: "En uso",
  desconectada: "Desconectada",
  interrumpida: "Interrumpida",
};
const ICO_ESTADA: Record<string, "check" | "reloj" | "wifi-off" | "alerta"> = {
  disponible: "check",
  en_uso: "reloj",
  desconectada: "wifi-off",
  interrumpida: "alerta",
};

export interface VistaReal {
  html(): string;
  montar(raiz: HTMLElement): void;
  tick(raiz: HTMLElement): void;
  desmontar(): void;
}

/** Formulario de conexión al servidor (cuando no hay sesión admin). */
function tarjetaConexion(e: EstadoReal): string {
  const cfg = e.cfg;
  const conectado = e.estado !== null;
  const sinRed = e.errorRed;
  return `
    <section class="panel">
      <h2>${icono("wifi", 18)} Conexión al servidor LAN</h2>
      <p class="desc">El servidor corre en la PC administrativa principal. Escribe su dirección,
      fija la huella SHA-256 que imprime al arrancar y entra con tu usuario admin.
      No se usa Internet: todo va por la red local.</p>
      <div class="form-grid">
        <div class="campo">
          <label for="r-servidor">Servidor (URL)</label>
          <input id="r-servidor" type="text" data-campo="servidor" value="${escapar(cfg.servidor)}"
                 placeholder="https://192.168.1.10:8787" spellcheck="false" />
          <div class="ayuda">Principal: https://localhost:8787 · Secundaria: la IP de la principal.</div>
        </div>
        <div class="campo">
          <label for="r-huella">Huella SHA-256 del certificado</label>
          <input id="r-huella" type="text" data-campo="huella" value="${escapar(cfg.huella_cert)}"
                 placeholder="64 caracteres hex" spellcheck="false" />
          <div class="ayuda">La imprime el servidor al arrancar. Si no coincide, el panel no conecta.</div>
        </div>
        <div class="campo">
          <label for="r-usuario">Usuario admin</label>
          <input id="r-usuario" type="text" data-campo="usuario" value="${escapar(cfg.usuario)}" spellcheck="false" />
        </div>
        <div class="campo">
          <label for="r-pass">Contraseña</label>
          <input id="r-pass" type="password" data-campo="password" placeholder="••••••••" autocomplete="off" />
          <div class="ayuda">No se guarda en disco ni en localStorage; solo vive en memoria.</div>
        </div>
      </div>
      <div class="fila-botones">
        <button class="btn btn-secundario chico" data-accion="probar">${icono("wifi", 13)} Probar conexión</button>
        <button class="btn btn-primario chico" data-accion="entrar">${icono("candado", 13)} Entrar</button>
        <button class="btn btn-ghost chico" data-accion="ir-demo">${icono("alerta", 13)} Usar modo demo</button>
      </div>
      ${
        sinRed
          ? `<div class="banner-error" role="alert">${icono("alerta", 14)} ${escapar(sinRed)}</div>`
          : conectado
            ? `<div class="banner-ok">${icono("check", 14)} Conexión verificada: certificado con la huella fijada.</div>`
            : ""
      }
    </section>`;
}

function tarjetaPc(
  pc: PcServidor,
  tarifa: TarifaDto,
  e: EstadoReal,
  confirmando: string | null,
  cuentaAbiertaPc: string | null,
): string {
  const est = estadoPcReal(pc);
  const sesion = pc.sesion_activa;
  const activa = (est === "en_uso" || est === "interrumpida") && sesion != null;
  const seg = activa && sesion ? segundosDesde(sesion.inicio) : 0;
  const ms = seg * 1000;
  const tieneSesion = sesion != null;

  const sub =
    est === "en_uso" && sesion
      ? `${Math.floor(seg / 60)} min · ${sesion.bloques} ${sesion.bloques === 1 ? "bloque" : "bloques"} · importe del servidor`
      : est === "interrumpida"
        ? "Sesión interrumpida · pendiente de reconciliar por el operador"
        : est === "disponible"
          ? "Sin sesión · lista para usar"
          : "Sin señal del agente (no disponible)";

  return `
    <article class="pc-demo" data-pc="${escapar(pc.id)}" data-estado="${est}">
      <span class="franja-estado" aria-hidden="true"></span>
      <div class="pc-top">
        <div>
          <span class="pc-nombre">${escapar(pc.nombre)}</span>
          <span class="pc-extra">${escapar(pc.id)}</span>
        </div>
        <span class="estado ${est}" role="status" aria-label="Estado: ${ETIQUETA[est]}">
          <span class="punto" aria-hidden="true"></span>${ETIQUETA[est]}
        </span>
      </div>
      <div class="pc-cuerpo">
        <div class="reloj-bloque">
          <div class="reloj-cifra" data-reloj="${escapar(pc.id)}">${formatearCronometro(ms)}</div>
          <div class="reloj-sub" data-sub="${escapar(pc.id)}">${icono(ICO_ESTADA[est] ?? "info", 13)}<span>${escapar(sub)}</span></div>
        </div>
        <div class="monto-caja">
          <div class="rotulo">A cobrar en Saint</div>
          <div class="monto" data-monto="${escapar(pc.id)}">${formatearBs(sesion?.importe_ves ?? 0)}</div>
          ${sesion ? `<button class="copiar" type="button" data-accion="copiar-monto" data-pc="${escapar(pc.id)}" title="Copiar el monto para pegarlo en Saint">${icono("lista", 11)} Copiar monto</button>` : ""}
        </div>
      </div>
      <div class="pc-meta">
        <span class="chip">${icono("dinero", 12)} ${formatearBs(tarifa.precio_bloque_ves)} / ${tarifa.minutos_bloque} min</span>
        <span class="chip">${icono("reloj", 12)} Tolerancia ${tarifa.tolerancia_min} min</span>
        ${tieneSesion ? `<span class="chip">${icono("rayo", 12)} ${sesion?.bloques ?? 0} ${(sesion?.bloques ?? 0) === 1 ? "bloque" : "bloques"}</span>` : ""}
      </div>
      ${
        sesion
          ? (() => {
              const ct = e.cuentasPorSesion[sesion.id];
              if (!ct) return "";
              const saldoTxt = ct.saldo_pendiente_ves > 0 ? `Saldo ${formatearBs(ct.saldo_pendiente_ves)}` : "Saldada";
              return `<div class="consumo-indicador ${ct.saldo_pendiente_ves > 0 ? "pendiente" : "saldada"}" data-consumo-indicador="${escapar(pc.id)}" title="Resumen de la cuenta de consumo de esta sesión">
                <span class="ci-item">${icono("lista", 12)} ${escapar(ct.resumen)}</span>
                <span class="ci-saldo">${icono(ct.saldo_pendiente_ves > 0 ? "dinero" : "check", 12)} ${escapar(saldoTxt)}</span>
              </div>`;
            })()
          : ""
      }
      <div class="pc-acciones">
        ${
          est === "disponible"
            ? `<button class="btn btn-primario btn-ancho" data-accion="iniciar-real" data-pc="${escapar(pc.id)}">${icono("play", 14)} Iniciar sesión</button>`
            : ""
        }
        ${
          est === "en_uso" && sesion
            ? `<button class="btn btn-secundario" data-accion="abrir-cuenta" data-pc="${escapar(pc.id)}" aria-expanded="${cuentaAbiertaPc === pc.id}">${icono("lista", 13)} Cuenta de consumo</button>
               <button class="btn btn-peligro btn-ancho" data-accion="finalizar-real" data-pc="${escapar(pc.id)}">${icono("cuadrado", 14)} Finalizar</button>`
            : est === "interrumpida" && sesion
              ? `<button class="btn btn-secundario" data-accion="abrir-cuenta" data-pc="${escapar(pc.id)}">${icono("lista", 13)} Cuenta de consumo</button>`
              : ""
        }
        ${
          est === "desconectada"
            ? `<span class="chip">${icono("wifi-off", 12)} Sin agente</span>`
            : ""
        }
      </div>
    </article>`;
}

export function crearVistaPanelReal(e: EstadoReal, confirmando: string | null): VistaReal {
  let manejadores: Array<() => void> = [];

  function html(): string {
    if (!e.token) {
      return `
        <div class="banner-demo" role="note">${icono("info", 15)}<span><b>Modo real:</b> sin sesión de administrador todavía. Conecta al servidor LAN o pasa a <b>modo demo</b> para probar sin servidor.</span></div>
        ${tarjetaConexion(e)}`;
    }

    const estado = e.estado;
    if (!estado) {
      return `
        <div class="banner-demo" role="note">${icono("wifi", 15)}<span>Esperando el estado del servidor…${e.errorRed ? ` <b>Sin conexión:</b> ${escapar(e.errorRed)}` : ""}</span>
        <button class="btn btn-secundario chico" data-accion="reintentar" style="margin-left:auto">${icono("refrescar", 13)} Reintentar</button></div>`;
    }

    const pcs = estado.pcs;
    const libres = pcs.filter((p) => p.estado === "disponible").length;
    const ocupadas = pcs.filter((p) => p.estado === "en_uso").length;
    const desconectadas = pcs.filter((p) => p.estado === "desconectada").length;
    const interrumpidas = pcs.filter((p) => p.estado === "interrumpida").length;
    const totalEnCurso = pcs.reduce((a, p) => a + (p.sesion_activa?.importe_ves ?? 0), 0);
    const tarifa = estado.tarifa_vigente;

    const modal = (() => {
      if (!confirmando) return "";
      const pc = pcs.find((p) => p.id === confirmando);
      const s = pc?.sesion_activa;
      if (!pc || !s) return "";
      const seg = Math.max(0, segundosDesde(s.inicio));
      return `
        <div class="modal-fondo" data-modal-fondo>
          <div class="modal" role="dialog" aria-modal="true" aria-labelledby="modal-titulo">
            <div class="modal-cab">
              <span class="modal-icono">${icono("alerta", 18)}</span>
              <div>
                <h3 id="modal-titulo">¿Finalizar la sesión de ${escapar(pc.nombre)}?</h3>
                <p class="modal-desc">El servidor detiene el tiempo y calcula el importe definitivo. La cuenta de consumo queda congelada y el saldo se cobra manualmente en Saint.</p>
              </div>
            </div>
            <div class="modal-resumen">
              <span>Tiempo transcurrido</span><span class="der">${formatearCronometro(seg * 1000)}</span>
              <span>Bloques (según servidor)</span><span class="der">${s.bloques}</span>
              <span>Importe estimado del servidor</span><span class="der">${formatearBs(s.importe_ves)}</span>
            </div>
            ${
              (() => {
                const ct = e.cuentasPorSesion[s.id];
                if (!ct) return "";
                return `<div class="modal-resumen modal-desglose">
                  <span>Tiempo de uso</span><span class="der">${formatearCronometro(ct.duracion_acreditada_seg * 1000)}</span>
                  <span>Importe del cyber</span><span class="der">${formatearBs(ct.importe_tiempo_ves)}</span>
                  <span>Productos vigentes (${ct.productos_vigentes})</span><span class="der">${formatearBs(ct.subtotal_productos_ves)}</span>
                  <span class="total-fila">Total</span><span class="der total-fila">${formatearBs(ct.total_ves)}</span>
                  <span>Pagado en Saint</span><span class="der">− ${formatearBs(ct.pagado_ves)}</span>
                  <span class="saldo-fila">Saldo a cobrar (manual en Saint)</span><span class="der saldo-fila">${formatearBs(ct.saldo_pendiente_ves)}</span>
                </div>`;
              })()
            }
            <div class="modal-acciones">
              <button class="btn btn-secundario" data-accion="modal-cancelar">Cancelar</button>
              <button class="btn btn-peligro" data-accion="modal-confirmar-real" data-pc="${escapar(pc.id)}">${icono("check", 14)} Finalizar sesión</button>
            </div>
          </div>
        </div>`;
    })();

    return `
      ${
        e.errorRed
          ? `<div class="banner-error" role="alert">${icono("alerta", 15)}<span><b>Sin conexión con el servidor:</b> ${escapar(e.errorRed)}. Se muestra la última foto conocida; no se puede iniciar ni finalizar hasta recuperar la conexión.</span>
             <button class="btn btn-secundario chico" data-accion="reintentar" style="margin-left:auto">${icono("refrescar", 13)} Reintentar</button></div>`
          : ""
      }
      <section class="resumen" aria-label="Resumen de las computadoras">
        <div class="tarjeta-resumen"><span class="icono-caja verde">${icono("check", 16)}</span><div><div class="rotulo">Libres</div><div class="valor">${libres} de ${pcs.length}</div></div></div>
        <div class="tarjeta-resumen"><span class="icono-caja azul">${icono("usuarios", 16)}</span><div><div class="rotulo">Ocupadas</div><div class="valor">${ocupadas} de ${pcs.length}</div></div></div>
        <div class="tarjeta-resumen"><span class="icono-caja gris">${icono("wifi-off", 16)}</span><div><div class="rotulo">Desconectadas</div><div class="valor">${desconectadas}${interrumpidas ? ` · ${interrumpidas} interrumpida${interrumpidas === 1 ? "" : "s"}` : ""}</div></div></div>
        <div class="tarjeta-resumen"><span class="icono-caja ambar">${icono("dinero", 16)}</span><div><div class="rotulo">En curso (según servidor)</div><div class="valor">${formatearBs(totalEnCurso)}</div></div></div>
      </section>
      <section class="pc-grid" aria-label="Computadoras">
        ${pcs.map((pc) => tarjetaPc(pc, tarifa, e, confirmando, e.cuentaAbierta?.pcId ?? null)).join("")}
      </section>
      ${
        e.cuentaAbierta
          ? `<div class="panel-lateral-fondo" data-cuenta-fondo>
              <aside class="panel-lateral" role="dialog" aria-modal="true" aria-label="Cuenta de consumo" data-cuenta-panel>
                ${htmlPanelCuenta(
                  {
                    cuenta: e.cuenta,
                    cambios: e.cambiosCuenta,
                    error: e.errorCuenta,
                    pcNombre:
                      pcs.find((p) => p.id === e.cuentaAbierta?.pcId)?.nombre ?? e.cuentaAbierta.pcId,
                    editando: e.cuentaEditando,
                    ultimoEscaneo: e.ultimoEscaneo,
                    busqueda: e.busquedaCatalogo,
                  },
                  e.cuenta?.estado_sesion === "cerrada" ||
                    e.cuenta?.estado_sesion === "reconciliada" ||
                    e.cuenta?.estado_sesion === "anulada",
                )}
              </aside>
            </div>`
          : ""
      }
      ${modal}`;
  }

  function montar(raiz: HTMLElement) {
    const alClic = async (ev: Event) => {
      const el = (ev.target as HTMLElement).closest("[data-accion]") as HTMLElement | null;
      if (!el) return;
      const accion = el.dataset.accion!;
      const pcId = el.dataset.pc ?? null;

      if (accion === "entrar") {
        const usuario = raiz.querySelector<HTMLInputElement>('[data-campo="usuario"]')?.value.trim() ?? "";
        const password = raiz.querySelector<HTMLInputElement>('[data-campo="password"]')?.value ?? "";
        const servidor = raiz.querySelector<HTMLInputElement>('[data-campo="servidor"]')?.value.trim() ?? "";
        const huella = raiz.querySelector<HTMLInputElement>('[data-campo="huella"]')?.value.trim() ?? "";
        if (!servidor || !huella || !usuario || !password) {
          toast("Completa servidor, huella, usuario y contraseña", "info");
          return;
        }
        await guardarConfig({ servidor, huella_cert: huella, usuario, modo_demo: false });
        const ok = await entrar(usuario, password);
        if (ok) toast("Conectado al servidor");
        else toast("No se pudo iniciar sesión (revisa huella y credenciales)", "info");
        return;
      }
      if (accion === "probar") {
        const servidor = raiz.querySelector<HTMLInputElement>('[data-campo="servidor"]')?.value.trim() ?? "";
        const huella = raiz.querySelector<HTMLInputElement>('[data-campo="huella"]')?.value.trim() ?? "";
        await guardarConfig({ servidor, huella_cert: huella });
        const r = await probarConexion();
        if (r) toast(`Servidor ${r.servidor_version} responde (API v${r.api_version})`);
        else toast("No conecta: revisa URL y huella del certificado", "info");
        return;
      }
      if (accion === "ir-demo") {
        (window as unknown as { __niceIrDemo?: () => void }).__niceIrDemo?.();
        return;
      }
      if (accion === "reintentar") {
        await refrescarEstado();
        return;
      }
      if (accion === "iniciar-real" && pcId) {
        const ok = await iniciarEnPc(pcId);
        if (ok) toast(`Sesión iniciada en ${pcId}`);
        else toast("No se pudo iniciar la sesión (la PC debe estar disponible)", "info");
        return;
      }
      if (accion === "finalizar-real" && pcId) {
        (window as unknown as { __niceConfirmar?: (id: string | null) => void }).__niceConfirmar?.(pcId);
        return;
      }
      if (accion === "modal-cancelar") {
        (window as unknown as { __niceConfirmar?: (id: string | null) => void }).__niceConfirmar?.(null);
        return;
      }
      if (accion === "modal-confirmar-real" && pcId) {
        const cuentaAntes = e.estado?.pcs.find((p) => p.id === pcId)?.sesion_activa?.id ?? null;
        (window as unknown as { __niceConfirmar?: (id: string | null) => void }).__niceConfirmar?.(null);
        const r = await finalizarEnPc(pcId);
        if (r) {
          toast(`Sesión de ${pcId} finalizada: ${formatearBs(r.importe)} (${r.bloques} ${r.bloques === 1 ? "bloque" : "bloques"})`);
          void refrescarHistorial();
          // Cierre: presentar el resumen con desglose y saldo final a cobrar en Saint.
          if (cuentaAntes) {
            const m = await import("../lib/real");
            void m.abrirCuentaCerrada(pcId, cuentaAntes);
          }
        } else toast("No se pudo finalizar la sesión", "info");
        return;
      }
      if (accion === "abrir-cuenta" && pcId) {
        const ok = await abrirCuenta(pcId);
        if (!ok) toast("No se pudo leer la cuenta del servidor", "info");
        return;
      }
      if (accion === "copiar-monto" && pcId) {
        const pc = e.estado?.pcs.find((p) => p.id === pcId);
        const imp = formatearBs(pc?.sesion_activa?.importe_ves ?? 0);
        try {
          await navigator.clipboard.writeText(imp);
          toast(`Monto ${imp} copiado (${pcId})`);
        } catch {
          toast(`Copia manual: ${imp}`, "info");
        }
        return;
      }
      if (accion === "salir") {
        salir();
      }
    };
    raiz.addEventListener("click", alClic);
    manejadores.push(() => raiz.removeEventListener("click", alClic));

    // Foco automático en «Escanear código» al abrir (o reabrir) el panel lateral.
    const escInput = raiz.querySelector<HTMLInputElement>("[data-escaner-input]");
    if (escInput && document.activeElement !== escInput) {
      escInput.focus();
    }

    // Panel lateral de cuenta (se re-monta cada vez que se vuelve a pintar).
    const panel = raiz.querySelector<HTMLElement>("[data-cuenta-panel]");
    if (panel) {
      const quitar = montarPanelCuenta(panel, {
        alCerrar: () => {
          void import("../lib/real").then((m) => m.cerrarCuenta());
        },
        alEditarLinea: (consumoId) => {
          void import("../lib/real").then((m) => m.editarConsumo(consumoId));
        },
        alCancelarEdicion: () => {
          void import("../lib/real").then((m) => m.editarConsumo(null));
        },
        alEscanear: async (codigo) => {
          const m = await import("../lib/real");
          const r = await m.escanearCodigo(codigo);
          if (!r) return;
          if (r.encontrado) {
            toast(r.incrementado ? `+1 ${r.producto?.descripcion ?? ""}` : `Agregado: ${r.producto?.descripcion ?? ""} (${formatearBs(r.producto?.precio_ves ?? 0)})`);
          } else {
            toast("Producto no encontrado", "info");
            // Búsqueda manual con lo escaneado como consulta.
            void m.buscarEnCatalogo(codigo);
          }
        },
        alBuscarCatalogo: async (consulta) => {
          if (!consulta) return;
          const m = await import("../lib/real");
          await m.buscarEnCatalogo(consulta);
        },
        alAgregarCodigo: async (codigo) => {
          const m = await import("../lib/real");
          const r = await m.escanearCodigo(codigo);
          if (r?.encontrado) toast(`Agregado: ${r.producto?.descripcion ?? ""}`);
        },
        alAgregar: async (nombre, cantidad, precio) => {
          const m = await import("../lib/real");
          const ok = await m.agregarConsumo(nombre, cantidad, precio);
          if (ok) toast(`Producto agregado: ${nombre}`);
          else toast("No se pudo agregar el producto", "info");
        },
        alEditar: async (consumoId, cantidad, precio, motivo) => {
          const m = await import("../lib/real");
          const ok = await m.corregirConsumo(consumoId, cantidad, precio, motivo);
          m.editarConsumo(null);
          if (ok) toast("Corrección guardada (queda en auditoría)");
          else toast("No se pudo corregir la línea", "info");
        },
        alAnular: async (consumoId) => {
          const motivo = window.prompt("Motivo de la anulación (obligatorio):", "");
          if (!motivo || !motivo.trim()) return;
          const m = await import("../lib/real");
          const ok = await m.anularConsumo(consumoId, motivo.trim());
          if (ok) toast("Línea anulada (no se borra del historial)");
          else toast("No se pudo anular la línea", "info");
        },
        alPagarLinea: async (consumoId) => {
          const referencia = window.prompt("Referencia de Saint (opcional):", "");
          if (referencia === null) return;
          const m = await import("../lib/real");
          const ok = await m.marcarPagado(consumoId, referencia.trim() || null);
          if (ok) toast("Línea marcada como pagada en Saint");
          else toast("No se pudo marcar como pagada", "info");
        },
        alRevertir: async (consumoId) => {
          const motivo = window.prompt("Motivo para revertir el pago (opcional):", "");
          if (motivo === null) return;
          const m = await import("../lib/real");
          const ok = await m.revertirPagoLinea(consumoId, motivo.trim() || null);
          if (ok) toast("Pago revertido (registrado en auditoría)");
          else toast("No se pudo revertir el pago", "info");
        },
        alRegistrarPago: async (importe, referencia) => {
          const abierta = e.cuentaAbierta;
          if (!abierta) return;
          const m = await import("../lib/real");
          const ok = await m.registrarPagoCuenta(abierta.sesionId, importe, referencia);
          if (ok) toast(`Pago de ${formatearBs(importe)} registrado`);
          else toast("No se pudo registrar el pago (revisa el saldo pendiente)", "info");
        },
      });
      manejadores.push(quitar);
    }
  }

  function tick(raiz: HTMLElement) {
    const estado = e.estado;
    if (!estado) return;
    for (const pc of estado.pcs) {
      const s = pc.sesion_activa;
      if (!s) continue;
      const reloj = raiz.querySelector<HTMLElement>(`[data-reloj="${cssEsc(pc.id)}"]`);
      const monto = raiz.querySelector<HTMLElement>(`[data-monto="${cssEsc(pc.id)}"]`);
      if (reloj) reloj.textContent = formatearCronometro(segundosDesde(s.inicio) * 1000);
      // El importe mostrado es el que informó el servidor (no se recalcula).
      if (monto) monto.textContent = formatearBs(s.importe_ves);
    }
  }

  function desmontar() {
    manejadores.forEach((f) => f());
    manejadores = [];
  }

  return { html, montar, tick, desmontar };
}

function cssEsc(s: string): string {
  return s.replace(/["\\]/g, "\\$&");
}
