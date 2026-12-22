# Nice Panel Control

Sistema de control para cibercafé de **Nice Photo Store**. Fase 1: prototipo
visual ejecutable del panel administrativo (Tauri 2 + TypeScript) con **datos
simulados** y la función de tarifa en Rust con pruebas.

> Marca provisional: el logo (esfera blanca con bandas naranja y azul) vive en
> `apps/panel/src/assets/marca-provisional.svg` y se sustituirá por el logo
> oficial. Ver `DOCS/informe-marca.md`.

## Regla de tarifa

- 250 VES por cada bloque de 15 minutos.
- 5 minutos de tolerancia por bloque: el bloque N cubre hasta
  `N*15 + 5` minutos → **20, 35, 50, 65, 80…**
- Ejemplos: 15, 16, 20 → 250 | 21, 26, 30, 35 → 500 | 36, 50 → 750 | 60, 65 → 1.000.
- Sesión iniciada: mínimo 250 VES. Sin sesión: 0 VES.
- Importes en enteros (u32), nunca floats.
- Tarifa, tolerancia y mínimo son configurables.

La fórmula vive en **`crates/tarifa`** (`ciber-tarifa`), sin dependencias del
sistema. El panel de demo la consume vía el comando Rust `tarifa_demo` cuando
corre dentro de Tauri, y usa un espejo TS idéntico si se abre en navegador.

## Comandos — Linux (Fedora, equipo de desarrollo)

Dependencias del sistema (una vez; requiere sudo):

```bash
sudo dnf install -y webkit2gtk4.1-devel gtk3-devel libsoup3-devel \
  javascriptcoregtk4.1-devel librsvg2-devel libappindicator-gtk3-devel patchelf
```

Pruebas de tarifa (Rust):

```bash
cargo test -p ciber-tarifa
```

Prototipo del panel (modo desarrollo):

```bash
cd apps/panel
npm install
npm run tauri dev
```

Compilar el panel (Linux, binario):

```bash
cd apps/panel
npm run tauri build -- --no-bundle
```

### Si `npx tauri` dice `No such file or directory`

El CLI de npm es un enlace al entorno de Node; si tu shell no tiene el nodo
del PATH original, ejecútalo por ruta absoluta:

```bash
/tu/ruta/a/node /tu/ruta/a/npm-cli.js exec -- tauri build
```

## Comandos — Windows (destino final, x64)

Requisitos: Rust stable MSVC (`rustup`), Node 22 LTS, y **WebView2** (el
instalador NSIS lleva el instalador offline de WebView2 embebido con `webviewInstallMode: offlineInstaller`; si WebView2 ya está instalado, Windows lo reutiliza).

En PowerShell, desde la raíz del repo:

```powershell
cargo test -p ciber-tarifa

cd apps/panel
npm ci
npm run build
npx tauri build --target x86_64-pc-windows-msvc --bundles nsis
```

Salidas esperadas:
- Instalador: `apps/panel/src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/Cyber Control_0.1.0_x64-setup.exe`
- App: `apps/panel/src-tauri/target/x86_64-pc-windows-msvc/release/cyber-control-panel.exe`

En la fase 2 se añaden `ciber-servidor.exe` y `ciber-agente.exe` (crates
`servidor` y `agente`, hoy solo esqueletos). El flujo también está en
`.github/workflows/windows.yml` para compilar en CI Windows.

**Nota honesta:** este prototipo se compiló y probó en Linux (Fedora). El
artefacto Windows no se ha compilado ni ejecutado en una máquina Windows en
esta fase.

## Qué es y qué NO es (fase 1)

Sí:
- Cuadrícula PC-01…PC-04 con estado, temporizador, monto y acciones de demo.
- Navegación Panel / Historial / Configuración.
- Temporizadores independientes por PC, tarifa y tolerancia editables.
- Confirmación antes de finalizar; historial en memoria/localStorage de demo.

No (todavía):
- Servidor LAN, SQLite, agentes de clientes, conexión real, cobros reales.
- Integración con Saint, caja o facturación: solo se muestra el monto a cobrar.

## Marca y pantalla de carga

- Identidad: blanco, naranja y azul; barra lateral blanca; splash ligero con
  SVG animado por CSS y estados reales (Iniciando → Conectando → Listo).
- Sin video ni recursos externos; funciona sin internet.
- Detalle y capturas: `DOCS/informe-marca.md`.

## Estructura

Ver [`DOCS/estructura.md`](DOCS/estructura.md), las pruebas manuales en
[`DOCS/pruebas-manuales.md`](DOCS/pruebas-manuales.md) y las capturas de
referencia a 1366×768 y 1920×1080 en `DOCS/`.

## Estado verificado (fase 1)

- `cargo test -p ciber-tarifa`: 18 pruebas en verde (limites 20/21, 35/36,
  50/51, 65/66; tarifa, tolerancia y minimo configurables; sin sesion = 0;
  minimo 250; saturacion; formato; JSON entero).
- `npm run build` (tsc + vite): sin errores.
- `tauri build --no-bundle` (Linux/Fedora): binario release compilado y
  ejecutado en el escritorio; capturas a 1366x768 y ~1920x1080 revisadas.
- Pendiente y NO verificado: instalador NSIS `.exe` en Windows (fase de
  empaquetado Windows, ver `.github/workflows/windows.yml`).
