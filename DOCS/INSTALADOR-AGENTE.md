# Instalador gráfico del agente — `NicePanel-Agent-Setup.exe` (fase 10)

Instalador NSIS (3.x Unicode) para Windows 10/11 x64 que instala en una PC
cliente el agente de Nice Panel Control **sin comandos ni PowerShell por
parte del usuario**. Genera en la compilación:

- `NicePanel-Agent-Setup.exe` (~1,3 MB, LZMA) — asistente + modo silencioso.
- Restos de payload en `release\agent-setup-payload\` (solo para depurar).

En la PC cliente **no se requiere** Rust, Node, WebView ni herramientas de
desarrollo: el instalador lleva dentro `ciber-agente.exe` y
`nice-panel-puesto.exe` (Rust, CRT estático), `agente-servicio.ps1` y el
helper `np-agente-setup.ps1` (PowerShell 5.1, parte de Windows). Funciona sin
internet, solo con la red local.

## Asistente (español)

1. **Bienvenida** — explica qué se instalará.
2. **Mantenimiento** — solo si ya hay una instalación: *Reparar*, *Actualizar*,
   *Cambiar configuración* o *Desinstalar* (con confirmación y opción de
   conservar o borrar la configuración).
3. **Conexión al servidor** — IP/nombre y puerto (8787). Botón *«Obtener
   huella TLS del servidor»*: consulta el certificado del servidor y muestra la
   huella SHA-256; el campo «Huella TLS verificada» queda editable para
   corrección manual y hay que marcar *«Confirmo que esta huella coincide con la
   que muestra el panel.»* Sin huella válida (64 hex) y confirmación no se
   avanza. La huella se fija en el agente (protección contra suplantación).
4. **Estación y código de enrolamiento** (fase 11) — nombre de estación
   (PC-01..PC-04), **código de enrolamiento de un solo uso** (se genera en el
   panel: Configuración → Estaciones → Generar código de instalación; formato
   `XXXX-XXXX`, vence a los 15 min, asociado a esa PC y revocable) y usuario
   estándar de Windows de la interfaz de puesto (por defecto `Cyber`; debe
   existir en la PC). **Ya no se piden usuario ni contraseña de administrador.**
5. **Prueba de conexión** — verifica con huella fijada: TLS, código de
   enrolamiento **sin consumirlo** (POST `/api/v1/agente/verificar-codigo`) y
   que el usuario del puesto exista. Muestra «PRUEBA CORRECTA …» o el motivo
   concreto (huella que no coincide, código inválido/vencido/revocado, puerto
   incorrecto, sin respuesta, etc.). *Probar de nuevo* y *Atrás* para corregir.
   No se instala nada hasta que la prueba pasa. El código se pasa al helper en
   un archivo temporal que se borra al leerlo; nunca va en los argumentos ni
   en los logs.
6. **Instalar** — enrola la estación (POST `/api/v1/agente/enrolar` con el
   código; el servidor emite un token **pendiente** que no invalida el anterior
   hasta el primer heartbeat correcto), escribe `agente.json` y llama a
   `agente-servicio.ps1 -Accion instalar`: copia binarios, crea el servicio
   `NicePanelAgent` (auto, sesión 0, cuenta virtual `NT SERVICE\NicePanelAgent`),
   aplica y **verifica** ACL estrictas a `C:\ProgramData\NicePanel\agente`
   (SYSTEM/Administradores total, `NT SERVICE\NicePanelAgent` modificar; si la
   ACL no se puede aplicar/verificar se cancela la instalación y se restaura la
   configuración previa), registra la tarea `NicePanel-Agente-UI` (AtLogOn,
   usuario estándar) y arranca servicio e interfaz. Muestra el detalle en la
   página de progreso.
7. **Fin** («Instalación completada») con notas de diagnóstico (por ejemplo, si
   el puesto dice «Estamos restableciendo la conexión…» es que no alcanza el
   servidor).

Elevación: el manifiesto del instalador pide UAC **una sola vez** al abrirse
(necesaria para crear el servicio); después no hay más solicitudes. No toca
Ctrl+Alt+Supr, UAC, antivirus ni recuperación de Windows.

## Modo silencioso / desatendido

```
NicePanel-Agent-Setup.exe /S /SERVIDOR=192.168.1.10 /PUERTO=8787 ^
  /HUELLA=<64 hex> /PCID=PC-02 /CODIGO_ARCHIVO=C:\ruta\codigo.txt ^
  /USUARIO=Cyber [/ACCION=instalar|reparar|actualizar|desinstalar] ^
  [/BORRARDATOS=1]
```

- `/ACCION=instalar` (por defecto) hace un enrolamiento nuevo (reemplaza
  `agente.json` si existía, dejando `agente.json.bak`).
- `reparar` / `actualizar` reinstalan binarios y servicio **conservando** la
  configuración existente.
- `desinstalar` quita servicio, tarea, binarios y claves de registro; conserva
  `C:\ProgramData\NicePanel\agente` salvo `/BORRARDATOS=1` (entonces borra la
  carpeta completa, sin recrear logs).
- Código de salida 0 = éxito; distinto de 0 = fallo.
- `/CODIGO_ARCHIVO=<ruta>` es obligatorio para instalar/enrolar: el código de
  enrolamiento (de un solo uso) se lee de ese archivo y se elimina al usarlo.
  Ya no existen `/ADMIN=` ni `/CLAVE=`.

Desinstalación interactiva: Configuración → Aplicaciones → *Nice Panel Control ·
Agente de puesto*, o `"C:\Program Files\NicePanel\Agente\Uninstall.exe"`.
Pregunta si se desinstala y pide confirmación aparte para borrar los datos.

## Dónde queda cada cosa

| Elemento | Ruta |
|---|---|
| Binarios + `Uninstall.exe` | `C:\Program Files\NicePanel\Agente\` |
| Configuración (`agente.json`, `agente.json.bak`, token) y logs | `C:\ProgramData\NicePanel\agente\` (ACL verificada: SOLO SYSTEM/Administradores total, `NT SERVICE\NicePanelAgent` modificar; sin herencia ni otros usuarios) |
| Servicio | `NicePanelAgent` (auto, sesión 0, failure actions restart 5/15/30 s) |
| Interfaz de puesto | tarea `NicePanel-Agente-UI` (AtLogOn del usuario estándar, `nice-panel-puesto.exe`) |
| Registro | `HKLM\Software\NicePanel\Agente` (PcId, ServidorHost, ServidorPuerto, HuellaCert, UsuarioPuesto, Version) y `HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\NicePanelAgent` |
| Log de instalación | `C:\ProgramData\NicePanel\agente\logs\instalacion.log` |

No se embebe ninguna contraseña ni token en el instalador: el enrolamiento usa
un código de un solo uso, con caducidad, asociado a la estación y revocable
(generado por un administrador en el panel). El código viaja al helper por un
archivo temporal que se borra al leerlo; ni el código ni el token se escriben
en logs ni en argumentos de proceso.

## Compilación

```powershell
# En Windows con Rust MSVC, tras compilar el workspace (CRT estático):
#   cargo build --release --target x86_64-pc-windows-msvc -p ciber-agente -p nice-panel-puesto
.\scripts\windows\instalador-agente\build-instalador.ps1 `
    -ReleaseDir .\target\x86_64-pc-windows-msvc\release
# → release\NicePanel-Agent-Setup.exe   (imprime INSTALADOR_OK <ruta> <bytes>)
```

`build-instalador.ps1` arma `release\agent-setup-payload\` con
`ciber-agente.exe`, `nice-panel-puesto.exe`, `agente-servicio.ps1`,
`np-agente-setup.ps1` e `icon.ico`, y llama a `makensis /INPUTCHARSET UTF8`
(busca `makensis` en PATH, `%LOCALAPPDATA%\tauri\NSIS-3.13` o
`Program Files (x86)\NSIS`).

GitHub Actions (`.github/workflows/windows.yml`): compila también
`nice-panel-puesto`, instala NSIS con Chocolatey, ejecuta
`build-instalador.ps1` y sube **`NicePanel-Agent-Setup.exe`** y
`nice-panel-puesto.exe` junto a los demás artefactos Windows.

### Detalles importantes de implementación (trampas encontradas)

- NSIS es 32-bit: en `.onInit`/`un.onInit` se hace `${DisableX64FSRedirection}`
  y se lanza **PowerShell 64-bit** (`$SYSDIR\WindowsPowerShell\v1.0\...`) para
  que funcionen los módulos (Programador de tareas, etc.); además se usa
  `SetRegView 64` para que registro y «Aplicaciones» no acaben en
  Wow6432Node.
- CWD: NSIS deja el directorio actual en `$PLUGINSDIR`, donde extrae plugins
  nativos llamados `System.dll`; eso rompe `Add-Type` (CodeDom intenta cargar
  ese DLL como ensamblado .NET: «incorrect format»). El instalador hace
  `SetOutPath "$TEMP"` y el helper fija `CurrentDirectory` a `%TEMP%` antes de
  `Add-Type`.
- El helper C# (`NpTls`) hace TLS con huella fijada y clasifica errores por
  `WebExceptionStatus` (independiente del idioma). `HttpWebRequest` exige el
  verbo en MAYÚSCULAS y PowerShell convierte `$null` en `""` al pasarlo a un
  parámetro `string`: el cuerpo solo se envía si la cadena no está vacía.
- UI del asistente: el área útil del diálogo nsDialogs es ~132 unidades
  verticales; los controles deben caber ahí o quedan invisibles/no clicables
  (se detectó con captura en la página de servidor y se compactó).
- En la página de prueba, NSIS cambia el botón «Siguiente» por «Instalar»; en
  la página final el botón es «Terminar».
- `agente-servicio.ps1`: no usa `Get-LocalUser` (no existe en PowerShell de
  32 bits), reemplaza `agente.json` cuando recibe `-OrigenConfig` (nuevo
  enrolamiento) dejando `.bak`, y al desinstalar con `-BorrarDatos` deja de
  escribir logs para no recrear la carpeta de datos.
- Los `.ps1` se guardan **UTF-8 con un solo BOM** (PowerShell 5.1 lee sin BOM
  como ANSI; un doble BOM rompe el parser con «Unexpected attribute
  CmdletBinding»).

## Pruebas en la VM Windows 10 (`NicePanel-PC01`, servidor producción 8787)

Herramientas usadas: `f10-*.ps1` en `C:\NicePanel` (host) y
`wizard-driver.ps1` (conduce el asistente real por Win32: rellena campos, pulsa
botones y captura dentro de la sesión de `Cyber`; para lanzarlo elevado se
promovió temporalmente `Cyber` a Administradores y `ConsentPromptBehaviorAdmin=0`,
reiniciando para renovar el token, y se revirtió todo al final con otro
reinicio: verificados `admin=False`, `consent=5`).

| Prueba | Resultado |
|---|---|
| Instalación limpia silenciosa (`/S … /PCID=PC-02` contra 8787) | `EXITCODE=0`; servicio `NicePanelAgent Running Automatic`; tarea UI Running; `ciber-agente.exe`, `nice-panel-puesto.exe`, `Uninstall.exe`; `agente.json` enrolado (`token_len=64`, `ui_sid` de Cyber); registro 64-bit y entrada de desinstalación; puesto en sesión 1 con pantalla bloqueada; `heartbeat PC-02: EnLinea` |
| **Asistente gráfico completo** (bienvenida → servidor+huella → estación → prueba → instalar → fin) | todas las páginas capturadas (`DOCS/captura-instalador-0*.png`); huella `9299db…ac3`; prueba «PRUEBA CORRECTA…»; instalador salió con código 0; `EnLinea`; PC-02 `disponible` en el panel |
| Reparar (`/S /ACCION=reparar`) | exit 0; servicio y tarea Running; configuración conservada |
| Actualizar (`/S /ACCION=actualizar`) | exit 0; servicio y tarea Running; configuración conservada |
| Reinicio de Windows (dos veces) | el servicio arrancó solo (auto), tarea UI levantó la pantalla de bloqueo en la sesión de Cyber (auto-logon existente), `heartbeat PC-02: EnLinea`, panel `PC-02=disponible` |
| Desinstalar conservando datos (`Uninstall.exe /S`) | exit 0; servicio, tarea, binarios, carpeta y claves eliminados (`svc=False task=False bin=False dir=False reg=False uninst=False`); `agente.json` conservado (`cfg=True`) |
| Reinstalar tras conservar datos | exit 0; el nuevo enrolamiento reemplaza `agente.json` (respaldo `.bak`) y el agente queda `EnLinea` |
| Desinstalar borrando datos (`Uninstall.exe /S /BORRARDATOS=1`) | exit 0; todo eliminado incluida la carpeta de datos (sin recrear logs) |
| Reinstalación final | exit 0; VM queda como PC-02 operativa (`PC-02=disponible`) |

### Capturas del asistente

- `DOCS/captura-instalador-01-bienvenida.png`
- `DOCS/captura-instalador-02-servidor.png`
- `DOCS/captura-instalador-03-huella.png`
- `DOCS/captura-instalador-04-estacion.png`
- `DOCS/captura-instalador-05-prueba-ok.png`
- `DOCS/captura-instalador-06-fin.png`

## Pendiente / notas

- El workflow de GitHub Actions se actualizó pero **no se ha ejecutado en
  Actions** desde este entorno; hay que ver correr el job `windows-latest` en
  el próximo push (valida Chocolatey+NSIS y los artefactos nuevos).
- Instalación en las otras PC reales (PC-01/03/04) queda pendiente: se probó
  en la VM Windows 10 con el servidor de producción (PC-02).
- Las pruebas de asistente usaron permisos temporales en la VM (descritos
  arriba) ya revertidos; el instalador en sí no pide nada más que el UAC único.
