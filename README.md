# Nice Panel Control

Sistema de control de sesiones para las computadoras de **Nice Photo Store**
(4 PC clientes Windows 10 + 2 PC administrativas, una LAN, sin internet).
Saint cobra/factura **fuera** del sistema: aquí solo se controlan sesiones y se
muestra el importe a cobrar.

> Marca provisional: logo SVG de esfera blanca con bandas naranja y azul en
> `apps/panel/src/assets/marca-provisional.svg` (sustituible por el oficial).
> Ver `DOCS/informe-marca.md`.

## Arquitectura (3 componentes)

| Componente | Crate / app | Dónde corre |
|---|---|---|
| `ciber-servidor` | `crates/servidor` | PC administrativa **principal** (SQLite + API TLS) |
| `nice-panel-control` | `apps/panel` (Tauri 2 + TS) | Principal **y** secundaria (cliente del servidor) |
| `ciber-agente` | `crates/agente` | Cada PC cliente (heartbeat ligero, sin WebView) |

Común: `crates/protocolo` (DTOs v1) y `crates/tarifa` (regla de cobro en Rust).
Todo funciona en LAN sin internet: el servidor usa TLS con certificado
autofirmado y panel/agente **fijan la huella SHA-256** (opción A). El panel
tiene **modo demo** separado y etiquetado; el modo real es el por defecto.

## Regla de tarifa

- 250 VES por bloque de 15 min; tolerancia 5 min → el bloque N cubre hasta
  `N*15+5` (20, 35, 50, 65…). 20:00 → 250; 20:01 → 500; 35:00 → 500;
  35:01 → 750; 65:00 → 1.000; 65:01 → 1.250.
- Sesión activa: mínimo 250; sin sesión: 0. Enteros (u32), nunca floats.
- El servidor es la autoridad: congela la tarifa al iniciar la sesión y
  calcula con `crates/tarifa`.

## Estado de las fases

| Fase | Contenido | Estado |
|---|---|---|
| 1 | Marca, splash, tarifa Rust, prototipo visual | Completa |
| 2 | Protocolo, SQLite (WAL/FK/migraciones), auth Argon2, API Axum TLS+huella, sesiones idempotentes, reloj monotónico, barrido | Completa |
| 3 | Agente Rust: heartbeat, backoff, enrolamiento, pinning TLS | Completa |
| 4 | Panel conectado: cliente TLS en Rust, modo real/demo separado, UI real, historial, tarifa, respaldo | Completa |
| 5 | Instaladores/scripts Windows, workflow corregido, documentación | Este bloque |

**PENDIENTE (sin Windows 10 real):** ver `DOCS/INSTALACION-WINDOWS.md` §9 y
`DOCS/PRUEBAS.md`. No se declara probado nada de Windows 10.

## Comandos — Linux (Fedora, desarrollo)

```bash
sudo dnf install -y webkit2gtk4.1-devel gtk3-devel libsoup3-devel \
  javascriptcoregtk4.1-devel librsvg2-devel libappindicator-gtk3-devel patchelf

cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check

cd apps/panel && npm ci && npm run build && npx tsc --noEmit

# Servidor + agente (prueba local)
cargo build -p ciber-servidor -p ciber-agente
NICEPANEL_ADMIN_PASSWORD=clave-fuerte-1 ./target/debug/ciber-servidor \
  --db /tmp/np.db --listen 127.0.0.1:8790 --dev-insecure
bash scripts/smoke-servidor.sh

# App Tauri
npx tauri build --no-bundle
```

Prueba headless de la UI: `node apps/panel/test_ui.mjs` (usa Chromium del
sistema vía CDP; ver el script).

## Comandos — Windows 10 x64 (destino)

Instala Rust MSVC + Node 22 LTS + Visual Studio Build Tools C++. En PowerShell:

```powershell
cargo test --workspace
cd apps\panel
npm ci
npm run build
npx tauri build --target x86_64-pc-windows-msvc --bundles nsis
cd ..\..
cargo build --release --target x86_64-pc-windows-msvc -p ciber-servidor -p ciber-agente
```

Salidas (el `target/` del workspace está en la **raíz**):

- `target\x86_64-pc-windows-msvc\release\bundle\nsis\Nice Panel Control_0.1.0_x64-setup.exe`
- `target\x86_64-pc-windows-msvc\release\nice-panel-control.exe`
- `target\x86_64-pc-windows-msvc\release\ciber-servidor.exe`
- `target\x86_64-pc-windows-msvc\release\ciber-agente.exe`

El mismo flujo está en `.github/workflows/windows.yml` y en
`DOCS/INSTALACION-WINDOWS.md`.

## Estructura

```
cyber-control/
├── Cargo.toml/Cargo.lock      workspace (target/ en la raíz)
├── crates/tarifa/             ciber-tarifa (regla de cobro, 35 tests)
├── crates/protocolo/          ciber-protocolo (DTOs API v1)
├── crates/servidor/           ciber-servidor (Axum + SQLite + TLS)
├── crates/agente/             ciber-agente (heartbeat + TLS pinning)
├── apps/panel/                Tauri 2 + TypeScript (modo real y demo)
├── scripts/windows/           instalar-servidor.ps1, instalar-agente.ps1
├── scripts/smoke-servidor.sh  prueba local del binario
├── .github/workflows/windows.yml
└── DOCS/                      INSTALACION-WINDOWS, PRUEBAS, capturas, informes
```

## Pruebas (último run en Fedora)

- `cargo test --workspace`: tarifa 35, protocolo 3, servidor 36 (21 unit +
  15 integración), agente 6, panel 2.
- `clippy -D warnings` y `fmt --check`: limpios.
- `npx tsc --noEmit`, `npm run build`: OK.
- UI headless (`test_ui.mjs`): `UI_TEST_OK` (flujo real completo + demo).
- Smoke del binario: `SMOKE_OK`; agente TLS con huella: `EnLinea`; huella
  incorrecta: rechazada.
- **No verificado:** instalación, red LAN real y uso en Windows 10.

Ver `DOCS/PRUEBAS.md` y `DOCS/INSTALACION-WINDOWS.md`.
