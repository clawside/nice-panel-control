# PRUEBAS — Nice Panel Control

Estado al 2026-12-22 (todo ejecutado en la laptop Fedora vía SSH; **Windows 10
real: PENDIENTE**).

## Automáticas (real, último run)

| Comando | Resultado |
|---|---|
| `cargo test -p ciber-tarifa` | **35 passed** (incluye 19:59 → 250, 20:00 → 250, 20:01 → 500, 35:00 → 500, 35:01 → 750, 65:00 → 1000, 65:01 → 1250, inactiva → 0, validación) |
| `cargo test -p ciber-protocolo` | **3 passed** (serde DTOs) |
| `cargo test -p ciber-servidor` | **21 unit + 15 integración** (sesión única, idempotencia, doble cierre, tarifa congelada, estados por latido, interrumpidas, reconciliación auditada, respaldo/restauración, token admin/agente, caracteres especiales) |
| `cargo test -p ciber-agente` | **6 passed** (backoff, éxito/fallo, huella TLS) |
| `cargo test -p nice-panel-control` | **2 passed** (huella/config) |
| `cargo clippy --all-targets -D warnings` (tarifa, protocolo, servidor, agente, panel) | Limpio |
| `cargo fmt --all --check` | Limpio |
| `npx tsc --noEmit` + `npm run build` (apps/panel) | OK (dist ~56 kB JS) |
| `cargo check -p nice-panel-control` | OK |
| `node apps/panel/test_ui.mjs` (Chromium 158, headless) | **UI_TEST_OK** — formulario real → login → estado → iniciar → confirmar → finalizar → historial → modo demo → vuelta a real |
| `bash scripts/smoke-servidor.sh` (puerto 8790) | SMOKE_OK (login, iniciar, finalizar 250 Bs) |
| Binario `ciber-servidor --dev-insecure` + `ciber-agente --config` (HTTP local) | Agente `EnLinea`, sesión `Interrumpida` por barrido tras perder latido |
| Binario TLS: servidor 8792 + agente con huella correcta | `EnLinea, instruccion=Desbloquear`, exit 0 |
| Mismo agente con huella incorrecta (000…) | `SinServidor`, exit 1 (pinning funciona) |
| App Tauri en la laptop (Vite 1420 + tauri dev) | Ventana 1366×768 capturada: `DOCS/captura-fase4-panel-real.png` |

## Pruebas de UI (lo que cubre `test_ui.mjs`)

- Modo real sin sesión muestra el formulario "Conexión al servidor LAN".
- Login correcto → cuadrícula PC-01..04; PC-03 `Desconectada`.
- Iniciar PC-01 → `En uso`, monto Bs. 250.
- Finalizar → modal "¿Finalizar la sesión de PC-01?" → confirmar → 4 tarjetas + toast.
- Historial real con la sesión y Bs. 250.
- Config real: "Tarifa vigente en el servidor".
- Cambio a modo demo (etiqueta MODE DEMO / Datos simulados) y vuelta a modo real.

## Pendiente en Windows 10 real (checklist)

- [ ] Instalación NSIS sin internet (WebView2 offlineInstaller)
- [ ] Servidor: huella impresa, firewall perfil privado, tarea al iniciar sesión
- [ ] Panel secundario con IP de la principal
- [ ] Enrolar y ver PC-01..PC-04 `Disponible`
- [ ] Sesión cliente: iniciar/finalizar con importe y aparición en historial
- [ ] Apagar cliente → `Desconectada` (no Disponible); reconectar
- [ ] Reiniciar servidor a mitad de sesión → `Interrumpida`; reconciliar
- [ ] Cambio de tarifa con sesión activa (congelada la activa)
- [ ] Respaldo y restauración + `PRAGMA integrity_check`
- [ ] Bloqueo real de sesión del usuario cliente en Windows
- [ ] RAM/CPU reales del agente en reposo y en sesión
- [ ] Desinstalación de los tres componentes
- [ ] Dos paneles simultáneos y 4 agentes a la vez (prueba integración real LAN)
