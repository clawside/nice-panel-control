# Ajustes de fase 1 — informe (antes de fase 2)

Fecha: 2026-12-22. No se empezó la fase 2 ni los agentes. Todo el trabajo se
hizo en la PC del usuario (Fedora, `~/proyectos/cyber-control`); el VPS solo
tiene una copia de fuentes/DOCS.

## 1. Video provisional en el splash

- Asset local: `apps/panel/src/assets/intro-marca-4s.mp4` (85 KB, H.264 sin
  audio, 720×406, **4.0 s exactos**, recortado del MP4 original de 10 s y
  silenciado con `-an`, reencodeado a CRF 26 con `faststart`).
- El `<video>` es `muted playsinline preload="auto"` y **solo se muestra si
  emite `playing`**. Si falla (error, autoplay bloqueado, códec ausente) o no
  arranca en 4.6 s, se descarta y queda el **SVG animado con CSS** (respaldo),
  que ya estaba.
- **No bloquea el arranque**: la carga real (tarifa desde Rust) corre aparte y
  el splash se oculta en cuanto termina (~1 s); si el video sigue, se corta.
- Verificado en el escritorio (Hyprland/Fedora): el splash muestra la esfera
  3D del render (no el SVG plano). Captura: `DOCS/captura-splash.png`.
- `NICE_PANEL_QA_SPLASH_MS` sigue siendo solo para fotografiar el splash
  (0 por defecto).

## 2. Estados honestos en fase 1

- Se eliminó "Conectando al servidor" del splash: ahora son
  **Iniciando aplicación → Preparando panel (modo demo, sin servidor) →
  Listo · modo demo**.
- El encabezado del panel mantiene `Servidor · demo sin conexión`,
  `Datos simulados`, el banner "Modo demo" y el pie "PROTOTIPO · FASE 1 ·
  Datos simulados · sin servidor". Nada afirma conexión real.
- "Continuar en modo local" en el error del splash también es coherente
  (no hay servidor al cual volver en fase 1).

## 3. WebView2 offlineInstaller

- `apps/panel/src-tauri/tauri.conf.json` →
  `bundle.windows.webviewInstallMode: { "type": "offlineInstaller" }`
  (era `embedBootstrapper`). Con esto Tauri embebe el instalador offline de
  WebView2: la PC sin internet puede instalar.
- Se conserva `bundle.targets: ["nsis"]` y el build `x86_64-pc-windows-msvc`
  (64 bits) en `.github/workflows/windows.yml`.
- Si WebView2 ya está instalado en Windows, el instalador lo reutiliza (no
  fuerza reinstalación).
- También se añadió `media-src 'self' blob:` al CSP para que el `<video>` se
  reproduzca en producción sin abrir la política.

## 4. Pruebas de tarifa (se conservan todas + nuevas)

`cargo test -p ciber-tarifa`: **27 passed, 0 failed** (antes 18).

Nuevas pruebas en segundos (`calcular_segundos` / `importe_segundos`, API
nueva en Rust con espejo TS `calcularSegundos`):

- `segundos_limite_20_00`: 1200 s = 1 bloque = 250 VES.
- `segundos_limite_20_01`: 1201 s = 2 bloques = 500 VES.
- `segundos_limite_35_00`: 2100 s = 2 bloques = 500 VES.
- `segundos_limite_35_01`: 2101 s = 3 bloques = 750 VES.
- `segundos_por_minuto_no_cobra`: 5:00, 15:00 = 250; 30:00 = 500 (bloque 2).
- `segundos_sin_sesion_y_minimo`, `segundos_configurables`,
  `segundos_satura_sin_overflow`, `segundos_coincide_con_minutos_en_limites`.

La UI usa `calcularSegundos` con la diferencia real en segundos (no redondea
a minutos), y el comando Tauri `tarifa_demo_segundos` expone la misma función
de Rust. La tarifa sigue siendo por bloques de 15 min con 5 de tolerancia,
no por minuto.

## 5. Capturas nuevas 1366×768 + 1920

- `DOCS/captura-1366x768.png` — panel con marca nueva, sin cursor.
- `DOCS/captura-1920x1080.png` — panel a ~1800×1000 en pantalla 1920×1080.
- `DOCS/captura-splash.png` — splash con el video (esfera 3D), estado
  "Listo · modo demo".

## 6. CI de Windows — NO ejecutado

- El repo no tiene remoto en GitHub: el usuario `clawside` autentica por SSH
  pero `clawside/nice-panel-control` **no existe** y no hay token/`gh` para
  crearlo por API (la API anónima devuelve 401).
- El repo local ya está en `main` con el commit de los ajustes; `origin` apunta
  a `git@github.com:clawside/nice-panel-control.git`.
- Para ejecutar el CI: crear el repo vacío en GitHub
  (`https://github.com/new`, nombre `nice-panel-control`, sin README) y hacer
  `git push -u origin main`; el workflow `windows.yml` corre solo
  (`workflow_dispatch` o push) y deja el artefacto
  `nice-panel-control-windows` con `*.exe` NSIS y `nice-panel-control.exe`.
- **No hay instalador descargado ni probado en Windows 10**: estado
  **pendiente**, no aprobado.
