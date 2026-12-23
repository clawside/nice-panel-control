# Fase 7 — Catálogo XLSX y escaneo de códigos de barras

**Alcance**: el módulo de cuentas de consumo se amplía para registrar productos con un lector
de códigos de barras, usando un catálogo importado desde Excel en la PC principal. No se
conecta a la base cerrada de Saint ni se modifica; Saint sigue siendo el sistema de cobro.

Sin dependencias externas de Excel: el servidor lee `.xlsx` con la biblioteca nativa
`calamine` (Rust). Todo es LAN, sin internet.

---

## 1. Catálogo local (servidor de la PC principal)

| Pieza | Detalle |
|---|---|
| Archivo | `catalogo.xlsx` junto a la base (`C:\NicePanel\catalogo.xlsx`), configurable con `--catalogo <ruta>` y en Configuración → Catálogo |
| Sondeo | El servidor revisa el archivo cada 10 s (`--catalogo-sondeo-seg`, 0 lo desactiva) y, si cambió el SHA-256, valida e importa **de forma atómica** |
| Plantilla | Se genera/descarga la plantilla XLSX con 3 productos de ejemplo: `DOCS/catalogo-plantilla.xlsx`; botón «Descargar plantilla» en Configuración |
| Columnas | Se detectan por encabezado (Código / Descripción / Precio). En Configuración → Catálogo se puede fijar número de columna (1 = primera) si el Excel real tiene otros encabezados |
| Validación | Código como **texto** (ceros iniciales preservados), duplicados rechazados, precio entero ≥ 0, descripción no vacía, filas inválidas reportadas con número de fila y motivo; el archivo válido se aplica solo si la validación no deja el catálogo inválido |
| Conservación | Si el archivo está dañado, incompleto o bloqueado por Excel, se **conserva el último catálogo válido** y se informa el motivo |
| Precios | Un precio nuevo solo afecta a consumos posteriores: cada línea de consumo conserva el precio con el que se agregó |
| Operación | Solo el servidor de la PC principal lee el Excel; las dos cajas consultan y usan la misma versión por la API LAN (`/api/v1/catalogo…`) |
| Modelo | Migración 3: `catalogo`, `catalogo_estado` (ruta, SHA, fecha, productos, errores, mapeo), `consumos.codigo`, tabla `escaneos` para idempotencia |

**Cómo reemplazar el catálogo**

1. Prepara un Excel con columnas `Código`, `Descripción`, `Precio (Bs.)` (puedes partir de la plantilla).
2. Cópialo como `catalogo.xlsx` en `C:\NicePanel\` (la carpeta que muestra Configuración → Catálogo) reemplazando el anterior. Si Excel lo tiene abierto, guárdalo/ciérralo antes.
3. En ≤ 10 s el servidor lo detecta e importa solo; el estado de Configuración muestra fecha, cantidad de productos y errores. Para hacerlo al instante: **Configuración → Catálogo → «Actualizar catálogo»** (o «Reimportar forzado»).
4. Si los encabezados son distintos, ajusta los números de columna y pulsa «Importar catálogo».

## 2. Escaneo de productos (panel lateral de una sesión activa)

- Campo **«Escanear código»** con foco automático al abrir el panel lateral; compatible con
  lectores USB que emulan teclado y terminan con Enter (sin drivers).
- Al escanear: coincidencia exacta del código → agrega el producto con descripción y precio,
  muestra confirmación verde («Café · Bs. 120 · 000200»). Escaneos adicionales **incrementan
  una unidad**; si el precio cambió, se agrega una línea separada.
- Código inexistente → «Producto no encontrado» + búsqueda manual por código o descripción
  (insensible a mayúsculas y acentos: «cafe» encuentra «Café»). No se inventan precios ni se
  registran productos inexistentes.
- Las teclas solo se atienden dentro del panel de cuenta (evento sobre `[data-escaner-input]`);
  no hay captura global del teclado.
- Reintentos de red: cada escaneo lleva `idempotency_key`; la tabla `escaneos` devuelve
  `repetida: true` sin duplicar. Escaneos repetidos intencionales (clave nueva) sí incrementan.
- Los consumos ya marcados como pagados en Saint no se modifican por escaneo; el subtotal, total
  y saldo pendiente se actualizan de inmediato.
- La tarjeta de la PC muestra el indicador discreto de consumo y saldo (ya existente).

## 3. API nueva

- `GET /api/v1/catalogo` — estado (ruta, fechas, productos, errores, mapeo, archivo, sha).
- `POST /api/v1/catalogo` — guardar ruta/mapeo; con `importar: true` importa (solo admin).
- `POST /api/v1/catalogo/actualizar?forzar=1|0` — «Actualizar catálogo» manual.
- `GET /api/v1/catalogo/plantilla` — descarga la plantilla XLSX.
- `GET /api/v1/catalogo/producto/{codigo}` — un producto.
- `GET /api/v1/catalogo/buscar?q=…&limite=…` — búsqueda manual (código o descripción).
- `POST /api/v1/cuentas/{sesion_id}/escanear` — `{codigo, idempotency_key}` → `{encontrado, producto, cuenta, repetida, incrementado, aviso}`.

## 4. Panel (Tauri 2)

- Comandos Tauri: `panel_catalogo_estado`, `panel_catalogo_configurar`,
  `panel_catalogo_actualizar`, `panel_catalogo_plantilla`, `panel_catalogo_buscar`,
  `panel_escanear`.
- `cuenta-panel.ts`: bloque del escáner + confirmación/no encontrado + búsqueda manual +
  chip de código en cada línea.
- `config-real.ts`: sección **Catálogo de productos (Excel)** (estado, ruta, mapeo, importar,
  actualizar, forzar, plantilla, refrescar; errores por fila).
- Integración del **tema claro / oscuro / sistema** (merge de `feature/dark-mode`): los
  componentes nuevos usan solo tokens CSS, por lo que se ven en ambos temas.

## 5. Pruebas ejecutadas

### Servidor (Rust, en Windows real — `cargo test`)

| Suite | Resultado |
|---|---|
| `ciber-servidor --lib` (incluye `catalogo::tests_escaneo`, 13) | **43 passed, 0 failed** |
| `ciber-servidor --test api` (incluye las 2 HTTP de catálogo/escaneo) | **16 passed, 0 failed** |
| `cargo test --workspace` | **106 passed, 0 failed** (agente 6, protocolo 3, servidor 43+16, tarifa 35, panel 3) |

Casos cubiertos por las pruebas de catálogo/escaneo: ceros iniciales (`000101`), escaneo
múltiple e incremento, reintento con la misma clave (idempotente), producto desconocido sin
tocar la cuenta, cambio de precio durante la sesión (línea separada y conservación del precio
anterior), archivo dañado conserva el catálogo, persistencia tras reabrir la base sin perder
consumos, plantilla XLSX (ZIP `PK`, `spreadsheetml`), mapeo de columnas, línea pagada no se
modifica al escanear.

### E2E real por HTTPS contra el servidor de Katana (Windows 11)

`E2E_ESCANEO_OK`:

1. login ok
2. iniciar sesión PC-01 → `ses-be304d7d2f145d0a`
3. escanear `000101` → encontrado, «Agua mineral 500 ml», Bs. 50, subtotal 50
4. escanear `000101` de nuevo → incrementa, cantidad 2, subtotal 100
5. mismo escaneo con **misma** clave → `repetida = true`, sigue cantidad 2
6. escanear `999999` → «Producto no encontrado», subtotal intacto
7. búsqueda manual «agua» → encuentra `000101`
8. se escribe un `catalogo.xlsx` nuevo con `000101` a 70 y `000200` Café 120 y se copia a Katana → el sondeo lo detecta solo
9. catálogo: 3 productos; `000101` ahora precio 70
10. escanear `000101` → nueva línea a 70, quedan `2×50` + `1×70`, subtotal 170
11. escanear `000200` → Café Bs. 120, subtotal 290
12. finalizar → cuenta final: total Bs. 540 (250 cyber + 290 productos), saldo 540, consumos `[(000101, 2, 50), (000101, 1, 70), (000200, 1, 120)]`
13. nueva sesión en la misma PC → 0 consumos, sin arrastre

### Prueba funcional de la interfaz (Chromium headless + CDP contra el servidor real)

`test_catalogo_ui.mjs` → **`CATALOGO_UI_TEST_OK`**:

- login real, PC-01 «En uso», panel lateral abierto con **foco en «Escanear código»**
- escanear `000101` con Enter → confirmación visible y línea con código
- escanear `999999` → «Producto no encontrado» y campo de búsqueda
- búsqueda «cafe» → 1 resultado («Café») y clic en resultado → agregado (subtotal)
- sección Catálogo en Configuración presente con productos y fecha
- cambio a **tema oscuro** (selector de Configuración): `data-tema=oscuro`, fondo `rgb(17, 24, 39)`; panel, cuenta y config legibles en oscuro
- vuelta a claro, finalizar sesión correctamente

Capturas (en `DOCS/`):
`captura-escaner-claro.png`, `captura-escaner-noencontrado.png`, `captura-catalogo-claro.png`,
`captura-catalogo-oscuro.png`, `captura-panel-oscuro.png`, `captura-escaner-oscuro.png`.

## 6. Pendiente / no verificado

- Prueba del **cliente Windows 10 real** con la VM `NicePanel-PC01` (Hyper-V en Windows 11):
  pendiente de que Enyer reinicie Windows y aporte la ISO oficial de Windows 10. Kit en
  `/root/vm-kit/` (scripts `01-crear-vm.ps1`, `02-instantaneas.ps1`, `03-pruebas-red.ps1`) e
  informe `INFORME-VM-WINDOWS.md`.
- Reempaquetado del instalador NSIS del panel con los cambios de esta fase (el `cargo build`
  y el `dist` se compilaron, pero no se generó el instalador).
- El instalador del panel administrativo de Windows se probará aparte.
- Pruebas en dos cajas simultáneas (dos paneles contra el mismo servidor) verificadas por API
  y pruebas de servidor; la prueba visual simultánea de dos instancias del panel no se ejecutó.
