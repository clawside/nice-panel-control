# Fase 8 — Rediseño UI/UX (identidad visual premium)

**Alcance**: solo frontend del panel (`apps/panel/src/**`, `apps/panel/index.html`). No se tocó
Rust, la API, la base de datos, la tarifa, la lógica de negocio, los modos real/demo ni las
dependencias (`package.json` intacto). Todo offline.

## Identidad visual

| Elemento | Valor |
|---|---|
| Azul eléctrico | `#1677FF` (acento principal, foco, estado activo) |
| Naranja | `#FF7919` (marca, importes, saldo) |
| Fondo oscuro | `#090F1C` |
| Superficies oscuro | `#111D30` |
| Texto principal oscuro | `#F5F7FA` (secundario `#9FB0C9`) |
| Tipografía | `"Inter", "Segoe UI Variable Text", "Segoe UI", system-ui…` (local, sin descargas) |
| Números | `font-variant-numeric: tabular-nums` en cronómetros y montos |

Tokens centralizados en `src/estilos/base.css` (`:root` y `[data-tema="oscuro"]`); el tema
claro/oscuro/sistema sigue en `lib/tema.ts` con `localStorage["nice-panel-tema"]` y
`documentElement.dataset.tema`. La paleta se aplica en ambos temas.

## Qué cambió

- **Barra lateral plegable**: botón en la marca + `Ctrl+B`, estado en `localStorage`
  (`nice-panel-barra`); plegada muestra iconos centrados.
- **Encabezado**: servidor conectado, usuario/rol, última sincronización, tema activo y reloj.
- **Resumen superior**: KPIs de disponibles, activos, desconectadas y monto acumulado.
- **Cuadrícula 2×2** con monitor CSS por estación (número + pantalla por estado),
  cronómetro grande, importe en Bs., chips de tarifa, indicador de consumo/saldo y acciones
  contextuales (iniciar, finalizar, cuenta de consumo, copiar monto).
- **Panel lateral de consumo** (sin abandonar el panel): escáner con foco, líneas con código,
  pagos Saint, correcciones, historial de cambios, saldo.
- **Historial**: filtros y búsqueda en la UI (texto, PC, estado, fecha) sobre lo cargado, sin
  cambios de API; estado «Sin resultados»; también en modo demo.
- **Configuración por categorías**: Tarifa, Catálogo XLSX, Apariencia, Conexión y respaldo
  (todas las secciones se renderizan para conservar selectores de las pruebas).
- **Atajos**: `1–4` seleccionan PC, `Enter` inicia, `F` finaliza, `C` abre cuenta, `Esc` cierra
  modal/panel, `Ctrl+B` pliega la barra; ignorados dentro de formularios y con modal abierto.
  Documentados en el pie.
- **Login, splash, modales y errores** rediseñados; el splash aplica el tema antes de pintar
  (sin destello blanco). Login con Enter y huella en monoespaciada.

## Verificación

- `npx tsc --noEmit` → OK (`TSC_EXIT=0`).
- `npm run build` (Vite) → OK.
- `cargo build --release --target x86_64-pc-windows-msvc -p nice-panel-control` → OK (6m58s).
- `cargo test --workspace` → 106 pruebas en verde (sin cambios de Rust en esta fase).
- Pruebas headless contra el servidor real de Katana (Chromium + CDP, viewport 1366×768):
  - `test_ui.mjs` → **UI_TEST_OK**
  - `test_consumos_ui.mjs` → **CONSUMO_UI_TEST_OK**
  - `test_catalogo_ui.mjs` → **CATALOGO_UI_TEST_OK** (incluye login, panel con sesión en uso,
    escáner con foco, escaneo `000101`, «Producto no encontrado», búsqueda «cafe» → «Café»,
    sección catálogo, tema oscuro con fondo `rgb(9, 15, 28)`, vuelta a claro y finalizar)
  - 1366×768: `scrollHeight <= innerHeight` → **true** (sin scroll vertical, 4 tarjetas completas)

Capturas (en `DOCS/`): `captura-login.png`, `captura-panel-claro.png`,
`captura-panel-oscuro.png`, `captura-escaner-claro.png`, `captura-escaner-oscuro.png`,
`captura-escaner-noencontrado.png`, `captura-catalogo-claro.png`, `captura-catalogo-oscuro.png`,
`captura-consumo-*.png`.

## Pendiente (no verificado en esta fase)

- Prueba visual en Windows 10 real con la VM `NicePanel-PC01` (pendiente de reinicio de
  Windows 11 para Hyper-V e ISO oficial de Windows 10; kit en `/root/vm-kit/`).
- Reempaquetado del instalador NSIS (se compiló el binario, no el instalador).
- Pulido opcional detectado en revisión visual: tamaño de textos secundarios (10–11 px) y
  unificación de la etiqueta de estado «Desconectada» en tarjetas.
