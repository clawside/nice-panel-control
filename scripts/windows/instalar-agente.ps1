# Script: instalar-agente.ps1
# Instala el agente en una PC CLIENTE (Windows 10 x64, 4 GB RAM).
# - Copia ciber-agente.exe a C:\NicePanelAgente
# - Escribe agente.json (token emitido por el panel al "Enrolar" esa PC)
# - Crea una tarea programada que lo arranca al iniciar sesión del usuario cliente
#   (proceso ligero, sin WebView)
#
# Uso (PowerShell como administrador):
#   .\instalar-agente.ps1 -AgenteExe ".\ciber-agente.exe" -PcId "PC-01" `
#     -Servidor "https://192.168.1.10:8787" -Token "TOKEN-DEL-PANEL" -Huella "64-hex"
param(
  [Parameter(Mandatory = $true)][string]$AgenteExe,
  [Parameter(Mandatory = $true)][string]$PcId,
  [Parameter(Mandatory = $true)][string]$Servidor,
  [Parameter(Mandatory = $true)][string]$Token,
  [Parameter(Mandatory = $true)][string]$Huella,
  [string]$Destino = "C:\NicePanelAgente"
)

$ErrorActionPreference = "Stop"
Write-Host "== Nice Panel Control · instalación del agente ($PcId) =="

if (-not (Test-Path $AgenteExe)) { throw "No existe ciber-agente.exe: $AgenteExe" }
if ($Huella.Length -ne 64) { throw "La huella debe ser SHA-256 en hex de 64 caracteres" }

New-Item -ItemType Directory -Force -Path $Destino | Out-Null
$agDest = Join-Path $Destino "ciber-agente.exe"
$cfgPath = Join-Path $Destino "agente.json"
Copy-Item $AgenteExe $agDest -Force

$cfg = @{
  servidor      = $Servidor
  pc_id         = $PcId
  token         = $Token
  huella_cert   = $Huella.ToLower()
  intervalo_seg = 10
  backoff_max_seg = 60
  dev_insecure  = $false
} | ConvertTo-Json -Depth 3
Set-Content -Path $cfgPath -Value $cfg -Encoding UTF8
# Permisos: solo administradores y el usuario de la PC (token = secreto).
icacls $cfgPath /inheritance:r /grant:r "Administrators:(R,W)" "$env:USERNAME:(R)" | Out-Null

$cmd = "`"$agDest`" --config `"$cfgPath`""
schtasks /Create /TN "NicePanel-Agente-$PcId" /TR $cmd /SC ONLOGON /RL HIGHEST /F | Out-Null
Write-Host "Tarea 'NicePanel-Agente-$PcId' creada (arranca con la sesión)."

# Arranque inmediato de prueba.
Start-Process -FilePath $agDest -ArgumentList @("--config", $cfgPath, "--una-vez") -Wait -NoNewWindow
Write-Host "Prueba de heartbeat terminada. Si NO ves error, el agente conectó."
Write-Host "Para detener: schtasks /End /TN NicePanel-Agente-$PcId"
Write-Host "Para desinstalar: schtasks /Delete /TN NicePanel-Agente-$PcId /F; Remove-Item -Recurse $Destino"
Write-Host "IMPORTANTE: no compartas $cfgPath; contiene el token de esta PC."
