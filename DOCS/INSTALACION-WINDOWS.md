# Nice Panel Control — instalación y operación en Windows 10 (x64)

Documento operativo para dejar el sistema funcionando en las 6 computadoras de
Nice Photo Store. **Lo que está marcado PENDIENTE no se ha probado en Windows 10
real**: en el entorno de desarrollo solo se compiló en Linux (Fedora) y la
compilación Windows se define para `windows-latest` (ver `windows.yml`).

## 0. Qué comprar / tener listo

- 6 PC Windows 10 x64. 4 clientes con 4 GB de RAM; 2 administrativas.
- Red LAN **sin internet** (puede haber internet, pero el sistema no lo usa).
- USB con la carpeta de distribución: instalador NSIS del panel + los tres
  ejecutables (ver §2).

## 1. Cómo compilar (en Windows 10 x64)

Requiere **Rust (MSVC)**, **Node 22 LTS**, **Visual Studio Build Tools (C++
Desktop)** y **WebView2** (lo trae el instalador offline).

```powershell
# 1) Node y Rust (una vez). Rust: https://rustup.rs (target por defecto msvc)
rustup target add x86_64-pc-windows-msvc

# 2) Dentro de la raíz del proyecto:
cd C:\ruta\a\cyber-control

# 3) Pruebas
cargo test --workspace

# 4) Frontend + instalador del panel (NSIS, WebView2 offlineInstaller)
cd apps\panel
npm ci
npm run build
npx tauri build --target x86_64-pc-windows-msvc --bundles nsis
cd ..\..

# 5) Servidor y agente (release x64)
cargo build --release --target x86_64-pc-windows-msvc -p ciber-servidor -p ciber-agente
```

Resultados (rutas reales, el `target/` es el de la RAÍZ del workspace):

| Artefacto | Ruta |
|---|---|
| Instalador del panel | `target\x86_64-pc-windows-msvc\release\bundle\nsis\Nice Panel Control_0.1.0_x64-setup.exe` |
| Binario del panel | `target\x86_64-pc-windows-msvc\release\nice-panel-control.exe` |
| Servidor | `target\x86_64-pc-windows-msvc\release\ciber-servidor.exe` |
| Agente | `target\x86_64-pc-windows-msvc\release\ciber-agente.exe` |

> En el workflow de GitHub Actions el job `windows-latest` hace exactamente esto
> y publica el artefacto `nice-panel-control-windows` (instalador + 3 .exe).
> **CI ≠ Windows 10 real**: compilar en CI no cuenta como instalarlo/probarlo.

### Ruta rápida (1 clic): build + entorno configurado

En la carpeta descomprimida, PowerShell **como administrador**:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\windows\build-y-configurar.ps1 -AdminPassword "TU-CLAVE-ADMIN"
```

Ese script, en una sola ejecución: instala los prerequisitos si faltan (Rust
MSVC, Node LTS, VS Build Tools C++), corre las pruebas, compila el panel NSIS
y los tres .exe, instala el panel, deja el servidor configurado en
`C:\NicePanel` con arranque al iniciar sesión, imprime y guarda la huella TLS
(`C:\NicePanel\huella.txt`), escribe la config del panel
(`%APPDATA%\nice-panel-control\panel.json`), añade la regla de firewall solo
en red privada, crea el acceso directo en el escritorio y abre el panel.
La clave admin solo vive hasheada (Argon2id) en la base SQLite; no queda en el
lanzador.

## 2. Instalación manual (paso a paso) de la PC administrativa PRINCIPAL

Es la que guarda la base SQLite y corre el servidor. Nunca expongas el puerto a
Internet; solo red local.

1. Copia a `C:\NicePanel` el instalador y `ciber-servidor.exe`.
2. PowerShell como administrador, en la carpeta:

```powershell
Set-ExecutionPolicy -Scope Process Bypass -Force
.\instalar-servidor.ps1 -PanelSetup ".\Nice Panel Control_0.1.0_x64-setup.exe" `
  -ServidorExe ".\ciber-servidor.exe" -AdminPassword "UNA-CLAVE-LARGA"
```

El script:
- instala el panel en el sistema (NSIS, perMachine);
- copia el servidor y crea la tarea `NicePanel-Servidor` (arranca al iniciar sesión);
- imprime la **huella SHA-256** del certificado TLS autofirmado. **Anótala**.

3. Abrir el panel: `https://localhost:8787`, pegar la huella, usuario `admin`
   y la contraseña.
4. Firewall SOLO perfil privado, puerto 8787 (sin UPnP ni port forwarding):

```powershell
New-NetFirewallRule -DisplayName "NicePanel LAN" -Direction Inbound -Protocol TCP -LocalPort 8787 -Profile Private -Action Allow
```

5. IP fija o reserva DHCP para esta PC. Ejemplo con la interfaz `Ethernet`:

```powershell
New-NetIPAddress -InterfaceAlias "Ethernet" -IPAddress 192.168.1.10 -PrefixLength 24 -DefaultGateway 192.168.1.1
```

## 3. PC administrativa SECUNDARIA

Solo el panel (no servidor, no base de datos):

1. Ejecuta el instalador `Nice Panel Control_0.1.0_x64-setup.exe`.
2. Abre el panel, escribe `https://192.168.1.10:8787` (la IP de la principal),
   la misma **huella** y el usuario admin.
3. Los dos paneles comparten el mismo estado (sondeo cada 3 s al mismo servidor).

## 4. PCs CLIENTES (PC-01 … PC-04)

1. En el panel, para cada PC: bótón de enrolar (o API `POST /api/v1/agente/enrolar`)
   para obtener su **token de agente**.
2. En cada PC cliente, PowerShell como administrador con el `ciber-agente.exe` y
   los scripts:

```powershell
.\instalar-agente.ps1 -AgenteExe ".\ciber-agente.exe" -PcId "PC-01" `
  -Servidor "https://192.168.1.10:8787" -Token "TOKEN-DE-PC-01" -Huella "HUELLA-64-HEX"
```

El agente es un proceso pequeño sin WebView: heartbeat cada 10 s, backoff
exponencial si pierde el servidor, y nunca inicia sesiones por su cuenta.
**Bloqueo real de la sesión de usuario de Windows: PENDIENTE** (hoy la orden
`Bloquear/IniciarSesion` se obedece lógicamente y se registra; falta la
ventana/restricción nativa de sesión, que se implementa y prueba con Windows 10).

## 5. Cambiar la tarifa

En el panel: **Configuración → Tarifa vigente** (solo rol `admin`). El servidor
valida y la aplica solo a sesiones nuevas; las activas conservan la tarifa con
congelada. Valores por defecto: 250 Bs / 15 min / tolerancia 5 min / mínimo 250.

## 6. Respaldo y restauración

- Respaldo consistente desde el panel (**Configuración → Respaldo**, exige rol
  admin y ruta absoluta existente en la PC principal): usa `VACUUM INTO`.
- Archivo `nice-panel.db` vive SOLO en la PC principal (`C:\NicePanel`).
- Restauración: detén la tarea `NicePanel-Servidor`; copia el respaldo sobre
  `nice-panel.db` (guarda el viejo); verifica y arranca:
  `sqlite3 nice-panel.db "PRAGMA integrity_check;"`.

## 7. Arranque, reinicio y desinstalación

- Arranque: la tarea `NicePanel-Servidor` arranca con la sesión (configúralo
  con tu usuario; o como servicio si prefieres, solo admin).
- El panel se abre como cualquier programa instalado.
- Agente: tarea `NicePanel-Agente-PC-xx` al iniciar sesión del usuario cliente.
- Detener: `schtasks /End /TN NicePanel-Servidor` (o `NicePanel-Agente-PC-01`).
- Desinstalar agente: `schtasks /Delete /TN NicePanel-Agente-PC-01 /F` y borra
  `C:\NicePanelAgente`.
- Desinstalar servidor: borra la tarea, `C:\NicePanel` (conserva antes el
  respaldo si quieres) y desinstala el panel desde "Agregar o quitar programas".

## 8. Seguridad (resumen)

- TLS con certificado autofirmado y **huella fijada** en panel y agente (opción A).
  Nunca aceptan otro certificado.
- Contraseñas admin con Argon2id; tokens de sesión/agente con solo SHA-256 en base.
- El token de un agente solo sirve para su PC; no sirve como admin.
- `--dev-insecure` solo en localhost, nunca en producción.
- Nada de esto se expone a Internet; firewall solo en el perfil privado.

## 9. Checklist PENDIENTE (probar en Windows 10 real)

- [ ] Instalar el panel NSIS sin internet (WebView2 offlineInstaller).
- [ ] Arrancar el servidor y ver la huella; abrir firewall privado.
- [ ] Configurar la PC secundaria con IP de la principal.
- [ ] Enrolar PC-01..PC-04 y ver `Disponible` en el panel.
- [ ] Iniciar/finalizar una sesión cliente; confirmar importe y aparición en historial.
- [ ] Apagar la PC cliente → `Desconectada` (no `Disponible`); reconectar → vuelve.
- [ ] Reiniciar el servidor a mitad de sesión → sesión `Interrumpida`; reconciliar.
- [ ] Cambiar tarifa con una sesión activa → la activa conserva la tarifa congelada.
- [ ] Respaldo y restauración con `PRAGMA integrity_check = ok`.
- [ ] Bloqueo/desbloqueo real de sesión en Windows (implementar y probar).
- [ ] Medir RAM/CPU reales del agente en reposo y en sesión.
- [ ] Desinstalación completa de los tres componentes.
