// Panel lateral «Cuenta de consumo» (fase 6).
//
// - Se abre desde la tarjeta de una PC ocupada (botón «Cuenta de consumo»).
// - Todo lo que muestra viene del servidor (`CuentaSesion`); aquí no se
//   calculan importes oficiales, solo se formatean.
// - Agregar producto/servicio, corregir cantidades, anular (sin borrar),
//   marcar pagado en Saint, revertir y registrar pago del saldo.
// - El historial de cambios (auditoría) se ve al final.

import { formatearBs, formatearCentavos, formatearCronometro, centavosATexto, parsearBsACentavos } from "../lib/tarifa";
import { icono } from "../lib/iconos";
import { escapar } from "../lib/avisos";
import type { CambioConsumo, Consumo, CuentaSesion, CatalogoProducto, EscanearResp } from "../lib/red";

const ACCION_ETIQUETA: Record<string, string> = {
  agregado: "Agregado",
  corregido: "Corregido",
  anulado: "Anulado",
  pagado: "Pagado en Saint",
  pago_revertido: "Pago revertido",
};

function fechaCorta(iso: string | null): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const dd = String(d.getDate()).padStart(2, "0");
  const mm = String(d.getMonth() + 1).padStart(2, "0");
  const hh = String(d.getHours()).padStart(2, "0");
  const mi = String(d.getMinutes()).padStart(2, "0");
  return `${dd}/${mm} ${hh}:${mi}`;
}

function filaConsumo(c: Consumo, soloLectura: boolean, editando: boolean): string {
  const esAnulado = c.estado === "anulado";
  const esPagado = c.estado === "pagado";
  const etiqueta =
    c.estado === "pendiente" ? "Pendiente" : c.estado === "pagado" ? "Pagado en Saint" : "Anulado";
  return `
    <li class="consumo-fila estado-${c.estado}" data-consumo="${escapar(c.id)}" data-cantidad="${c.cantidad}" data-precio="${c.precio_unitario_centavos}">
      <div class="consumo-info">
        <div class="consumo-nombre">
          <span>${escapar(c.nombre)}</span>
          <span class="consumo-badge ${c.estado}">${etiqueta}</span>
        </div>
        <div class="consumo-meta">
          ${c.codigo ? `<span class="consumo-codigo" title="Código de barras">${escapar(c.codigo)}</span> · ` : ""}${c.cantidad} × ${formatearCentavos(c.precio_unitario_centavos)} ·
          ${escapar(c.agregado_por)} · ${fechaCorta(c.agregado_en)}
          ${esPagado && c.pagado_por ? ` · cobró ${escapar(c.pagado_por)} ${fechaCorta(c.pagado_en)}${c.referencia ? ` · ref. ${escapar(c.referencia)}` : ""}` : ""}
          ${esAnulado && c.motivo_anulacion ? ` · ${escapar(c.motivo_anulacion)}` : ""}
        </div>
      </div>
      <div class="consumo-importe">${formatearCentavos(c.importe_centavos)}</div>
      ${
        soloLectura
          ? ""
          : `<div class="consumo-acciones">
        ${
          c.estado === "pendiente"
            ? `<button class="btn btn-ghost chico" type="button" data-cuenta-accion="editar" data-consumo="${escapar(c.id)}" title="Corregir cantidad o precio">Editar</button>
               <button class="btn btn-ghost chico" type="button" data-cuenta-accion="pagar-linea" data-consumo="${escapar(c.id)}" title="Marcar como pagado en Saint">Pagado</button>
               <button class="btn btn-ghost chico" type="button" data-cuenta-accion="anular" data-consumo="${escapar(c.id)}" title="Anular la línea (no se borra)">Anular</button>`
            : c.estado === "pagado"
              ? `<button class="btn btn-ghost chico" type="button" data-cuenta-accion="revertir" data-consumo="${escapar(c.id)}" title="Revertir el pago">Revertir</button>`
              : ""
        }
      </div>`
      }
      ${editando && !soloLectura ? cuerpoEdicion(c) : ""}
    </li>`;
}

function cuerpoEdicion(c: Consumo): string {
  return `
    <form class="consumo-editar" data-editar="${escapar(c.id)}">
      <label>Cantidad <input type="number" min="1" max="999" step="1" name="cantidad" value="${c.cantidad}" required /></label>
      <label>Precio unitario (Bs., hasta 2 decimales) <input type="number" min="0.01" step="0.01" name="precio" value="${centavosATexto(c.precio_unitario_centavos)}" required /></label>
      <label>Motivo <input type="text" name="motivo" maxlength="120" placeholder="Opcional (queda en auditoría)" /></label>
      <button class="btn btn-primario chico" type="submit">Guardar corrección</button>
      <button class="btn btn-ghost chico" type="button" data-cuenta-accion="cancelar-edicion">Cancelar</button>
    </form>`;
}

function filaCambio(k: CambioConsumo, nombrePorId: Map<string, string>): string {
  const nombre = nombrePorId.get(k.consumo_id) ?? k.consumo_id;
  const etiqueta = ACCION_ETIQUETA[k.accion] ?? k.accion;
  return `
    <li class="cambio-fila">
      <span class="cambio-ts">${fechaCorta(k.ts)}</span>
      <span class="cambio-txt"><b>${escapar(etiqueta)}</b> · ${escapar(nombre)}${k.detalle ? ` · ${escapar(k.detalle)}` : ""}</span>
      <span class="cambio-op">${escapar(k.operador)}</span>
    </li>`;
}

export interface VistaCuenta {
  html(): string;
  montar(raiz: HTMLElement): void;
  desmontar(): void;
}

export interface EstadoCuentaUI {
  cuenta: CuentaSesion | null;
  cambios: CambioConsumo[];
  error: string | null;
  pcNombre: string;
  editando?: string | null;
  /** Último escaneo (para confirmación visual). */
  ultimoEscaneo?: EscanearResp | null;
  /** Última búsqueda manual cuando el código no existe. */
  busqueda?: { consulta: string; resultados: CatalogoProducto[] } | null;
}

/** Bloque de confirmación/no-encontrado tras escanear. */
function htmlEscaneoResultado(ui: EstadoCuentaUI): string {
  const r = ui.ultimoEscaneo;
  if (!r) return "";
  if (r.encontrado) {
    const p = r.producto;
    const mas = r.incrementado ? ' <span class="escaner-sub">(+1)</span>' : "";
    return `<div class="escaner-ok" role="status">${icono("check", 13)} <b>${escapar(p?.descripcion ?? "")}</b>${mas} · ${formatearCentavos(p?.precio_centavos ?? 0)} · ${escapar(p?.codigo ?? "")}</div>`;
  }
  const consulta = ui.busqueda?.consulta ?? "";
  const resultados = ui.busqueda?.resultados ?? [];
  const items = resultados
    .map(
      (p) =>
        `<li><button class="btn btn-ghost chico" type="button" data-cuenta-accion="agregar-codigo" data-codigo="${escapar(p.codigo)}"><b>${escapar(p.codigo)}</b> · ${escapar(p.descripcion)} · ${formatearCentavos(p.precio_centavos)}</button></li>`,
    )
    .join("");
  const vacio = ui.busqueda && resultados.length === 0 ? `<div class="escaner-sub">Sin coincidencias en el catálogo.</div>` : "";
  return `<div class="escaner-no" role="alert">${icono("alerta", 13)} <b>Producto no encontrado</b> · código «${escapar(consulta || "—")}»
    <div class="escaner-buscar">
      <input data-buscar-catalogo type="text" placeholder="Buscar por código o descripción…" value="${escapar(consulta)}" />
      <button class="btn btn-secundario chico" type="button" data-cuenta-accion="buscar-catalogo">${icono("rayo", 12)} Buscar</button>
    </div>
    <ul class="escaner-resultados">${items}</ul>
    ${vacio}
  </div>`;
}

/** Contenido del panel lateral. Devuelve el HTML de la sección. */
export function htmlPanelCuenta(ui: EstadoCuentaUI, cerrando: boolean): string {
  const c = ui.cuenta;
  const nombrePorId = new Map(c?.consumos.map((x) => [x.id, x.nombre]) ?? []);
  const cabecera = `
    <div class="cuenta-cab">
      <div>
        <h3>Cuenta de consumo · ${escapar(ui.pcNombre)}</h3>
        <p class="cuenta-sub">${c ? `${formatearCronometro(c.duracion_acreditada_seg * 1000)} de uso · ${c.resumen}` : "Cargando cuenta…"}</p>
      </div>
      <button class="btn btn-ghost chico" type="button" data-cuenta-accion="cerrar" title="Cerrar panel">${icono("x", 13)}</button>
    </div>`;
  if (!c) {
    return `${cabecera}
      ${ui.error ? `<div class="banner-error" role="alert">${icono("alerta", 14)} ${escapar(ui.error)}</div>` : `<p class="cuenta-vacio">Leyendo la cuenta del servidor…</p>`}`;
  }
  const filas = c.consumos.length
    ? c.consumos.map((x) => filaConsumo(x, cerrando, ui.editando === x.id)).join("")
    : `<li class="cuenta-vacio-li">Sin productos todavía. Agrega bebidas, impresiones o accesorios.</li>`;

  const pagos = c.pagos.length
    ? `<div class="cuenta-pagos-lista">${c.pagos
        .map(
          (p) =>
            `<span class="chip">${icono("check", 11)} ${formatearCentavos(p.importe_centavos)} · ${escapar(p.registrado_por)} · ${fechaCorta(p.registrado_en)}${p.referencia ? ` · ${escapar(p.referencia)}` : ""}</span>`,
        )
        .join("")}</div>`
    : "";

  return `
    ${cabecera}
    ${ui.error ? `<div class="banner-error" role="alert">${icono("alerta", 14)} ${escapar(ui.error)}</div>` : ""}
    <div class="cuenta-cuerpo">
      ${
        cerrando
          ? ""
          : `<div class="escaner-caja">
        <label class="escaner-etiqueta" for="escaner-input">${icono("lista", 13)} Escanear código</label>
        <input id="escaner-input" class="escaner-input" data-escaner-input type="text" inputmode="numeric" autocomplete="off"
               placeholder="Apunta el lector aquí y dispara…" aria-label="Escanear código" />
        <div class="escaner-ayuda">Lector USB tipo teclado: al leer el código termina con Enter.</div>
        ${htmlEscaneoResultado(ui)}
      </div>`
      }
      <form class="cuenta-form" data-cuenta-form autocomplete="off">
        <input name="nombre" type="text" maxlength="80" placeholder="Producto o servicio (ej. agua, impresión)" required />
        <input name="cantidad" type="number" min="1" max="999" step="1" value="1" aria-label="Cantidad" required />
        <input name="precio" type="number" min="0.01" step="0.01" placeholder="Bs. unitario (120.50)" aria-label="Precio unitario en Bs." required />
        <button class="btn btn-primario chico" type="submit" ${cerrando ? "disabled" : ""}>${icono("rayo", 12)} Agregar</button>
      </form>
      ${cerrando ? `<p class="cuenta-nota">${icono("info", 12)} Sesión cerrada: su cuenta queda congelada para cobro y pagos manuales en Saint. No se pueden agregar productos.</p>` : ""}

      <ul class="consumo-lista">${filas}</ul>

      <div class="cuenta-resumen">
        <div><span>Tiempo de uso</span><span class="der">${formatearCronometro(c.duracion_acreditada_seg * 1000)}</span></div>
        <div><span>Importe del cyber</span><span class="der">${formatearBs(c.importe_tiempo_ves)}</span></div>
        <div><span>Subtotal productos</span><span class="der">${formatearCentavos(c.subtotal_productos_centavos)}</span></div>
        <div class="total"><span>Total acumulado</span><span class="der">${formatearCentavos(c.total_centavos)}</span></div>
        <div class="pagado"><span>Ya pagado en Saint</span><span class="der">− ${formatearCentavos(c.pagado_centavos)}</span></div>
        <div class="saldo"><span>Saldo pendiente</span><span class="der">${formatearCentavos(c.saldo_pendiente_centavos)}</span></div>
      </div>
      ${pagos}

      ${
        c.saldo_pendiente_centavos > 0
          ? `<form class="cuenta-pago" data-cuenta-pago>
        <label>Pago manual del saldo (Bs.)
          <input name="importe" type="number" min="0.01" max="${centavosATexto(c.saldo_pendiente_centavos)}" step="0.01" value="${centavosATexto(c.saldo_pendiente_centavos)}" required />
        </label>
        <label>Referencia (opcional)
          <input name="referencia" type="text" maxlength="80" placeholder="Ref. de Saint" />
        </label>
        <button class="btn btn-secundario chico" type="submit">${icono("dinero", 12)} Registrar pago</button>
      </form>`
          : `<p class="cuenta-nota ok">${icono("check", 12)} Cuenta saldada.</p>`
      }

      <details class="cuenta-hist" ${ui.cambios.length ? "" : "hidden"}>
        <summary>Historial de cambios (${ui.cambios.length})</summary>
        <ul class="cambio-lista">${ui.cambios.map((k) => filaCambio(k, nombrePorId)).join("")}</ul>
      </details>
    </div>`;
}

/** Conexión de eventos del panel lateral (delegación en el contenedor). */
export function montarPanelCuenta(
  raiz: HTMLElement,
  acciones: {
    alCerrar: () => void;
    alEditarLinea?: (consumoId: string) => void;
    alCancelarEdicion?: () => void;
    alEscanear?: (codigo: string) => Promise<void>;
    alBuscarCatalogo?: (consulta: string) => Promise<void>;
    alAgregarCodigo?: (codigo: string) => Promise<void>;
    alAgregar: (nombre: string, cantidad: number, precio: number) => Promise<void>;
    alEditar: (consumoId: string, cantidad: number, precio: number, motivo: string | null) => Promise<void>;
    alAnular: (consumoId: string) => Promise<void>;
    alPagarLinea: (consumoId: string) => Promise<void>;
    alRevertir: (consumoId: string) => Promise<void>;
    alRegistrarPago: (importe: number, referencia: string | null) => Promise<void>;
  },
): () => void {
  const alClic = async (ev: Event) => {
    const el = (ev.target as HTMLElement).closest("[data-cuenta-accion]") as HTMLElement | null;
    if (!el) return;
    const accion = el.dataset.cuentaAccion;
    const consumoId = el.dataset.consumo ?? null;
    if (accion === "cerrar") return acciones.alCerrar();
    if (accion === "cancelar-edicion") return acciones.alCancelarEdicion?.();
    if (accion === "buscar-catalogo") {
      const inp = raiz.querySelector<HTMLInputElement>("[data-buscar-catalogo]");
      await acciones.alBuscarCatalogo?.(inp?.value.trim() ?? "");
      return;
    }
    if (accion === "agregar-codigo") {
      const cod = el.dataset.codigo;
      if (cod) await acciones.alAgregarCodigo?.(cod);
      return;
    }
    if (!consumoId) return;
    if (accion === "editar") return acciones.alEditarLinea?.(consumoId);
    if (accion === "anular") return acciones.alAnular(consumoId);
    if (accion === "pagar-linea") return acciones.alPagarLinea(consumoId);
    if (accion === "revertir") return acciones.alRevertir(consumoId);
  };
  const alSubmit = async (ev: Event) => {
    const form = ev.target as HTMLFormElement;
    if (!(form instanceof HTMLFormElement)) return;
    if (form.matches("[data-cuenta-form]")) {
      ev.preventDefault();
      const fd = new FormData(form);
      const nombre = String(fd.get("nombre") ?? "").trim();
      const cantidad = Number(fd.get("cantidad") ?? 0);
      const precio = parsearBsACentavos(String(fd.get("precio") ?? ""));
      if (!nombre || !Number.isInteger(cantidad) || cantidad < 1 || precio === null) {
        alert("Completa nombre, cantidad y precio (en Bs., hasta 2 decimales, mayor que cero).");
        return;
      }
      await acciones.alAgregar(nombre, cantidad, precio);
      form.reset();
      const cant = form.querySelector<HTMLInputElement>('[name="cantidad"]');
      if (cant) cant.value = "1";
      return;
    }
    if (form.matches("[data-editar]")) {
      ev.preventDefault();
      const id = form.dataset.editar!;
      const fd = new FormData(form);
      const cantidad = Number(fd.get("cantidad") ?? 0);
      const precio = parsearBsACentavos(String(fd.get("precio") ?? ""));
      const motivo = String(fd.get("motivo") ?? "").trim() || null;
      if (!Number.isInteger(cantidad) || cantidad < 1 || precio === null) {
        alert("Cantidad y precio deben ser válidos (precio en Bs., hasta 2 decimales).");
        return;
      }
      await acciones.alEditar(id, cantidad, precio, motivo);
      return;
    }
    if (form.matches("[data-cuenta-pago]")) {
      ev.preventDefault();
      const fd = new FormData(form);
      const importe = parsearBsACentavos(String(fd.get("importe") ?? ""));
      const referencia = String(fd.get("referencia") ?? "").trim() || null;
      if (importe === null) {
        alert("El importe debe ser válido (en Bs., hasta 2 decimales, mayor que cero).");
        return;
      }
      await acciones.alRegistrarPago(importe, referencia);
    }
  };
  const alKeydown = async (ev: KeyboardEvent) => {
    const el = ev.target as HTMLElement | null;
    if (!el) return;
    // El lector USB envía el código seguido de Enter: se atiende el Enter.
    if (el.matches("[data-escaner-input]") && ev.key === "Enter") {
      ev.preventDefault();
      const input = el as HTMLInputElement;
      const code = input.value.trim();
      if (!code) return;
      input.value = "";
      await acciones.alEscanear?.(code);
      // Devolver el foco al campo para el siguiente escaneo.
      raiz.querySelector<HTMLInputElement>("[data-escaner-input]")?.focus();
      return;
    }
    if (el.matches("[data-buscar-catalogo]") && ev.key === "Enter") {
      ev.preventDefault();
      await acciones.alBuscarCatalogo?.((el as HTMLInputElement).value.trim());
      return;
    }
  };
  raiz.addEventListener("click", alClic);
  raiz.addEventListener("submit", alSubmit);
  raiz.addEventListener("keydown", alKeydown);
  return () => {
    raiz.removeEventListener("click", alClic);
    raiz.removeEventListener("submit", alSubmit);
    raiz.removeEventListener("keydown", alKeydown);
  };
}
