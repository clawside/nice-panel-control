# MASTER_PLAN — Nice Panel Control

> Estado al 2026-12-22 (tarde): **fases 1–5 implementadas**. Todo lo verificado
> se corrió en la laptop Fedora vía SSH. **Windows 10 real sigue PENDIENTE**
> (ver `DOCS/INSTALACION-WINDOWS.md` §9 y `DOCS/PRUEBAS.md`).

## Implementado vs pendiente

| Fase | Qué | Estado |
|---|---|---|
| 1 | Marca, splash con MP4, tarifa Rust, prototipo visual | Completa |
| 2 | `crates/protocolo` + `crates/servidor`: SQLite (WAL, FK, migraciones), Argon2, API Axum v1, TLS autofirmado con huella (A), sesiones idempotentes, índice único de sesión abierta por PC, tarifa congelada, reloj monotónico + barrido (acredita / interrumpe) | Completa |
| 3 | `crates/agente`: heartbeat, backoff exponencial, `Nucleo`, enrolamiento admin (`/agente/enrolar`), pinning TLS por huella SHA-256 | Completa (bloqueo de sesión Windows real: pendiente) |
| 4 | Panel conectado: `apps/panel/src-tauri/src/cliente.rs` (TLS+huella, 10 comandos), modo real por defecto + demo separado, vistas reales, confirmación, copiar monto, historial, tarifa, respaldo; reconciliación/auditoría y `VACUUM INTO` en el servidor | Completa |
| 5 | `DOCS/INSTALACION-WINDOWS.md`, `DOCS/PRUEBAS.md`, README, scripts `scripts/windows/*.ps1`, workflow Windows corregido (target real + 3 .exe), zip para compilar en Windows | Este bloque |

### Pendiente explícito (no probado / no implementado)

- **Windows 10 real**: instalación NSIS, firewall privado, LAN entre equipos,
  sesión de cliente, reinicios, desinstalación. Checklist en `DOCS/PRUEBAS.md`.
- **Bloqueo real de la sesión de Windows** por el agente: hoy la instrucción
  `Bloquear/IniciarSesion` se obedece de forma lógica; falta ventana/restricción
  nativa de sesión autorizada.
- **RAM/CPU reales** del agente en Windows: sin medir.
- **GitHub Actions** deshabilitado en la cuenta: el workflow está listo; CI
  corre cuando se reactive.
- Pruebas de integración LAN con 2 paneles + 4 agentes simultáneos y caída/reinicio
  real del servidor: solo cubierto por tests unitarios/integración de la API y
  pruebas de binario en localhost.

### Verificación última (Fedora, real)

- `cargo test --workspace`: tarifa 35, protocolo 3, servidor 36 (21 unit + 15
  integración), agente 6, panel 2 → **82 pruebas en verde**.
- `cargo clippy --workspace --all-targets -- -D warnings` y `cargo fmt --check`: limpios.
- `npx tsc --noEmit` + `npm run build`: OK (56.7 kB JS).
- `node apps/panel/test_ui.mjs`: **UI_TEST_OK** (login → estado → iniciar →
  confirmación → finalizar → historial → demo → real).
- `bash scripts/smoke-servidor.sh` (8790): SMOKE_OK.
- Binario TLS 8792 + `ciber-agente` con huella correcta: `EnLinea`; huella mala:
  `SinServidor` (pinning).
- `ciber-servidor` + agente HTTP local: tras perder latido, PC → `interrumpida`.

---

# MASTER_PLAN — Nice Panel Control (fase 1 → fases 2–5)

> Documento vivo. Estado al 2026-12-22, tras completar **fase 1** y planificar
> las fases 2–5. Este archivo se actualiza al cerrar cada fase.

## Resumen ejecutivo

Nice Panel Control (Nice Photo Store) es el sistema de control de un cibercafé
con 4 PC de clientes Windows 10 x64 (4 GB RAM), 2 PC administrativas y un
servidor central Rust + SQLite que corre en la principal y debe funcionar sin
internet. Saint factura y cobra **fuera**; este sistema solo controla sesiones
y muestra el importe (no hay caja, pagos, facturación ni integración Saint).

- **Hecho y verificado:** fase 1 (panel Tauri 2 + prototipo visual con datos
  simulados, marca Nice Panel Control, splash con video local de 4 s y
  fallback SVG, tarifa en Rust con 27 pruebas, build Linux).
- **Pendiente (planificado, aún no implementado):** fases 2–5 (servidor +
  SQLite + protocolo LAN, agente Windows, panel conectado, instaladores y
  documentación Windows).

## Línea base verificada (fase 1, 2026-12-22)

Comandos ejecutados en la laptop Fedora (`~/proyectos/cyber-control`):

| Comando | Resultado |
|---|---|
| `cargo test -p ciber-tarifa` | **27 passed, 0 failed** |
| `npx tsc --noEmit` (apps/panel) | OK |
| `npm run build` (tsc + vite) | OK |
| `cargo check -p nice-panel-control` | OK |
| `tauri build --no-bundle` (release) | binario Linux `nice-panel-control` OK |
| `cargo metadata --format-version 1 --no-deps` | `target_directory` = raíz `target/` |

No verificado: build/instalación en Windows 10 (solo CI definido; Actions está
deshabilitado por GitHub en la cuenta).

## Fases

### Fase 1 — PROTOTIPO (COMPLETA)

- Panel Tauri 2 + TypeScript/Vite, DOM/CSS a mano, SVG inline, iconos propios.
- `crates/tarifa` (`ciber-tarifa`): regla 250 Bs / 15 min / 5 min tolerancia,
  bloque N cubre hasta N·15+5 (20, 35, 50, 65…), enteros, mínimo 250,
  configurable. API en minutos y en segundos (`calcular_segundos`).
- Panel: vista Panel (cuadrícula 2×2 PC-01..PC-04), Historial, Configuración;
  temporizadores, monto en Bs., modal de confirmación, aviso demo honesto.
- Marca Nice Panel Control + splash con video local 4 s (esfera 3D), fallback
  SVG animado CSS, estados reales, sin bloquear el arranque.
- `tauri.conf.json`: NSIS x64, `webviewInstallMode: offlineInstaller`,
  CSP con `media-src 'self' blob:`.
- Capturas 1366×768 y 1920×1080 en `DOCS/`.

### Fase 2 — SERVIDOR LAN + SQLITE + PROTOCOLO (PLANIFICADO, NO IMPLEMENTADO)

Diseño decidido, a implementar en este orden:

1. **`crates/protocolo`** (serde): DTOs versionados (`ApiVersion`), tipos de
   PC, sesión, evento, tarifa, usuario, heartbeat de agente, errores tipados.
   IDs estables (uuid/ULID), fechas UTC (`chrono`), presentación en hora de
   Venezuela (America/Caracas) solo en UI.
2. **`crates/servidor`** (binario sin ventana):
   - Axum/Tokio (HTTP + WebSocket) escuchando en LAN configurable
     (`--listen 0.0.0.0:8787`), sin exponer a internet; TLS con certificado
     local y enrolamiento documentado (sin aceptar cualquier certificado).
   - SQLite embebido (`rusqlite` con `bundled`): WAL, foreign keys, busy
     timeout, migraciones versionadas, transacciones, backups consistentes
     (`VACUUM INTO` / `sqlite3 .backup`) y restauración documentada.
   - Esquema: `pcs`, `sesiones` (con `UNIQUE` parcial para una sola sesión
     activa por PC), `eventos`/auditoría, `tarifas` (histórico; la sesión
     guarda la tarifa aplicada al iniciar), `usuarios` (Argon2id; nunca texto
     plano), `agentes` (token hash propio, revocable), `config`.
   - Autoridad única de sesiones y dinero: el servidor calcula con
     `ciber-tarifa` (nunca el frontend); usa reloj monotónico durante la
     sesión y persiste duración acreditada periódicamente.
   - Idempotencia: inicio/cierre con `Idempotency-Key`/versión de sesión; si
     dos admin cierran a la vez, una transacción gana y ambos reciben el mismo
     resultado; reintentos devuelven la misma respuesta.
   - Recuperación: si se reinicia el servidor/PC o se pierde conexión, la
     sesión queda `interrumpida` con el último uso verificado; no se factura
     tiempo sin servicio; el operador reconcilia explícitamente (auditado).
     PC desconectada ≠ disponible.
3. **Autenticación/permisos**: login admin con contraseña inicial definida al
   instalar (sin credenciales por defecto), sesión con expiración, roles
   mínimo (`admin`, `agente`); el agente solo reporta su propia PC.
4. **Tarifa O(1)**: reemplazar el bucle de `crates/tarifa` por fórmula
   aritmética, validar `minutos_bloque > 0`, límites y desbordamientos, y
   añadir pruebas de 19:59/20:00/20:01/35:00/35:01/65:00/65:01/0/inactiva.

### Fase 3 — AGENTE WINDOWS (PLANIFICADO, NO IMPLEMENTADO)

- `crates/agente`: binario Rust ligero, sin WebView permanente; identidad/token
  propio por PC, heartbeat con backoff exponencial + reconexión, comandos
  confirmados (iniciar/finalizar sesión), estado local persistido.
- Bloqueo de sesión de cliente con mecanismos nativos y legítimos de Windows
  (cuenta estándar + proceso en la sesión interactiva; nunca interceptar
  credenciales, nunca eludir el inicio seguro). Servicio/instalador solo con
  autorización del administrador; sin UI en Session 0.
- Desconexión visible: mantener último estado confirmado, no iniciar sesiones
  sin autorización, política de gracia breve y recuperación local auditada.
- Medir RAM/CPU reales en Windows; si no hay Windows disponible, queda
  **pendiente** (no inventar cifras).

### Fase 4 — PANEL CONECTADO (PLANIFICADO, NO IMPLEMENTADO)

- Modo real por defecto apuntando al servidor; modo demo separado y
  etiquetado (nunca mezcla de datos). Configuración inicial: principal
  (localhost), secundaria (IP de la principal).
- Indicador de conexión real, estados Disponible/En uso/Desconectada/
  Interrumpida, temporizador y monto sincronizados por servidor (WS/polling
  con reconexión), finalización con importe definitivo antes de volver a
  disponible, botón de copiar monto para Saint.
- Historial filtrable (fecha, PC, operador) y totales como consumo
  registrado; exportación CSV si es simple.
- Configuración: tarifa (solo admin), conexión, nombres de PCs, respaldo,
  logs; quitar botones ambiguos de demo en producción.

### Fase 5 — INSTALADORES Y DOCUMENTACIÓN (PLANIFICADO, NO IMPLEMENTADO)

- Instalador NSIS del panel (WebView2 offlineInstaller, ya configurado),
  `servidor.exe` y `agente.exe` x64; scripts de instalación/servicio y
  desinstalación documentados.
- `DOCS/INSTALACION-WINDOWS.md` (principal/secundaria/clientes, puerto LAN,
  firewall privado, arranque, respaldo/restauración, IP fija/DHCP).
- Workflow Windows corrigido para publicar los tres componentes usando
  `cargo metadata --format-version 1 --no-deps` → `target_directory`.
- CI: GitHub Actions está deshabilitado por GitHub en la cuenta (2026-12-22);
  el workflow queda listo y se ejecutará cuando se reactive, o se compila en
  la PC Windows con el comando documentado.

## Árbol de archivos (fase 1, estado real)

```
cyber-control/
├── Cargo.toml / Cargo.lock          workspace Rust (target/ en la raíz)
├── crates/
│   ├── tarifa/                      ciber-tarifa (implementado, 27 tests)
│   ├── servidor/                    esqueleto (fase 2)
│   ├── agente/                      esqueleto (fase 3)
│   └── protocolo/                   esqueleto (fase 2)
├── apps/panel/
│   ├── src/{main.ts,splash.ts,estilos,lib,vistas,assets}
│   └── src-tauri/{src,tauri.conf.json,icons,capabilities}
├── DOCS/                            informes, capturas, build-windows.md
├── .github/workflows/windows.yml    CI Windows (NSIS + WebView2 offline)
└── README.md
```

## Decisiones

- Dinero siempre en enteros (`u32`); nunca `f64`; no redondear minutos antes
  de cobrar; cálculo en Rust (fuente única).
- Fórmula de bloques derivada de los ejemplos del cliente: bloque N cubre
  hasta N·15+5 (no ventana fija de 20).
- Tarifa aplicada se congela al iniciar cada sesión; cambios afectan solo
  sesiones nuevas.
- Tauri solo en el panel; servidor y agente son binarios Rust sin ventana.
- En fase 1 el panel usa `localStorage` solo como demo; en fase 4 desaparece.
- Sin telemetría, sin cloud, sin dependencias de internet en runtime.
- Seguridad: Argon2id para contraseñas, tokens de agente revocables con hash,
  TLS local, CSP estricta, `textContent` para mensajes no confiables.

## Errores corregidos en fase 1

1. **Tarifa**: `ceil(minutos/20)` no reproducía los ejemplos (36 min daba
   500). Corregido a bloque N cubre hasta N·15+5; 27 pruebas.
2. **Modal de confirmación** no aparecía: `confirmando` vivía en la vista y
   el re-render no ocurría. Movido a `EstadoApp` y añadido a la huella.
3. **Build release con dist viejo**: `tauri build` debía correr después de
   `vite build`; receta documentada.
4. **`vite-env.d.ts`**: falta de `/// <reference types="vite/client" />` y
   declaración `?raw` causaba TS2307.
5. **Marca**: textos residuales "Cyber Control" en títulos/descripciones
   corregidos; `localStorage` clave renombrada a `nice-panel-control:demo`.
6. **Splash**: "Conectando al servidor" no era honesto en fase 1 → estados
   honestos; video local 4 s con fallback; CSP `media-src` para el video.
7. **WebView2**: `embedBootstrapper` → `offlineInstaller` para instalar sin
   internet.
8. **`Cargo.lock` / nombre de crate**: tras renombrar a `nice-panel-control`
   el `main.rs` usa `nice_panel_control_lib::run()`.

## Comandos (PC Fedora de desarrollo)

```bash
cd ~/proyectos/cyber-control
cargo test -p ciber-tarifa
cd apps/panel && npm ci && npm run build
./node_modules/.bin/tauri build --no-bundle
```

## Límites y pendientes explícitos (al 2026-12-22)

- Fases 2–5 **no implementadas** en esta entrega: solo diseño en este plan.
- Windows 10 **no probado** (sin acceso a equipo Windows; Actions deshabilitado
  en la cuenta de GitHub).
- No se publicaron releases ni se activaron servicios.
