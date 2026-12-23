# Fase 6 — Cuenta de consumo por sesión

**Nice Panel Control · Nice Photo Store**
Módulo de consumos por sesión sobre la arquitectura LAN existente (servidor Rust + SQLite en la PC principal, panel Tauri 2, agentes Rust). No añade inventario, facturación fiscal, pasarelas de pago ni integración automática con Saint: **solo registra y muestra el importe para cobrar manualmente en Saint**.

---

## 1. Qué se añadió

### 1.1 Servidor (`crates/servidor`)

**Migración 2** en `db.rs` (aplicada una vez, transaccional, `user_version` pasa a 2):

| Tabla | Propósito |
|---|---|
| `consumos` | Líneas de producto/servicio ligadas a **`sesion_id`** (no al usuario ni al nombre de la PC): nombre, cantidad, precio unitario, importe, estado (`pendiente` / `pagado` / `anulado`), operador y hora del alta, quién/cuándo pagó y referencia, quién/cuándo anuló y motivo, `version`, `idempotencia` única. |
| `consumos_cambios` | Auditoría de cada cambio (`agregado`, `corregido`, `anulado`, `pagado`, `pago_revertido`) con `antes` / `despues`, operador, fecha y detalle. **Nunca se borra.** |
| `pagos_sesion` | Pagos manuales registrados sobre la cuenta (cobro en Saint), con `idempotencia` única, operador y fecha. |

**Módulo nuevo `crates/servidor/src/consumos.rs`** (dominio + 9 pruebas unitarias):

- `agregar_consumo` — idempotente por `idempotency_key`; valida nombre (≤80), cantidad (1..999) y precio (1..10.000.000 Bs.); calcula importe en el servidor (enteros); rechaza agregar a una sesión ya cerrada.
- `corregir_consumo` — cambia cantidad/precio; guarda el estado anterior en la auditoría; rechaza líneas anuladas o pagadas.
- `anular_consumo` — marca `anulado` con motivo obligatorio; **no borra la línea**; deja de sumar en el subtotal.
- `marcar_pagado` / `revertir_pago` — marca una línea como pagada en Saint (operador, fecha, referencia opcional) y revierte; todo queda auditado.
- `registrar_pago` — pago manual del saldo de la sesión; idempotente; **rechaza importes mayores que el saldo pendiente** (evita cobro duplicado entre las dos cajas).
- `cuenta` — construye el resumen completo: `importe_tiempo_ves` (tarifa congelada de la sesión, nunca recalculada por el panel), `subtotal_productos_ves`, `total_ves`, `pagado_ves`, `saldo_pendiente_ves`, `resumen` corto ("3 productos · Bs. 450").
- `cuentas_historicas` — sesiones cerradas con saldo pendiente o historial de cuentas.
- `cambios_de_sesion` — auditoría filtrable por línea.

**API HTTP (`api.rs`), todas requieren token admin/operador:**

| Método y ruta | Acción |
|---|---|
| `GET  /api/v1/cuentas/{sesion_id}` | Cuenta completa de la sesión |
| `GET  /api/v1/cuentas/{sesion_id}/cambios` | Auditoría de cambios |
| `POST /api/v1/cuentas/{sesion_id}/consumos` | Agregar línea |
| `POST /api/v1/consumos/{consumo_id}/corregir` | Corregir cantidad/precio |
| `POST /api/v1/consumos/{consumo_id}/anular` | Anular (sin borrar) |
| `POST /api/v1/consumos/{consumo_id}/pagar` | Marcar pagada en Saint |
| `POST /api/v1/consumos/{consumo_id}/revertir` | Revertir pago |
| `POST /api/v1/cuentas/{sesion_id}/pagos` | Registrar pago manual del saldo |
| `GET  /api/v1/cuentas-pendientes?pendientes=1&limite=N` | Pendientes / historial de cuentas |

**Protocolo (`crates/protocolo`)**: DTOs `Consumo`, `CambioConsumo`, `PagoSesion`, `CuentaSesion`, `CuentaResp`, `CuentaHistorial` y las peticiones; importes siempre `u32` (VES enteros).

### 1.2 Panel administrativo (`apps/panel`)

- **Tarjeta de PC ocupada**: botón **«Cuenta de consumo»** que abre un **panel lateral (drawer)**; indicador discreto en la tarjeta con el resumen y el saldo (`2 productos · Bs. 130` · `Saldo Bs. 380` / `Saldada`), con color semántico.
- **Panel lateral** (`vistas/cuenta-panel.ts`):
  - formulario para agregar producto/servicio (nombre, cantidad, precio unitario en Bs.);
  - lista de líneas con estado visual (`PENDIENTE` ámbar, `PAGADO EN SAINT` verde, `ANULADO` gris), quién y cuándo lo agregó, quién y cuándo cobró, referencia;
  - acciones por línea: **Editar** (corrección inline de cantidad/precio con motivo), **Pagado** (marca pagada en Saint con referencia opcional), **Anular** (motivo obligatorio), **Revertir** (deshace el pago);
  - resumen: tiempo de uso, importe del cyber, subtotal productos, **total acumulado**, **ya pagado en Saint**, **saldo pendiente**;
  - registro de pago manual del saldo (importe + referencia opcional);
  - **historial de cambios** desplegable (auditoría).
- **Cierre de sesión**: el modal de confirmación muestra el **desglose de la cuenta** (tiempo, importe del cyber, productos, total, pagado, **saldo a cobrar**) antes de confirmar. Al finalizar, el servidor **detiene el tiempo** y congela la cuenta; el panel abre el **resumen del cierre** en el panel lateral (sesión cerrada) con el saldo final a cobrar en Saint. No se pueden agregar productos a una sesión cerrada.
- **Historial**: nueva sección **«Cuentas con saldo pendiente»** (tabla con PC/sesión, inicio, fin, tiempo, productos, total, pagado, saldo y botón «Ver cuenta» para abrir el resumen de cualquier sesión cerrada). Se carga al entrar.
- **Sin arrastre**: cada sesión tiene su propia cuenta; la siguiente sesión de la misma PC empieza sin productos.
- **Sin internet**: todo va contra el servidor LAN; el panel no calcula importes (los recibe).

**Puentes**: 9 comandos Tauri nuevos en `src-tauri/src/lib.rs` + funciones en `cliente.rs`; tipos y llamadas en `red.ts`/`real.ts`.

### 1.3 Estilos (`estilos/app.css`)

Bloque «Cuenta de consumo por sesión»: panel lateral, lista de consumos con badges de estado, resumen con jerarquía, formularios inline, historial. Respeta la paleta y tipografía existentes; sin animaciones pesadas.

---

## 2. Pruebas ejecutadas (resultados reales)

**Entorno**: Windows real (PC administrativa «katana»), Rust 1.88+, Node 26, compilación `x86_64-pc-windows-msvc`; servidor real sobre `https://…:8787` con certificado fijo (huella `9299db54…ffac3`); panel web headless en Chromium contra el servidor real.

### 2.1 Rust — `cargo test --workspace` en Windows: **94 pruebas, 0 fallos**

| Crate | Pruebas | Resultado |
|---|---|---|
| `ciber-tarifa` | **35** (incluye límites al segundo y fórmula vs barrido) | ok |
| `ciber-servidor` (lib) | **30** (21 previas + **9 nuevas de consumos**) | ok |
| `ciber-servidor` (`tests/api.rs`) | **14** (12 previas + **2 nuevas de consumos**) | ok |
| `ciber-protocolo` | 3 | ok |
| `ciber-agente` | 6 | ok |
| `nice-panel-control` | 3 | ok |
| **Total** | **91+3** | **0 failed** |

Nuevas pruebas de consumos (lib): idempotencia del alta, validaciones, corrección con auditoría sin borrar historial, anulación sin borrar y fuera del subtotal, pagar/revertir con operador-fecha-referencia, **dos cajas evitan cobro duplicado**, cierre con saldo pendiente sin arrastre a la siguiente sesión, pendientes e historial, y **tarifa original intacta (250 Bs / 15 min, 35 s → 750, 60 min → 1000)**.

Nuevas pruebas HTTP (`tests/api.rs`): `consumos_flujo_completo_http` (agregar 2 productos, repetir → `repetida`, corregir → auditoría 3 cambios, pagar línea, pago de cuenta, 409 al exceder saldo, finalizar, pendientes, nueva sesión sin consumos ni arrastre) y `consumos_requieren_token_y_persistencia`.

### 2.2 End-to-end por HTTPS contra el servidor real de Windows

- Iniciar sesión en PC-01 → **agregar Agua 2×50** → subtotal 100, resumen «1 producto · Bs. 100», total 350.
- Agregar Impresión 1×30 → subtotal 130.
- Corregir Agua a 3 → subtotal 180, saldo 430, **3 cambios en auditoría**.
- Marcar Agua pagada (ref. SAN-1) → pagado 150, saldo 280.
- Registrar pago de cuenta 100 → saldo 180.
- **Finalizar** → importe tiempo 250; cuenta cerrada: **total 430, pagado 250, saldo 180**.
- `cuentas-pendientes` lista la sesión con saldo 180.
- **Nueva sesión en la misma PC** → 0 consumos, total 250, saldo 250 (sin arrastre).
- **Reinicio del servidor Windows** (matar proceso + tarea): huella TLS igual, **19 cuentas conservadas**, la cuenta de la sesión intacta (430 / 430 / 0, 2 consumos).

### 2.3 UI headless (Chromium/CDP) contra el servidor real — `CONSUMO_UI_TEST_OK`

```
login UI: ok
panel cargó: true | login ok: true
PC-01 en uso: true
panel lateral abierto: true | panel-lateral: true
productos agregados: true | subtotal 130: true
form edición inline: true
corregido: subtotal 180: true | historial visible: true
pagado en Saint (150): true
saldo saldado: true
modal con desglose: true
cierre presenta resumen lateral: true
historial cuentas pendientes: true
CONSUMO_UI_TEST_OK
```

- `npx tsc --noEmit` (panel): **0 errores**.
- `npm run build` (Vite): OK.

### 2.4 Capturas (en `DOCS/`)

| Archivo | Qué muestra |
|---|---|
| `captura-consumo-panel.png` | Panel lateral con Agua + Impresión, subtotal 130, total 380, saldo 380, e indicador en la tarjeta. |
| `captura-consumo-edicion.png` | Corrección inline de cantidad con motivo e historial de cambios. |
| `captura-consumo-pagado.png` | Agua como **PAGADO EN SAINT** (ref. SAN-777, Bs. 150), resumen con − Bs. 150 y saldo 280. |
| `captura-consumo-cierre-modal.png` | Modal de finalización con **desglose** y saldo a cobrar. |
| `captura-consumo-cierre-resumen.png` | Resumen lateral tras cerrar: sesión cerrada, cuenta congelada, saldo final. |
| `captura-consumo-historial.png` | Historial con sección **Cuentas con saldo pendiente** (tabla + «Ver cuenta»). |

---

## 3. Cumplimiento punto por punto

| Punto pedido | Estado |
|---|---|
| 1. Botón «Cuenta de consumo» en PC ocupada + panel lateral con nombre, cantidad, precio; hora y operador | Hecho y probado (UI) |
| 2. Estado de cuenta completo; marcar pagado en Saint (operador, fecha, referencia); correcciones auditadas sin borrar | Hecho y probado (Rust + HTTP + UI) |
| 3. Cierre: resumen con desglose y saldo final; detiene tiempo sin perder cuenta; sin arrastre; pendientes e historial | Hecho y probado (E2E + UI) |
| 4. SQLite en PC principal ligado a `sesion_id`; enteros; transacciones; idempotencia; dos cajas; persistencia tras reinicio | Hecho y probado (Rust + E2E + reinicio real) |
| 5. Indicador discreto en la tarjeta; pagado/pendiente/anulado diferenciados; sin internet | Hecho y probado (UI) |
| 6. Pruebas: varios productos, corregir cantidades, pago externo, evitar doble cobro entre cajas, reinicio, cierre con saldo, nueva sesión sin arrastre, tarifa intacta | Hecho — 94 Rust + E2E + UI + reinicio |
| Sin inventario, facturación fiscal, pasarelas ni integración automática con Saint | Respetado |

---

## 4. Pendiente / no verificado

- **Windows 10 de las PC clientes reales** (4 PC con 4 GB) no se probó: todo se verificó en Windows 11 de la PC administrativa. La BD y el servidor viven solo ahí; el módulo no toca los agentes.
- **Pantalla con resolución 4:3 / 1366×768** en el panel instalado (Tauri) no se revisó visualmente tras el cambio (las capturas son del panel web a 1440×900); el CSS tiene media query para ≤720px.
- El repo GitHub (`clawside/nice-panel-control`) **no tiene estos cambios pusheados**: el `.git` no está en el VPS ni en katana tras el trabajo. Hace falta recuperar el clon y commitear.
- Las pruebas dejaron datos de ejemplo en la BD de katana (sesiones de prueba, cuentas pendientes por 380/250/180); si se quiere BD limpia para producción, hay que borrar `nice-panel.db` (y regenerar el admin).

---

## 5. Cómo se usa (resumen)

1. Enciende el servidor (`NicePanel-Servidor` en katana) y el panel.
2. Inicia sesión en una PC → botón **«Cuenta de consumo»** → agregar productos.
3. Cobra en Saint; en el panel marca líneas como **Pagado** (con referencia) o registra **pago del saldo**.
4. **Finalizar** → confirmar con desglose → el resumen queda con el saldo final; se cobra manualmente en Saint.
5. En **Historial** → «Cuentas con saldo pendiente» → «Ver cuenta» para consultar o registrar el pago después.
