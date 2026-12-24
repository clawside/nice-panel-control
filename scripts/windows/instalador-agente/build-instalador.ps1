# build-instalador.ps1 — Compila NicePanel-Agent-Setup.exe (NSIS) con los
# binarios ya compilados (ciber-agente.exe y nice-panel-puesto.exe, estáticos).
#
# Uso:
#   .\build-instalador.ps1 -ReleaseDir C:\NicePanel\src\target\x86_64-pc-windows-msvc\release
#
# Sale con 0 si generó el instalador; imprime INSTALADOR_OK <ruta> <bytes>.
[CmdletBinding()]
param(
  [string]$ReleaseDir = "",
  [string]$OutDir = "",
  [string]$Makensis = ""
)
$ErrorActionPreference = "Stop"
$aqui = Split-Path -Parent $MyInvocation.MyCommand.Path
$repo = (Resolve-Path (Join-Path $aqui "..\..\..")).Path

if ([string]::IsNullOrWhiteSpace($ReleaseDir)) {
  $ReleaseDir = Join-Path $repo "target\x86_64-pc-windows-msvc\release"
}
if ([string]::IsNullOrWhiteSpace($OutDir)) { $OutDir = $ReleaseDir }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$agente = Join-Path $ReleaseDir "ciber-agente.exe"
$puesto = Join-Path $ReleaseDir "nice-panel-puesto.exe"
foreach ($f in @($agente, $puesto)) {
  if (-not (Test-Path $f)) { throw "No existe $f. Compile primero el workspace (ciber-agente y nice-panel-puesto)." }
}

# --- Localizar makensis -----------------------------------------------------
if ([string]::IsNullOrWhiteSpace($Makensis)) {
  $cands = @()
  $cmd = Get-Command makensis -ErrorAction SilentlyContinue
  if ($cmd) { $cands += $cmd.Source }
  $cands += (Join-Path $env:LOCALAPPDATA "tauri\NSIS-3.13\makensis.exe")
  if (${env:ProgramFiles(x86)}) { $cands += (Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe") }
  if ($env:ProgramFiles) { $cands += (Join-Path $env:ProgramFiles "NSIS\makensis.exe") }
  foreach ($c in $cands) {
    if ($c -and (Test-Path $c)) { $Makensis = $c; break }
  }
}
if ([string]::IsNullOrWhiteSpace($Makensis) -or -not (Test-Path $Makensis)) {
  throw "No se encontró makensis.exe. Instale NSIS 3 (Unicode) o pase -Makensis."
}
Write-Host "makensis = $Makensis"

# --- Preparar payload -------------------------------------------------------
$stage = Join-Path $ReleaseDir "agent-setup-payload"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item $agente $stage -Force
Copy-Item $puesto $stage -Force
Copy-Item (Join-Path $repo "scripts\windows\servicios\agente-servicio.ps1") $stage -Force
Copy-Item (Join-Path $aqui "np-agente-setup.ps1") $stage -Force
$icon = Join-Path $repo "apps\panel\src-tauri\icons\icon.ico"
if (-not (Test-Path $icon)) { throw "No existe el icono $icon" }

# --- Compilar ---------------------------------------------------------------
$nsi = Join-Path $aqui "agente-setup.nsi"
$outExe = Join-Path $OutDir "NicePanel-Agent-Setup.exe"
if (Test-Path $outExe) { Remove-Item $outExe -Force }

& $Makensis "/INPUTCHARSET" "UTF8" "/DPAYLOAD_DIR=$stage" "/DICON_FILE=$icon" "/DOUTFILE=$outExe" "$nsi"
$code = $LASTEXITCODE
if ($code -ne 0 -or -not (Test-Path $outExe)) {
  throw "makensis falló (código $code)"
}
$bytes = (Get-Item $outExe).Length
Write-Host ("INSTALADOR_OK " + $outExe + " " + $bytes)
