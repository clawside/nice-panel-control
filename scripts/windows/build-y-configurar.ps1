# build-y-configurar.ps1 — Build completo + entorno listo en Windows 10 x64
#
# QUÉ HACE (en 1 ejecución):
#   1) Verifica/instala prerequisitos (Rust MSVC, Node 22, VS Build Tools C++)
#   2) Compila el proyecto: panel Tauri (NSIS), ciber-servidor.exe, ciber-agente.exe
#   3) Instala el panel, copia servidor a C:\NicePanel y crea la tarea que lo
#      arranca al iniciar sesión (servidor configurado con su clave admin)
#   4) Imprime la HUELLA TLS del servidor y deja un acceso directo en el
#      escritorio: "Nice Panel Control (abrir módulo)"
#   5) Abre el panel ya apuntando a localhost:8787 para que solo entres
#
# Uso (PowerShell como Administrador, en la carpeta descomprimida del ZIP):
#   powershell -ExecutionPolicy Bypass -File .\scripts\windows\build-y-configurar.ps1 `
#       -AdminPassword "TU-CLAVE-ADMIN" [-Puerto 8787] [-SinCompilar]
#
# Si ya tienes los prerequisitos, añade -SinCompilar para saltar winget/rustup.
param(
  [Parameter(Mandatory = $true)][string]$AdminPassword,
  [int]$Puerto = 8787,
  [string]$Destino = "C:\NicePanel",
  [switch]$SinCompilar,
  [switch]$NoAbrir
)

$ErrorActionPreference = "Stop"
function Paso($t) { Write-Host "`n=== $t ===" -ForegroundColor Cyan }
function Ok($t)   { Write-Host "  OK  $t" -ForegroundColor Green }
function Fatal($t) { Write-Host "  ERROR: $t" -ForegroundColor Red; exit 1 }

if ($AdminPassword.Length -lt 8) { Fatal "La contraseña admin debe tener al menos 8 caracteres." }

# Ruta de la raíz del repo (este script vive en scripts\windows).
$Raiz = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
Set-Location $Raiz
Write-Host "Proyecto: $Raiz"

# ---------------------------------------------------------------------------
Paso "1/6 Prerequisitos"
# ---------------------------------------------------------------------------
function Tiene($cmd) { return $null -ne (Get-Command $cmd -ErrorAction SilentlyContinue) }

if (-not $SinCompilar) {
  if (-not (Tiene "cargo")) {
    Write-Host "Instalando Rust (MSVC) con winget..."
    winget install --id Rustlang.Rust.MSVC -e --accept-source-agreements --accept-package-agreements
    $env:PATH += ";$env:USERPROFILE\.cargo\bin"
    if (-not (Tiene "cargo")) { Fatal "Rust no quedó en PATH. Cierra y abre PowerShell y reejecuta." }
  }
  if (-not (Tiene "node")) {
    Write-Host "Instalando Node LTS con winget..."
    winget install --id OpenJS.NodeJS.LTS -e --accept-source-agreements --accept-package-agreements
    if (-not (Tiene "node")) { Fatal "Node no quedó en PATH. Cierra y abre PowerShell y reejecuta." }
  }
  # MSVC Build Tools: si no hay cl.exe, intentar instalar VsBuildTools C++.
  $cl = Get-ChildItem "C:\Program Files*\Microsoft Visual Studio" -Recurse -Filter "cl.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
  if (-not $cl) {
    Write-Host "Instalando Visual Studio Build Tools (C++)..."
    winget install --id Microsoft.VisualStudio.2022.BuildTools -e `
      --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended" `
      --accept-source-agreements --accept-package-agreements
  }
}
Ok "cargo=$((Get-Command cargo -ErrorAction SilentlyContinue).Source) node=$((Get-Command node -ErrorAction SilentlyContinue).Source)"

# ---------------------------------------------------------------------------
Paso "2/6 Compilar panel + servidor + agente (x64 MSVC)"
# ---------------------------------------------------------------------------
$TargetTriple = "x86_64-pc-windows-msvc"
$Rel = "target\$TargetTriple\release"
$Nsis = "$Rel\bundle\nsis"

if (-not $SinCompilar) {
  Write-Host "cargo test --workspace..."
  cargo test --workspace; if ($LASTEXITCODE -ne 0) { Fatal "Fallaron las pruebas Rust." }

  Write-Host "Frontend..."
  Push-Location "apps\panel"
  npm ci; if ($LASTEXITCODE -ne 0) { Fatal "npm ci falló." }
  npm run build; if ($LASTEXITCODE -ne 0) { Fatal "npm run build falló." }
  Write-Host "Panel Tauri (NSIS + WebView2 offlineInstaller)..."
  npx tauri build --target $TargetTriple --bundles nsis; if ($LASTEXITCODE -ne 0) { Fatal "tauri build falló." }
  Pop-Location

  Write-Host "Servidor y agente (release)..."
  cargo build --release --target $TargetTriple -p ciber-servidor -p ciber-agente; if ($LASTEXITCODE -ne 0) { Fatal "cargo build release falló." }
}
$Setup  = Get-ChildItem -Path $Nsis -Filter "*.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
$SrvExe = Join-Path $Rel "ciber-servidor.exe"
$AgeExe = Join-Path $Rel "ciber-agente.exe"
$PanExe = Join-Path $Rel "nice-panel-control.exe"
if (-not $Setup)  { Fatal "No está el instalador NSIS en $Nsis (compila primero o quita -SinCompilar)." }
if (-not (Test-Path $SrvExe)) { Fatal "No está $SrvExe." }
Ok "Instalador: $($Setup.FullName)"
Ok "Servidor  : $SrvExe"
Ok "Agente    : $AgeExe"

# ---------------------------------------------------------------------------
Paso "3/6 Instalar panel y configurar servidor"
# ---------------------------------------------------------------------------
Write-Host "Instalando el panel (NSIS silencioso)..."
Start-Process -FilePath $Setup.FullName -ArgumentList "/S" -Wait

New-Item -ItemType Directory -Force -Path $Destino | Out-Null
$SrvDest = Join-Path $Destino "ciber-servidor.exe"
$DbPath  = Join-Path $Destino "nice-panel.db"
Copy-Item $SrvExe $SrvDest -Force
Ok "Servidor copiado a $SrvDest (BD: $DbPath)"

# Lanzador del servidor SIN la clave (el admin ya se creó en la BD en el
# primer arranque; la clave solo vive en la BD como hash Argon2).
$log = Join-Path $Destino "servidor.log"
$launcher = Join-Path $Destino "iniciar-servidor.cmd"
$launcherTxt = "@echo off`r`n`"$SrvDest`" --db `"$DbPath`" --listen 0.0.0.0:$Puerto > `"$log`" 2>&1`r`n"
Set-Content -Path $launcher -Value $launcherTxt -Encoding ASCII

# Primer arranque: crea el admin si no existe, usando la variable de entorno.
$env:NICEPANEL_ADMIN_PASSWORD = $AdminPassword
$p1 = Start-Process -FilePath $SrvDest -ArgumentList @("--db", $DbPath, "--listen", "0.0.0.0:$Puerto") -PassThru -WindowStyle Hidden
Start-Sleep -Seconds 3
try { Stop-Process -Id $p1.Id -Force -ErrorAction SilentlyContinue } catch {}
Remove-Item Env:\NICEPANEL_ADMIN_PASSWORD -ErrorAction SilentlyContinue

schtasks /Delete /TN "NicePanel-Servidor" /F 2>$null | Out-Null
schtasks /Create /TN "NicePanel-Servidor" /TR "`"$launcher`"" /SC ONLOGON /RL HIGHEST /F | Out-Null
Ok "Tarea 'NicePanel-Servidor' creada (arranca al iniciar sesión)."

# Arrancar ya (la huella va al log).
Start-Process -FilePath $launcher -WindowStyle Hidden | Out-Null
Start-Sleep -Seconds 3
$huella = ""
if (Test-Path $log) {
  $huella = (Get-Content $log | Select-String "huella SHA-256" | Select-Object -First 1 | ForEach-Object { ($_ -split ": ")[-1].Trim() })
}
if (-not $huella) {
  Write-Host "No se pudo leer la huella del log ($log). Ábrelo o ejecuta: $SrvDest --db `"$DbPath`" --listen 0.0.0.0:$Puerto"
} else {
  Ok "Huella TLS: $huella"
  Set-Content -Path (Join-Path $Destino "huella.txt") -Value $huella -Encoding ASCII
  Ok "Huella guardada en $Destino\huella.txt"
}

# ---------------------------------------------------------------------------
Paso "4/6 Panel apuntando al servidor local (config del panel)"
# ---------------------------------------------------------------------------
if ($huella) {
  # En Windows el panel lee %APPDATA%\nice-panel-control\panel.json
  $panelCfgDir = Join-Path $env:APPDATA "nice-panel-control"
  New-Item -ItemType Directory -Force -Path $panelCfgDir | Out-Null
  $panelCfg = @{
    servidor   = "https://127.0.0.1:$Puerto"
    huella_cert = $huella
    usuario    = "admin"
    modo_demo  = $false
  } | ConvertTo-Json
  Set-Content -Path (Join-Path $panelCfgDir "panel.json") -Value $panelCfg -Encoding UTF8
  Ok "Config del panel escrita (servidor + huella)."
}

# ---------------------------------------------------------------------------
Paso "5/6 Firewall (solo red privada) y acceso directo"
# ---------------------------------------------------------------------------
$regla = Get-NetFirewallRule -DisplayName "NicePanel LAN" -ErrorAction SilentlyContinue
if (-not $regla) {
  New-NetFirewallRule -DisplayName "NicePanel LAN" -Direction Inbound -Protocol TCP `
    -LocalPort $Puerto -Profile Private -Action Allow | Out-Null
  Ok "Regla de firewall añadida: TCP $Puerto solo perfil Privado."
} else { Ok "Regla de firewall 'NicePanel LAN' ya existe." }

# Acceso directo en el escritorio al panel instalado.
$panelLnk = Get-ChildItem "$env:ProgramFiles","${env:ProgramFiles(x86)}" -Recurse -Filter "Nice Panel Control.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $panelLnk) { $panelLnk = Get-ChildItem "$env:ProgramFiles","${env:ProgramFiles(x86)}" -Recurse -Filter "nice-panel-control.exe" -ErrorAction SilentlyContinue | Select-Object -First 1 }
if ($panelLnk) {
  $Wsh = New-Object -ComObject WScript.Shell
  $lnk = $Wsh.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Desktop")) "Nice Panel Control.lnk"))
  $lnk.TargetPath = $panelLnk.FullName
  $lnk.WorkingDirectory = $panelLnk.DirectoryName
  $lnk.Save()
  Ok "Acceso directo en el escritorio: Nice Panel Control"
} else { Write-Host "No encontré el exe instalado del panel; usa el menú Inicio." }

# ---------------------------------------------------------------------------
Paso "6/6 Listo"
# ---------------------------------------------------------------------------
$huellaMostrar = if ($huella) { $huella } else { "(ver $Destino\huella.txt)" }
$lineas = @(
  "",
  "============================================================",
  "  TODO LISTO",
  "  - Panel instalado + acceso directo en el escritorio",
  "  - Servidor configurado en C:\NicePanel (BD: nice-panel.db)",
  "  - Huella TLS: $huellaMostrar",
  "  - Firewall: TCP $Puerto solo red privada",
  "  - Entra como admin / la clave que pasaste",
  "  - En la PC secundaria: instala el panel y usa",
  "        https://<IP-de-esta-PC>:$Puerto  + la huella de arriba",
  "  - En cada PC cliente: enrola en el Panel y ejecuta",
  "        scripts\windows\instalar-agente.ps1",
  "============================================================"
)
$lineas | ForEach-Object { Write-Host $_ -ForegroundColor Cyan }

if (-not $NoAbrir) {
  if ($panelLnk) { Start-Process $panelLnk.FullName }
  else { Start-Process "https://127.0.0.1:$Puerto" }
}
