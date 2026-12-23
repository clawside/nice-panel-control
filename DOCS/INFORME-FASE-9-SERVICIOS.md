# Fase 9 — Servicios nativos de Windows (NicePanelServer / NicePanelAgent / puesto)

**Alcance**: `ciber-servidor.exe` y `ciber-agente.exe` se pueden instalar como
**servicios SCM** (inicio automático, recuperación, sin consola ni sesión de
usuario). La ventana de bloqueo se movió a un componente gráfico ligero
(`nice-panel-puesto.exe`) que corre en la sesión interactiva de `Cyber` y habla
con el servicio por un **named pipe local autenticado**. Se preservan tarifa,
catálogo XLSX, cuentas de consumo, TLS con huella fijada y tema oscuro.

## 1. Servidor — servicio `NicePanelServer`

- `ciber-servidor.exe --service --db <ruta> --listen <ip:puerto>`: usa
  `windows-service` (SCM) en vez de consola; sin `--service` se comporta igual
  que antes (consola, útil en desarrollo).
- **Apagado ordenado**: `PRAGMA wal_checkpoint(TRUNCATE)` y cierre de la base;
  log: `apagado ordenado: checkpoint WAL (TRUNCATE) y base cerrada`.
- **Recuperación** (SCM): `restart/5000/restart/15000/restart/30000`, reset
  86400 s, `failureflag 1` (espera progresiva).
- **Cuenta virtual** `NT SERVICE\NicePanelServer` (privilegios mínimos).
- **Datos fuera de binarios**: `C:\ProgramData\NicePanel\data\nice-panel.db`
  (+ `tls\`, `catalogo.xlsx`), logs en `C:\ProgramData\NicePanel\logs\servidor.log`
  y `instalacion.log`; binarios en `C:\Program Files\NicePanel\Servidor`.
- ACL: `SYSTEM`/`Administrators` control total; `NT SERVICE\NicePanelServer` M;
  herencia rota.
- Firewall: regla `NicePanel-LAN` TCP (puerto de `-Listen`), **solo perfil
  Private** (sin exposición a internet).
- Script idempotente `scripts/windows/servicios/servidor-servicio.ps1`:
  `-Accion instalar|actualizar|iniciar|detener|desinstalar|estado`, parámetros
  `-BinDir -DataDir -Listen -OrigenExe -AdminPassword -MigrarDesde -BorrarDatos`.
  Quita la tarea legacy `NicePanel-Servidor`. `-MigrarDesde C:\NicePanel` copia
  BD/TLS/catálogo si faltan. `desinstalar -BorrarDatos` borra solo `data\` y
  logs del servidor (no la carpeta `agente\`).

## 2. Agente — servicio `NicePanelAgent` + puesto gráfico

- `ciber-agente.exe --service --config <ruta>` (config por defecto
  `C:\ProgramData\NicePanel\agente\agente.json`): servicio SCM con heartbeat TLS
  (huella fijada), backoff y reconexión; nunca abre ventanas (sesión 0).
  El modo consola (`--config … [--una-vez]`) sigue igual para diagnóstico.
- **Heartbeat con `ui_activa`**: el cuerpo `HeartbeatAgente` lleva ahora
  `ui_activa: Option<bool>`. El servidor, si recibe `false`, marca la sesión
  activa como **interrumpida** (reconciliación; no sigue facturando). Al volver
  la interfaz no se desbloquea sola: queda `Bloquear` hasta reconciliar.
- **Pipe local** `\\.\pipe\NicePanelAgentPuesto`: DACL
  `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;<ui_sid>)`, donde `ui_sid` es el SID de
  `Cyber` que el instalador escribe en `agente.json`.
  Protocolo JSON por líneas: servicio→UI `{"estado":"bloqueado"|"desbloqueado"}`,
  UI→servicio `{"ack":"bloqueado"|"desbloqueado"}` (estados confirmados en log).
- **`nice-panel-puesto.exe`** (crate `crates/puesto`, subsistema Windows):
  arranca al iniciar sesión `Cyber` (tarea `NicePanel-Agente-UI`, Interactive,
  Limited), se conecta al pipe, muestra/oculta la ventana de bloqueo
  (`crates/agente/src/bloqueo.rs`), envía ACK y reconecta si el servicio
  reinicia. Log en `%LOCALAPPDATA%\NicePanelPuesto\puesto.log`.
- **Políticas de uso público** (cuenta estándar `Cyber`; no se toca
  Ctrl+Alt+Supr, UAC, antivirus ni recuperación): `DisableTaskMgr=1`,
  `NoWinKeys=1`, `NoRun=1` en el HKCU de Cyber. Se aplican desde el instalador
  cargando el hive del usuario con su sesión cerrada (`reg load`), porque una
  cuenta estándar no puede escribir `…\Policies` (el puesto lo intenta y falla
  con rc=5, se registra en su log). **Salida de mantenimiento**: script
  `-Accion mantenimiento` (detiene servidor del agente + interfaz) o
  `desinstalar`; el administrador conserva su propia cuenta.
- **Instalador** `scripts/windows/servicios/agente-servicio.ps1`:
  `instalar|actualizar|iniciar|detener|desinstalar|estado|mantenimiento`;
  `-BinDir "C:\Program Files\NicePanel\Agente"`,
  `-DataDir "C:\ProgramData\NicePanel\agente"`, `-Usuario "Cyber"`, `-OrigenExe`,
  `-OrigenConfig`, `-BorrarDatos`. Crea servicio (auto, `NT SERVICE\NicePanelAgent`,
  failure progresivo), ACL del DataDir, tarea UI, y elimina la tarea legacy
  `NicePanel-Agente-PC-01`. `desinstalar` quita servicio y tarea UI.
- **Binarios sin VCRuntime**: `scripts/windows/build-estaticos.cmd` compila
  servidor, agente y puesto con `RUSTFLAGS=-C target-feature=+crt-static`
  (necesario en un Windows 10 limpio; sin esto falla con `STATUS_DLL_NOT_FOUND`).

## 3. Pruebas reales en la VM (Windows 10 Pro x64, 4 GB / 2 vCPU, IP 192.168.200.10)

Servidor de laboratorio en el anfitrión Windows 11: `https://192.168.200.1:8788`
(huella `7966ad8c…7808`).

| Prueba | Resultado |
|---|---|
| Instalar `NicePanelAgent` + UI | Servicio **Running** (PID en sesión 0), tarea `NicePanel-Agente-UI` → `nice-panel-puesto.exe` en la sesión de Cyber |
| Heartbeat del servicio | `EnLinea`; lab muestra PC-01 con latido |
| Bloqueo real sin sesión | `puesto.log`: «estado recibido: bloqueado -> ventana mostrada»; ACK `bloqueado` |
| Iniciar sesión (lab) → desbloqueo real | `heartbeat … instruccion=Desbloquear`; pipe envía `desbloqueado`; `puesto.log`: «ventana oculta»; ACK `desbloqueado`; PC-01 `en_uso` |
| Cerrar interfaz con sesión activa | pipe: cliente desconectado; `ui_activa=false`; servidor marca **`interrumpida`** (reconciliación) |
| Relanzar interfaz | reconecta, `ui_activa=true`, ACK `bloqueado` (interrumpida sigue bloqueada) |
| Cierre de sesión de Windows (logoff Cyber y KatanaLab) | servicio sigue **Running** en sesión 0, late con `ui_activa=false`; interfaz ausente |
| Reinicio de la VM | servicio arrancó solo (log 12:41:05, antes de sesión de usuario); 1er heartbeat falla por red aún no lista y a los ~10 s queda `EnLinea`; sin sesión de Cyber no hay UI (correcto) |
| Políticas aplicadas | Hive de Cyber: `DisableTaskMgr=1`, `NoWinKeys=1`, `NoRun=1` (verificado con `reg load`) |
| Corte de red (deshabilitar NIC) | log `SinServidor (fallo #1…#3)` con backoff; lab sin latidos nuevos; al rehabilitar → `EnLinea` |
| Fallo forzado del servicio (kill ciber-agente) | SCM reinicia en ~5 s (PID 9228→7856); `service_main: arranque` y heartbeats de nuevo |
| Instalar `NicePanelServer` (BD aparte `NicePanel-SrvTest`, puerto 8787) | Servicio **Running** (sesión 0), `LISTEN 8787`, `/salud` OK, login/iniciar/finalizar OK |
| Fallo forzado del servidor (kill) | SCM reinicia (PID 4212→4008) y sigue sirviendo |
| Detención ordenada + persistencia | `Stop-Service` → «apagado ordenado: checkpoint WAL (TRUNCATE) y base cerrada»; al arrancar, `historial=1` conservado |
| Desinstalar servidor | servicio eliminado; datos del servidor borrados; carpeta `agente\` conservada |

Notas de las pruebas: la verificación del bloqueo/liberación real se hizo con
el log del componente que aplica la ventana (puesto) y los ACK del pipe; la
enumeración de ventanas desde otra sesión no es posible y la sesión de Cyber
estaba desconectada (cambio de usuario), así que no se adjunta captura del
escritorio bloqueado (captura visual pendiente con Cyber en consola).

## 4b. Prueba en el anfitrión Windows 11 (migración real de producción)

- `servidor-servicio.ps1 -Accion instalar -OrigenExe C:\NicePanel\dist-f9 -MigrarDesde C:\NicePanel`:
  retiró la tarea legacy `NicePanel-Servidor`, migró `nice-panel.db` + `tls\` +
  `catalogo.xlsx` a `C:\ProgramData\NicePanel\data\`, creó `NicePanelServer`
  (auto, `NT SERVICE\NicePanelServer`), ACL con SIDs (`*S-1-5-18`,
  `*S-1-5-32-544`, `NT SERVICE\NicePanelServer`), firewall `NicePanel-LAN`.
- Servicio **Running** (sesión 0), escucha `0.0.0.0:8787`, **misma huella TLS
  `9299db54…ac3`**, `/api/v1/salud` OK, login admin OK, `historial=30` (datos
  intactos; PC-01 queda `interrumpida` por una sesión de prueba anterior).
- Panel devuelto a producción (`panel.json` ← `panel.prod.json`:
  `https://127.0.0.1:8787`, huella `9299db…`), relanzado en la sesión de enyer.
- Fallo forzado: matar `ciber-servidor` → SCM lo reinicia en ~5 s
  (PID 20328→16720), mismo log, estado intacto.
- El laboratorio 8788 quedó detenido (su tarea `NicePanel-LabServidor` sigue
  Ready). El agente del anfitrión sigue con sus tareas (`NicePanel-Agente-Prueba`,
  `NicePanel-Agente-PC-01`); no se instaló `NicePanelAgent` como servicio en el
  anfitrión (ese componente es para PCs cliente, ya probado en la VM).
- Corrección adicional: `icacls` con `BUILTIN\Administrators` falla en Windows
  en español; los scripts ahora usan SIDs (`*S-1-5-18`, `*S-1-5-32-544`).

## 4. Limitaciones / pendiente

- Laboratorio 8788: tras migrar el anfitrión quedó detenido (tarea
  `NicePanel-LabServidor` en Ready); reactivable con `Start-ScheduledTask`.
- En la VM quedó instalado el agente como servicio (es el cliente de pruebas);
  el servidor de prueba se desinstaló. Quedó `C:\ProgramData\NicePanel-SrvTest`
  con la BD de prueba para revisión.
- Windows 10 Home no tiene gpedit; las políticas aplicadas son valores de
  registro HKCU (funcionan en Pro; en Home son «best effort»).
- La captura visual del escritorio bloqueado con Cyber en consola queda
  pendiente (el laboratorio usa sesión de Cyber desconectada).
