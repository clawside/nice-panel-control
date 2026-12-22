# Script: instalar-servidor.ps1
# Instala Nice Panel Control en la PC ADMINISTRATIVA PRINCIPAL (Windows 10 x64).
# - Copia panel y servidor a C:\NicePanel
# - Crea la tarea programada del servidor (arranca al iniciar sesión, sin ventana)
# - Imprime la HUELLA del certificado que los paneles/agentes deben fijar
# - NO abre puertos: eso lo haces tú con el firewall del perfil privado
#
# Uso (PowerShell como administrador):
#   Set-ExecutionPolicy -Scope Process Bypass -Force
#   .\instalar-servidor.ps1 -PanelSetup ".\Nice Panel Control_0.1.0_x64-setup.exe" `
#                           -ServidorExe ".\ciber-servidor.exe" -AdminPassword "TU-CLAVE"
param(
  [Parameter(Mandatory = $true)][string]$PanelSetup,
  [Parameter(Mandatory = $true)][string]$ServidorExe,
  [Parameter(Mandatory = $true)][string]$AdminPassword,
  [string]$Destino = "C:\NicePanel",
  [int]$Puerto = 8787,
  [string]$DbPath = ""
)

$ErrorActionPreference = "Stop"
Write-Host "== Nice Panel Control · instalación de la PC principal =="

if (-not (Test-Path $PanelSetup)) { throw "No existe el instalador del panel: $PanelSetup" }
if (-not (Test-Path $ServidorExe)) { throw "No existe ciber-servidor.exe: $ServidorExe" }
if ($AdminPassword.Length -lt 8) { throw "La contraseña admin debe tener al menos 8 caracteres" }

New-Item -ItemType Directory -Force -Path $Destino | Out-Null
if (-not $DbPath) { $DbPath = Join-Path $Destino "nice-panel.db" }

# 1) Instalar el panel (NSIS, WebView2 offlineInstaller).
Write-Host "Instalando el panel (NSIS)..."
Start-Process -FilePath $PanelSetup -ArgumentList "/S" -Wait

# 2) Copiar servidor.
$srvDest = Join-Path $Destino "ciber-servidor.exe"
Copy-Item $ServidorExe $srvDest -Force
Write-Host "Servidor copiado a $srvDest"

# 3) Tarea programada: servidor al iniciar sesión (evita Session 0 para no tener UI).
#    La contraseña admin se pasa por variable de entorno de usuario SOLO en la
#    primera ejecución (se crea el usuario en SQLite). Luego se recomienda limpiarla.
$cmd = "powershell -NoProfile -WindowStyle Hidden -Command `"\$env:NICEPANEL_ADMIN_PASSWORD='$AdminPassword'; & '$srvDest' --db '$DbPath' --listen 0.0.0.0:$Puerto`""
schtasks /Create /TN "NicePanel-Servidor" /TR $cmd /SC ONLOGON /RL HIGHEST /F | Out-Null
Write-Host "Tarea 'NicePanel-Servidor' creada (arranca al iniciar sesión)."

# 4) Arrancar ya para ver la huella.
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $srvDest
$psi.Arguments = "--db `"$DbPath`" --listen 0.0.0.0:$Puerto"
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.CreateNoWindow = $true
$env:NICEPANEL_ADMIN_PASSWORD = $AdminPassword
$p = [System.Diagnostics.Process]::Start($psi)
Start-Sleep -Seconds 3
try { $p.Kill() } catch {}
$out = $p.StandardOutput.ReadToEnd()
$err = $p.StandardError.ReadToEnd()
Write-Host "----- salida del servidor -----"
Write-Host $out
if ($err) { Write-Host "STDERR: $err" }
$huellaLinea = ($out -split "`n" | Where-Object { $_ -match "huella SHA-256" } | Select-Object -First 1)
Write-Host "`n== ANOTA ESTA HUELLA (la necesitan panel y agentes) =="
Write-Host $huellaLinea

Write-Host "`nSiguientes pasos:"
Write-Host "1) Abrir el panel: escribe https://localhost:$Puerto y la huella de arriba, usuario admin."
Write-Host "2) Firewall SOLO en red privada para el puerto $Puerto:"
Write-Host "   New-NetFirewallRule -DisplayName 'NicePanel LAN' -Direction Inbound -Protocol TCP -LocalPort $Puerto -Profile Private -Action Allow"
Write-Host "3) En la PC secundaria: solo el panel apuntando a https://<IP-de-esta-PC>:$Puerto"
Write-Host "4) En cada PC cliente: enrolar desde el panel y ejecutar instalar-agente.ps1"
Write-Host "5) Anota la IP fija o reserva DHCP de esta PC (nunca expongas el puerto a Internet)."
