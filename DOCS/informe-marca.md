# Informe — cambio de marca a Nice Panel Control (Nice Photo Store)

Fecha: 2026-12-22. Cambio **solo de identidad visual**; se conservan funciones,
reglas de tarifa y arquitectura. Fase 1 (prototipo con datos simulados).

## Qué cambió

| Elemento | Antes | Ahora |
|---|---|---|
| Nombre visible / `<title>` / ventana | Cyber Control | **Nice Panel Control** (subtítulo Nice Photo Store) |
| Barra lateral | Azul marino oscuro | **Blanca** con filete naranja→azul, logo de esfera, acento naranja en la sección activa |
| Ventana Tauri (`productName`/`title`) | Cyber Control | **Nice Panel Control** |
| Identifier | `store.inversionesjorrod.cybercontrol` | `store.nicephotostore.nicepanelcontrol` |
| Paquete Rust/panel | cyber-control-panel | nice-panel-control |
| Icono de la app | monitor azul | esfera blanca con bandas naranja y azul (provisional) |
| Splash | no existía | **pantalla de carga ligera** con logo, nombre y estados reales |
| Pie de página | Cyber Control | Nice Panel Control |

No se tocaron: tarifa (`crates/tarifa`, 18 pruebas), historial, configuración,
lógica de sesiones, cálculo de bloques, el texto "A cobrar en Saint" ni los
nombres de equipo "CybeRetail W10" (son datos, no marca).

## Marca provisional

- Archivo: `apps/panel/src/assets/marca-provisional.svg` (esfera blanca +
  bandas naranja `#f97316` y azul `#1d4ed8`; comentario en el propio SVG que
  advierte que es provisional).
- Acceso centralizado en `apps/panel/src/lib/marca.ts` (`cargarLogo()`,
  `MARCA_APP`, `MARCA_TIENDA`). Sustituir el SVG por el logo oficial no
  requiere tocar código; también se reutiliza en el splash y en la barra.
- **No se presenta como logo oficial**: en el splash dice *"Marca provisional ·
  se sustituirá por el logo oficial"*.

## Pantalla de carga (splash)

- Archivo: `apps/panel/src/splash.ts` + `src/estilos/splash.css`.
- **Sin video ni recursos externos**: SVG animado con CSS (`@keyframes`,
  respeta `prefers-reduced-motion`).
- Estados reales: **Iniciando aplicación → Conectando al servidor → Listo**,
  con barra de progreso y porcentaje.
- **No bloquea el arranque**: la app se pinta debajo de inmediato y el splash
  desaparece en cuanto termina la carga real (consulta de tarifa a Rust vía
  `tarifaDelBackend()`); no espera ninguna animación.
- **Errores claros**: si la carga falla, muestra tarjeta de error roja con
  "No se pudo conectar al servidor", detalle y botones *Reintentar* /
  *Continuar en modo local*.
- Funciona **sin internet**: todo es local (SVG inline, CSS, sin fuentes ni
  imagenes remotas).
- Variable de QA: `NICE_PANEL_QA_SPLASH_MS=<ms>` (por defecto 0, solo existe
  para poder fotografiar el splash en pruebas; no afecta el uso normal).

## Verificación (en Linux/Fedora, equipo de desarrollo)

- `cargo test -p ciber-tarifa`: **18 passed, 0 failed** (sin cambios en la
  fórmula: 250/500/750/1000, límites 20/21, 35/36, 50/51, 65/66, etc.).
- `npm run build` (tsc + vite): OK; el binario release `nice-panel-control`
  compila con Tauri 2 (`tauri build --no-bundle`).
- **Prueba funcional headless (Chromium sobre `dist/`)**: verificó marca, título,
  navegación, iniciar/finalizar, confirmación (modal, cancelar, confirmar),
  historial, tarifa configurable y reinicio. Resultado: todo OK.
- **Bug encontrado y corregido durante la verificación**: el modal de
  confirmación de finalizar no se mostraba porque el estado `confirmando`
  vivía dentro de la vista y `refrescar()` no repintaba sin cambio de huella.
  Se movió `confirmando` a `EstadoApp` (no se persiste) y la huella lo incluye.
  Con el fix: modal visible, cancelar mantiene la sesión, confirmar finaliza,
  agrega al historial y deja la tarjeta en Disponible/Bs. 0.
- Clave de `localStorage` de la demo renombrada a `nice-panel-control:demo`
  para no arrastrar el estado de la marca anterior.

## Capturas

- `DOCS/captura-splash.png` — splash en estado "Listo 100 %" (QA con retardo
  ampliado; en uso normal dura < 1 s).
- `DOCS/captura-1366x768.png` — panel a 1366×768 con la marca nueva.
- `DOCS/captura-1920x1080.png` — panel a ~1920×1080 con la marca nueva.

## Windows 10 — honestidad

- El código es multiplataforma (Tauri 2 + Rust + TS). El workflow
  `.github/workflows/windows.yml` compila en `windows-latest` el panel NSIS
  con WebView2 `offlineInstaller` embebido (instala sin internet; si ya hay WebView2, se reutiliza).
- **No se ha compilado ni ejecutado en una máquina Windows 10 en esta sesión**
  (solo se compiló y probó en Linux/Fedora, que fue el equipo disponible).
  No se afirma que la marca se haya visto funcionando en Windows.
- Para verificarlo: ejecutar `npx tauri build --target x86_64-pc-windows-msvc
  --bundles nsis` en Windows (o el workflow) e instalar; luego abrir la app,
  ver el splash con el logo provisional y la ventana titulada "Nice Panel
  Control".
