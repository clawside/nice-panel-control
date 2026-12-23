# Fase 9.1 — Pantalla de puesto bloqueado (interfaz gráfica del agente cliente)

Fecha: 2026-12-23 · Nice Panel Control (Nice Photo Store)

## Qué se hizo

Rediseño completo de la ventana de bloqueo de `nice-panel-puesto.exe`
(componente gráfico ligero que corre en la sesión interactiva del usuario
estándar `Cyber`). El **servicio `NicePanelAgent` sigue separado** en sesión 0:
él calcula el estado real y se lo comunica a la interfaz por el named pipe
`\\.\pipe\NicePanelAgentPuesto`. Nada de WebView, video ni Electron: Win32/GDI
puro con doble búfer.

### Aspecto
- Fondo `#090F1C`, superficie `#111D30`, texto `#F5F7FA`, secundario `#A9B7CD`,
  acento eléctrico `#1677FF` y naranja `#FF7919`.
- Logo provisional (esfera blanca con bandas naranja/azul y aro azul) centrado,
  con dos anillos orbitales muy tenues que respiran con la animación.
- Nombre de estación (p. ej. `PC-02`) bajo la etiqueta `ESTACIÓN`.
- Chip superior derecho con punto animado y texto real:
  - conectado (punto azul): **Conectado a Nice Panel Control**
  - sin enlace (punto naranja): **Sin conexión al servidor**
- Pie discreto: `Nice Panel Control · by Nice Photo Store™`.
- Animación: temporizador de 50 ms que solo repinta la fase (respiración de
  anillos y pulso del punto); CPU mínima. Sin datos de otros clientes,
  saldos, IP, credenciales ni detalles internos.
- Escalado DPI (`SetProcessDPIAware`) y escala proporcional al alto
  (`k = min(alto/768, ancho/1100)`), verificado a 1024×768 (resolución actual de
  la VM) y pensado para 1366×768 / 1920×1080. Alt+F4 y minimizar bloqueados;
  Ctrl+Alt+Supr, UAC y recuperación de Windows intactos.

### Estados (los decide el servicio con la conexión REAL del heartbeat)
| Motivo | Título | Subtítulo |
|---|---|---|
| `sin_sesion` | Tu espacio digital te espera. | Acércate a caja para iniciar tu sesión. |
| `finalizada` | Tu sesión ha finalizado. | Gracias por visitarnos. Si deseas continuar, solicita una nueva sesión en caja. |
| `sin_conexion` | Estamos restableciendo la conexión. | Por favor, solicita asistencia al personal. |

`finalizada` se muestra 90 s tras pasar de una sesión activa a bloqueado y
luego el servicio envía `sin_sesion`. `sin_conexion` aparece cuando el servicio
está bloqueado y falla el heartbeat; al reconectar vuelve al estado real.
`desbloqueado` oculta la ventana.

### Protocolo del pipe (compatible hacia atrás)
`MensajeEstado` añade optional fields: `motivo` (`sin_sesion|finalizada|sin_conexion`),
`conectado` (bool, último heartbeat) y `estacion` (p. ej. `PC-02`). Un mensaje
antiguo `{"estado":"bloqueado"}` sigue parseando (test cubierto).
`UiEstado` en el servicio guarda `motivo`, `conectado` y `estacion`.

## Archivos tocados
- `crates/agente/src/bloqueo.rs` — nueva pantalla Win32/GDI + `MotivoPantalla`,
  `VistaPuesto`, `Bloqueo::mostrar_estado`.
- `crates/agente/src/servicio.rs` — transición `Desbloqueado→Bloqueado` =
  `Finalizada` (90 s), fallo de heartbeat = `SinConexion`, envío completo por el
  pipe cuando cambia el mensaje, `estacion` en `UiEstado`.
- `crates/agente/src/lib.rs` — `MotivoPuesto`, campos nuevos de `MensajeEstado`
  y `UiEstado`, test actualizado (compatibilidad).
- `crates/agente/Cargo.toml` — feature `Win32_UI_HiDpi` (y `SetProcessDPIAware`
  enlazado directo desde `user32`).
- `crates/puesto/src/main.rs` — parsea motivo/conectado/estacion y llama
  `mostrar_estado`.

## Verificación en la VM Windows 10 (`NicePanel-PC01`, `Cyber` en consola)
Despliegue: build estático (`+crt-static`) en Katana, copia de
`ciber-agente.exe` y `nice-panel-puesto.exe` a
`C:\Program Files\NicePanel\Agente\`, reinicio del servicio y de la tarea
`NicePanel-Agente-UI`.

Evidencia de logs (`C:\ProgramData\NicePanel\agente\logs\agente.log` y
`C:\Users\Cyber\AppData\Local\NicePanelPuesto\puesto.log`):

1. **Aparición (bloqueado sin sesión)** — tras instalar:
   `pipe: estado enviado: bloqueado motivo=Some(SinSesion) conectado=Some(true) estacion=Some("PC-02")`,
   `ACK recibido: bloqueado`, `puesto: estado recibido: bloqueado motivo=sin_sesion … -> ventana mostrada`,
   `heartbeat PC-02: EnLinea instruccion=Bloquear … ui_activa=true deseado=bloqueado confirmado=Some(Bloqueado)`.
   Captura: `DOCS/captura-puesto-sin-sesion.png`.
2. **Inicio de sesión desde el panel de Windows 11** (`PC-02`, `ses-6bb9…`):
   heartbeat `instruccion=Desbloquear` → `pipe: estado enviado: desbloqueado`,
   `puesto: estado recibido: desbloqueado -> ventana oculta`; captura
   `DOCS/captura-puesto-desbloqueado.png` (escritorio liberado).
3. **Finalizar sesión** → `estado enviado: bloqueado motivo=Some(Finalizada)` →
   `puesto: estado recibido: bloqueado motivo=finalizada -> ventana mostrada`;
   captura `DOCS/captura-puesto-finalizada.png`.
4. **Vuelta automática** a los ~90 s → `estado enviado: bloqueado motivo=Some(SinSesion)`
   (mismo log; captura `DOCS/captura-puesto-sin-sesion.png`).
5. **Sin conexión**: `Stop-Service NicePanelServer` en el anfitrión →
   `heartbeat PC-02: SinServidor (fallo #2…)` y
   `pipe: estado enviado: bloqueado motivo=Some(SinConexion) conectado=Some(false)` →
   `puesto: estado recibido: bloqueado motivo=sin_conexion conectado=Some(false) -> ventana mostrada`;
   captura `DOCS/captura-puesto-sin-conexion.png`.
   Al `Start-Service`: `heartbeat EnLinea instruccion=Bloquear` →
   `estado enviado: bloqueado motivo=Some(SinSesion) conectado=Some(true)` (recuperado).
6. **Reconexión de la interfaz**: matar `nice-panel-puesto` →
   `puesto: cliente desconectado` y `heartbeat ui_activa=false`; relanzar la
   tarea → `pipe: interfaz de puesto conectada`, `estado enviado`, `ACK recibido`,
   `heartbeat ui_activa=true confirmado=Some(Bloqueado)`.
7. **Uso real desde el panel**: sesión `ses-45ec7bda376d1ecd` iniciada y
   finalizada desde el panel del Windows 11 → pantalla oculta y luego
   `Finalizada` automáticamente (log 21:27:47→21:28:08Z).
8. Las capturas se revisaron visualmente: textos exactos, sin cortes, chip de
   conexión correcto en conectado/desconectado, estación `PC-02`, pie de marca.

Sin regresiones: `cargo test -p ciber-agente -p ciber-protocolo` OK (incluye
compatibilidad del mensaje antiguo del pipe); build estático `ESTATICOS_EXIT=0`;
el servidor de producción sigue como servicio `NicePanelServer` en 8787 con la
misma BD/TLS.

## Pendiente / notas
- El cierre de sesión de Windows de `Cyber` ya se validó en fase 9 (el servicio
  sigue en sesión 0 y la tarea `AtLogOn` relanza la interfaz al entrar); en esta
  ronda no se repitió un logoff real para no perder la sesión interactiva usada
  para las capturas.
- Resolución de la VM actual: 1024×768; el mismo layout escala a 1366×768 y
  1920×1080 (no probado en esas resoluciones dentro de la VM).
- El pending de «el panel controle la VM» quedó resuelto en la ronda anterior:
  la VM es `PC-02` enrolada en producción (8787), regla firewall
  `NicePanel-Prod-LAN` (8787 desde 192.168.200.0/24).
