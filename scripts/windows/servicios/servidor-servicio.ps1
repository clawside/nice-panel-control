# Script: servidor-servicio.ps1
# Instala y administra ciber-servidor.exe como servicio nativo de Windows
# (NicePanelServer) para Nice Panel Control.
#
# Requiere PowerShell 5.1+ y consola elevada (salvo -Accion estado).
#
# Ejemplos:
#   .\servidor-servicio.ps1 -Accion instalar -OrigenExe "C:\NicePanel\dist" `
#       -AdminPassword "ClaveSegura123" -MigrarDesde "C:\NicePanel"
#   .\servidor-servicio.ps1 -Accion estado
#   .\servidor-servicio.ps1 -Accion actualizar -OrigenExe "C:\NicePanel\dist"
#   .\servidor-servicio.ps1 -Accion detener
#   .\servidor-servicio.ps1 -Accion desinstalar [-BorrarDatos]
#
# Datos y logs fuera de los binarios:
#   C:\ProgramData\NicePanel\data\nice-panel.db  (+ tls\ y catalogo.xlsx)
#   C:\ProgramData\NicePanel\logs\servidor.log
#   C:\ProgramData\NicePanel\logs\instalacion.log

[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)]
  [ValidateSet('instalar', 'actualizar', 'iniciar', 'detener', 'desinstalar', 'estado')]
  [string]$Accion,

  [string]$BinDir = 'C:\Program Files\NicePanel\Servidor',
  [string]$DataDir = 'C:\ProgramData\NicePanel',
  [string]$Listen = '0.0.0.0:8787',
  [string]$OrigenExe = '',
  [string]$AdminPassword = '',
  [string]$MigrarDesde = '',
  [switch]$BorrarDatos
)

$ErrorActionPreference = 'Stop'

$NombreServicio = 'NicePanelServer'
$NombreVisible  = 'Nice Panel Server'
$CuentaServicio = 'NT SERVICE\NicePanelServer'
$ReglaFirewall  = 'NicePanel-LAN'

$LogInstalacion = Join-Path $DataDir 'logs\instalacion.log'

function Escribir-Log {
  param([string]$Mensaje)
  $marca = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
  $linea = "[$marca] $Mensaje"
  try {
    $dirLog = Split-Path -Parent $LogInstalacion
    if (-not (Test-Path -LiteralPath $dirLog)) {
      New-Item -ItemType Directory -Force -Path $dirLog | Out-Null
    }
    Add-Content -Path $LogInstalacion -Value $linea -Encoding UTF8
  } catch {
    # El log no debe impedir la operacion.
  }
  Write-Host $Mensaje
}

function Verificar-Admin {
  $identidad = [Security.Principal.WindowsIdentity]::GetCurrent()
  $principal = New-Object Security.Principal.WindowsPrincipal($identidad)
  if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Este script debe ejecutarse en una consola de PowerShell elevada (Ejecutar como administrador).'
  }
}

function Invoke-Externo {
  param([string]$Archivo, [string]$Argumentos)
  $p = Start-Process -FilePath $Archivo -ArgumentList $Argumentos -Wait -PassThru -NoNewWindow
  return $p.ExitCode
}

function Servicio-Existe {
  & sc.exe query $NombreServicio 2>$null | Out-Null
  return ($LASTEXITCODE -eq 0)
}

function Esperar-Estado {
  param([string]$Objetivo, [int]$TimeoutSeg = 30)
  $limite = (Get-Date).AddSeconds($TimeoutSeg)
  while ((Get-Date) -lt $limite) {
    $srv = Get-Service -Name $NombreServicio -ErrorAction SilentlyContinue
    if ($null -eq $srv) {
      if ($Objetivo -eq 'Gone') { return $true }
    } elseif ($srv.Status.ToString() -eq $Objetivo) {
      return $true
    }
    Start-Sleep -Milliseconds 500
  }
  return $false
}

function Esperar-Borrado {
  param([int]$TimeoutSeg = 30)
  $limite = (Get-Date).AddSeconds($TimeoutSeg)
  while ((Get-Date) -lt $limite) {
    & sc.exe query $NombreServicio 2>$null | Out-Null
    if ($LASTEXITCODE -ne 0) { return $true }
    Start-Sleep -Milliseconds 500
  }
  return $false
}

function Obtener-ListenConfigurado {
  $salida = & sc.exe qc $NombreServicio 2>$null
  if ($LASTEXITCODE -eq 0 -and $salida) {
    $texto = ($salida -join "`n")
    $m = [regex]::Match($texto, '--listen\s+([^\s"]+)')
    if ($m.Success) { return $m.Groups[1].Value }
  }
  return $Listen
}

function Obtener-Puerto {
  param([string]$ListenEf = $Listen)
  $partes = $ListenEf.Split(':')
  $ultimo = $partes[$partes.Length - 1].Trim('"')
  $n = 0
  if (-not [int]::TryParse($ultimo, [ref]$n)) {
    throw "Valor de -Listen invalido: $ListenEf"
  }
  return $n
}

function Test-Puerto {
  param([int]$Puerto)
  try {
    $c = Get-NetTCPConnection -LocalPort $Puerto -State Listen -ErrorAction Stop
    return ($null -ne $c -and @($c).Count -gt 0)
  } catch {
    return $false
  }
}

function Esperar-Puerto {
  param([int]$Puerto, [int]$TimeoutSeg = 20)
  $limite = (Get-Date).AddSeconds($TimeoutSeg)
  while ((Get-Date) -lt $limite) {
    if (Test-Puerto -Puerto $Puerto) { return $true }
    Start-Sleep -Milliseconds 500
  }
  return $false
}

function Detener-Servicio {
  if (-not (Servicio-Existe)) { return }
  $srv = Get-Service -Name $NombreServicio -ErrorAction SilentlyContinue
  if ($null -eq $srv) { return }
  if ($srv.Status.ToString() -ne 'Stopped') {
    Escribir-Log "Deteniendo servicio $NombreServicio (sc stop)..."
    & sc.exe stop $NombreServicio 2>$null | Out-Null
  }
  if (-not (Esperar-Estado -Objetivo 'Stopped' -TimeoutSeg 30)) {
    throw "El servicio $NombreServicio no llego a Stopped en 30 s."
  }
  Escribir-Log "Servicio $NombreServicio detenido."
}

function Eliminar-Servicio {
  if (-not (Servicio-Existe)) { return }
  Detener-Servicio
  Escribir-Log "Eliminando servicio $NombreServicio (sc delete)..."
  & sc.exe delete $NombreServicio 2>$null | Out-Null
  if (-not (Esperar-Borrado -TimeoutSeg 30)) {
    throw "El servicio $NombreServicio no se pudo eliminar en 30 s (puede estar marcado para eliminar)."
  }
  Escribir-Log "Servicio $NombreServicio eliminado."
}

function Esperar-Arranque {
  if (-not (Esperar-Estado -Objetivo 'Running' -TimeoutSeg 30)) {
    $srv = Get-Service -Name $NombreServicio -ErrorAction SilentlyContinue
    $estado = if ($null -eq $srv) { 'no existe' } else { $srv.Status.ToString() }
    throw "El servicio $NombreServicio no quedo Running en 30 s (estado actual: $estado). Revise $DataDir\logs\servidor.log."
  }
  $listenEf = Obtener-ListenConfigurado
  $puerto = Obtener-Puerto -ListenEf $listenEf
  if (-not (Esperar-Puerto -Puerto $puerto -TimeoutSeg 20)) {
    throw "El servicio $NombreServicio esta Running pero el puerto TCP $puerto no aparece en estado Listen. Revise $DataDir\logs\servidor.log."
  }
  Escribir-Log "Servicio $NombreServicio Running y escuchando en TCP $puerto."
}

function Iniciar-Servicio {
  if (-not (Servicio-Existe)) {
    throw "El servicio $NombreServicio no esta instalado. Ejecute primero -Accion instalar."
  }
  $srv = Get-Service -Name $NombreServicio -ErrorAction SilentlyContinue
  if ($null -eq $srv -or $srv.Status.ToString() -ne 'Running') {
    Escribir-Log "Iniciando servicio $NombreServicio (sc start)..."
    & sc.exe start $NombreServicio 2>$null | Out-Null
  }
  Esperar-Arranque
}

function Configurar-Admin {
  if ([string]::IsNullOrWhiteSpace($AdminPassword)) { return }
  [Environment]::SetEnvironmentVariable('NICEPANEL_ADMIN_PASSWORD', $AdminPassword, 'Machine')
  [Environment]::SetEnvironmentVariable('NICEPANEL_ADMIN_USER', 'admin', 'Machine')
  Escribir-Log 'Variables de entorno de maquina configuradas: NICEPANEL_ADMIN_PASSWORD y NICEPANEL_ADMIN_USER=admin.'
}

function Resolver-OrigenExe {
  if ([string]::IsNullOrWhiteSpace($OrigenExe)) {
    throw 'Debe indicar -OrigenExe <carpeta con ciber-servidor.exe>.'
  }
  $ruta = $OrigenExe
  if (Test-Path -LiteralPath $ruta -PathType Container) {
    $ruta = Join-Path $ruta 'ciber-servidor.exe'
  }
  if (-not (Test-Path -LiteralPath $ruta -PathType Leaf)) {
    throw "No se encontro ciber-servidor.exe en: $OrigenExe"
  }
  return (Resolve-Path -LiteralPath $ruta).Path
}

function Limpiar-Legacy {
  # Las tareas legacy pueden no existir (schtasks devuelve error): se ignora.
  $legacy = Get-ScheduledTask -TaskName 'NicePanel-Servidor' -ErrorAction SilentlyContinue
  if ($legacy) {
    Escribir-Log "Quitando tarea programada legacy 'NicePanel-Servidor'..."
    try { Stop-ScheduledTask -TaskName 'NicePanel-Servidor' -ErrorAction SilentlyContinue } catch { }
    try { Unregister-ScheduledTask -TaskName 'NicePanel-Servidor' -Confirm:$false -ErrorAction SilentlyContinue } catch { }
  }
  $procs = Get-Process -Name 'ciber-servidor' -ErrorAction SilentlyContinue
  if ($procs) {
    Escribir-Log 'Deteniendo proceso legacy ciber-servidor.exe...'
    $procs | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 700
  }
}

function Migrar-Datos {
  if ([string]::IsNullOrWhiteSpace($MigrarDesde)) { return }
  if (-not (Test-Path -LiteralPath $MigrarDesde -PathType Container)) {
    throw "La carpeta de -MigrarDesde no existe: $MigrarDesde"
  }
  $dataDest = Join-Path $DataDir 'data'
  New-Item -ItemType Directory -Force -Path $dataDest | Out-Null

  $dbOrigen = Join-Path $MigrarDesde 'nice-panel.db'
  if (-not (Test-Path -LiteralPath $dbOrigen -PathType Leaf)) {
    $alt = Join-Path $MigrarDesde 'data\nice-panel.db'
    if (Test-Path -LiteralPath $alt -PathType Leaf) { $dbOrigen = $alt }
  }
  $dbDest = Join-Path $dataDest 'nice-panel.db'
  if ((Test-Path -LiteralPath $dbOrigen -PathType Leaf) -and (-not (Test-Path -LiteralPath $dbDest))) {
    Copy-Item -LiteralPath $dbOrigen -Destination $dbDest -Force
    Escribir-Log "Base migrada: $dbOrigen -> $dbDest"
  } elseif (Test-Path -LiteralPath $dbDest) {
    Escribir-Log "Migracion: la base destino ya existe, no se sobrescribe ($dbDest)."
  } else {
    Escribir-Log "Migracion: no se encontro nice-panel.db en $MigrarDesde."
  }

  $tlsOrigen = Join-Path $MigrarDesde 'tls'
  $tlsDest = Join-Path $dataDest 'tls'
  if ((Test-Path -LiteralPath $tlsOrigen -PathType Container) -and (-not (Test-Path -LiteralPath $tlsDest))) {
    Copy-Item -LiteralPath $tlsOrigen -Destination $tlsDest -Recurse -Force
    Escribir-Log "Certificados TLS migrados: $tlsOrigen -> $tlsDest"
  } elseif (Test-Path -LiteralPath $tlsDest) {
    Escribir-Log "Migracion: la carpeta tls destino ya existe, no se sobrescribe ($tlsDest)."
  }

  $catOrigen = Join-Path $MigrarDesde 'catalogo.xlsx'
  $catDest = Join-Path $dataDest 'catalogo.xlsx'
  if ((Test-Path -LiteralPath $catOrigen -PathType Leaf) -and (-not (Test-Path -LiteralPath $catDest))) {
    Copy-Item -LiteralPath $catOrigen -Destination $catDest -Force
    Escribir-Log "Catalogo migrado: $catOrigen -> $catDest"
  }
}

function Configurar-Acl {
  $aclArgs = '"{0}" /inheritance:r /grant:r "SYSTEM:(OI)(CI)F" "BUILTIN\Administrators:(OI)(CI)F" "{1}:(OI)(CI)M"' -f $DataDir, $CuentaServicio
  $code = Invoke-Externo 'icacls.exe' $aclArgs
  if ($code -ne 0) { throw "icacls fallo sobre $DataDir (codigo $code)." }

  $aclBin = '"{0}" /grant "{1}:(OI)(CI)RX"' -f $BinDir, $CuentaServicio
  $codeBin = Invoke-Externo 'icacls.exe' $aclBin
  if ($codeBin -ne 0) { throw "icacls fallo sobre $BinDir (codigo $codeBin)." }
  Escribir-Log "Permisos aplicados en $DataDir y $BinDir (SYSTEM, Administrators, $CuentaServicio)."
}

function Configurar-Firewall {
  param([int]$Puerto)
  try {
    $reglas = Get-NetFirewallRule -DisplayName $ReglaFirewall -ErrorAction SilentlyContinue
    if ($reglas) {
      $reglas | Remove-NetFirewallRule -ErrorAction SilentlyContinue
    }
    New-NetFirewallRule -DisplayName $ReglaFirewall -Direction Inbound -Action Allow `
      -Protocol TCP -LocalPort $Puerto -Profile Private | Out-Null
    Escribir-Log "Regla de firewall '$ReglaFirewall' creada: TCP $Puerto, solo perfil Private."
  } catch {
    throw "No se pudo configurar el firewall: $($_.Exception.Message)"
  }
}

function Crear-Servicio {
  $exe = Join-Path $BinDir 'ciber-servidor.exe'
  $db = Join-Path $DataDir 'data\nice-panel.db'

  # sc.exe exige el valor de binPath entre comillas y las comillas internas
  # escapadas con backslash; Start-Process pasa el argumento tal cual.
  $argCreate = 'create {0} binPath= "\"{1}\" --service --db \"{2}\" --listen {3}" start= auto obj= "{4}" DisplayName= "{5}"' -f $NombreServicio, $exe, $db, $Listen, $CuentaServicio, $NombreVisible
  $code = Invoke-Externo 'sc.exe' $argCreate
  if ($code -ne 0) { throw "sc.exe create fallo (codigo $code)." }
  Escribir-Log "Servicio $NombreServicio creado (inicio automatico, cuenta $CuentaServicio)."

  $desc = 'description {0} "Servidor central de Nice Panel Control (LAN)"' -f $NombreServicio
  $code = Invoke-Externo 'sc.exe' $desc
  if ($code -ne 0) { throw "sc.exe description fallo (codigo $code)." }

  $rec = 'failure {0} reset= 86400 actions= restart/5000/restart/15000/restart/30000' -f $NombreServicio
  $code = Invoke-Externo 'sc.exe' $rec
  if ($code -ne 0) { throw "sc.exe failure fallo (codigo $code)." }

  $ff = 'failureflag {0} 1' -f $NombreServicio
  $code = Invoke-Externo 'sc.exe' $ff
  if ($code -ne 0) { throw "sc.exe failureflag fallo (codigo $code)." }
  Escribir-Log 'Recuperacion configurada: reinicios progresivos 5 s / 15 s / 30 s (reset 86400 s).'
}

function Instalar {
  Verificar-Admin
  $exeOrigen = Resolver-OrigenExe
  Escribir-Log "== Instalacion de $NombreServicio =="

  New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $DataDir 'data') | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $DataDir 'logs') | Out-Null

  Configurar-Admin

  # Reinstalacion idempotente: parar y borrar el servicio previo antes de copiar.
  Eliminar-Servicio
  # Retirar la tarea programada legacy y cualquier proceso ciber-servidor suelto.
  Limpiar-Legacy

  $exeDest = Join-Path $BinDir 'ciber-servidor.exe'
  Copy-Item -LiteralPath $exeOrigen -Destination $exeDest -Force
  Escribir-Log "Ejecutable copiado: $exeOrigen -> $exeDest"

  Migrar-Datos

  Crear-Servicio
  Configurar-Acl
  $puerto = Obtener-Puerto -ListenEf $Listen
  Configurar-Firewall -Puerto $puerto

  Iniciar-Servicio
  $logSrv = Join-Path $DataDir 'logs\servidor.log'
  Escribir-Log "Instalacion completa. Log del servidor: $logSrv"
}

function Actualizar {
  Verificar-Admin
  if (-not (Servicio-Existe)) {
    throw "El servicio $NombreServicio no esta instalado. Ejecute -Accion instalar."
  }
  $exeOrigen = Resolver-OrigenExe
  Escribir-Log "== Actualizacion de $NombreServicio =="

  Configurar-Admin
  Detener-Servicio
  $exeDest = Join-Path $BinDir 'ciber-servidor.exe'
  if (-not (Test-Path -LiteralPath $BinDir)) {
    New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
  }
  Copy-Item -LiteralPath $exeOrigen -Destination $exeDest -Force
  Escribir-Log "Ejecutable actualizado: $exeOrigen -> $exeDest"
  Iniciar-Servicio
  Escribir-Log 'Actualizacion completa.'
}

function Desinstalar {
  Verificar-Admin
  Escribir-Log "== Desinstalacion de $NombreServicio =="
  if (Servicio-Existe) {
    Detener-Servicio
    Escribir-Log "Eliminando servicio $NombreServicio (sc delete)..."
    & sc.exe delete $NombreServicio 2>$null | Out-Null
    if (-not (Esperar-Borrado -TimeoutSeg 30)) {
      throw "El servicio $NombreServicio no se pudo eliminar en 30 s."
    }
    Escribir-Log "Servicio $NombreServicio eliminado."
  } else {
    Escribir-Log "El servicio $NombreServicio no estaba instalado."
  }

  try {
    $reglas = Get-NetFirewallRule -DisplayName $ReglaFirewall -ErrorAction SilentlyContinue
    if ($reglas) { $reglas | Remove-NetFirewallRule -ErrorAction SilentlyContinue }
  } catch { }

  if ($BorrarDatos) {
    if (Test-Path -LiteralPath $DataDir) {
      # OJO: $DataDir puede ser compartido con el agente (C:\ProgramData\NicePanel\agente).
      # Solo se borran las rutas propias del servidor (BD/TLS/catalogo y sus logs).
      Escribir-Log "Borrando datos del servidor en $DataDir (-BorrarDatos: data y logs del servidor)..."
      foreach ($sub in @('data', 'logs')) {
        $ruta = Join-Path $DataDir $sub
        if (Test-Path -LiteralPath $ruta) {
          if ($sub -eq 'logs') {
            Get-ChildItem -LiteralPath $ruta -File -Filter '*servidor*' -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
            Get-ChildItem -LiteralPath $ruta -File -Filter 'instalacion.log' -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
          } else {
            Remove-Item -LiteralPath $ruta -Recurse -Force
          }
        }
      }
      Write-Host "Datos del servidor eliminados de $DataDir (se conserva la carpeta del agente si existe)."
    } else {
      Write-Host "No existe $DataDir (nada que borrar)."
    }
  }
  Write-Host 'Desinstalacion completa.'
}

function Estado {
  Write-Host "== Nice Panel Server - estado =="
  $srv = Get-Service -Name $NombreServicio -ErrorAction SilentlyContinue
  if ($null -eq $srv) {
    Write-Host "Servicio ${NombreServicio}: NO INSTALADO"
  } else {
    Write-Host ("Servicio {0}: {1} (inicio: {2})" -f $NombreServicio, $srv.Status, $srv.StartType)
    try {
      $wmi = Get-CimInstance Win32_Service -Filter "Name='$NombreServicio'" -ErrorAction Stop
      if ($wmi) {
        Write-Host ("Ruta: {0}" -f $wmi.PathName)
        Write-Host ("Cuenta: {0}" -f $wmi.StartName)
      }
    } catch { }
    try {
      $q = (& sc.exe qfailure $NombreServicio 2>$null) -join "`n"
      $m = [regex]::Match($q, 'RESET_PERIOD\s*:\s*(\w+)')
      if ($m.Success) { Write-Host ("Recuperacion configurada: reset {0}" -f $m.Groups[1].Value) }
    } catch { }
  }

  $listenEf = if ($null -ne $srv) { Obtener-ListenConfigurado } else { $Listen }
  $puerto = Obtener-Puerto -ListenEf $listenEf
  $escucha = if (Test-Puerto -Puerto $puerto) { 'SI' } else { 'NO' }
  Write-Host ("Listen configurado: {0} (puerto TCP {1} en escucha: {2})" -f $listenEf, $puerto, $escucha)

  try {
    $regla = Get-NetFirewallRule -DisplayName $ReglaFirewall -ErrorAction SilentlyContinue
    if ($regla) { Write-Host ("Firewall: regla '{0}' presente" -f $ReglaFirewall) }
    else { Write-Host ("Firewall: regla '{0}' ausente" -f $ReglaFirewall) }
  } catch { }

  $logSrv = Join-Path $DataDir 'logs\servidor.log'
  if (Test-Path -LiteralPath $logSrv) {
    Write-Host "--- ultimas lineas de $logSrv ---"
    Get-Content -LiteralPath $logSrv -Tail 20 -ErrorAction SilentlyContinue | ForEach-Object { Write-Host $_ }
  } else {
    Write-Host "Sin log de servidor en $logSrv"
    if (Test-Path -LiteralPath $LogInstalacion) {
      Write-Host "--- ultimas lineas de $LogInstalacion ---"
      Get-Content -LiteralPath $LogInstalacion -Tail 15 -ErrorAction SilentlyContinue | ForEach-Object { Write-Host $_ }
    }
  }
}

switch ($Accion) {
  'instalar'     { Instalar }
  'actualizar'   { Actualizar }
  'iniciar'      { Verificar-Admin; Iniciar-Servicio }
  'detener'      { Verificar-Admin; Detener-Servicio }
  'desinstalar'  { Desinstalar }
  'estado'       { Estado }
}
