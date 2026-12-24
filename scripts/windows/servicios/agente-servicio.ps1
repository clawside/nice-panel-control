# =============================================================================
# agente-servicio.ps1 — Instalador idempotente del servicio NicePanelAgent
# (ciber-agente como servicio nativo de Windows + interfaz de puesto
# nice-panel-puesto.exe en la sesión del usuario estándar) — FASE 9.
#
# Uso (PowerShell como administrador):
#   .\agente-servicio.ps1 -Accion instalar  -OrigenExe "C:\ruta\release" `
#       -OrigenConfig "C:\ruta\agente.json" -Usuario "Cyber"
#   .\agente-servicio.ps1 -Accion actualizar -OrigenExe "..."
#   .\agente-servicio.ps1 -Accion iniciar | detener | estado | mantenimiento
#   .\agente-servicio.ps1 -Accion desinstalar [-BorrarDatos]
#
# Códigos de salida: 0 = OK · 1 = error de operación · 2 = parámetros/origen
# inválido · 5 = se requieren privilegios de administrador.
# =============================================================================
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)]
  [ValidateSet('instalar', 'actualizar', 'iniciar', 'detener', 'desinstalar', 'estado', 'mantenimiento')]
  [string]$Accion,

  [string]$BinDir = "C:\Program Files\NicePanel\Agente",
  [string]$DataDir = "C:\ProgramData\NicePanel\agente",
  [string]$Usuario = "Cyber",
  [string]$OrigenExe = "",
  [string]$OrigenConfig = "",
  [switch]$BorrarDatos
)

$ErrorActionPreference = "Stop"
$NOMBRE_SERVICIO = "NicePanelAgent"
$TAREA_UI = "NicePanel-Agente-UI"
$NOMBRE_EXE_AGENTE = "ciber-agente.exe"
$NOMBRE_EXE_PUESTO = "nice-panel-puesto.exe"

# ---------------------------------------------------------------------------
# Utilidades
# ---------------------------------------------------------------------------
function Confirmar-Admin {
  $id = [Security.Principal.WindowsIdentity]::GetCurrent()
  $p = New-Object Security.Principal.WindowsPrincipal($id)
  if (-not $p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host "ERROR: este script requiere una consola de PowerShell como administrador."
    exit 5
  }
}

$script:SinLog = $false

function Write-Log {
  param([string]$Msg)
  $ts = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ")
  $line = "$ts $Msg"
  Write-Host $line
  if ($script:SinLog) { return }
  try {
    $logDir = Join-Path $DataDir "logs"
    if (-not (Test-Path $logDir)) { New-Item -ItemType Directory -Force -Path $logDir | Out-Null }
    $logFile = Join-Path $logDir "instalacion.log"
    $enc = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::AppendAllText($logFile, $line + "`r`n", $enc)
  } catch { }
}

function Escribir-ConfigUtf8SinBom {
  param([string]$Ruta, [string]$Texto)
  $enc = New-Object System.Text.UTF8Encoding($false)
  [IO.File]::WriteAllText($Ruta, $Texto, $enc)
}

function Obtener-SidUsuario {
  param([string]$Nombre)
  try {
    $u = Get-LocalUser -Name $Nombre -ErrorAction Stop
    if ($u -and $u.SID) { return $u.SID.Value }
  } catch { }
  try {
    $nt = New-Object System.Security.Principal.NTAccount($Nombre)
    $sid = $nt.Translate([Security.Principal.SecurityIdentifier])
    return $sid.Value
  } catch { }
  return $null
}

function Usuario-Conectado {
  param([string]$Nombre)
  try {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $salida = (& quser.exe 2>&1) -join "`n"
    $ErrorActionPreference = $prev
    if ($salida -match "(?im)^\s*>?\s*$([regex]::Escape($Nombre))\b") { return $true }
  } catch { }
  return $false
}

function Esperar-ServicioEstado {
  param([string]$Estado, [int]$TimeoutSeg = 25)
  $fin = (Get-Date).AddSeconds($TimeoutSeg)
  while ((Get-Date) -lt $fin) {
    $svc = Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue
    if ($svc -and [string]$svc.Status -eq $Estado) { return $true }
    Start-Sleep -Milliseconds 500
  }
  $svc = Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue
  return ($svc -and [string]$svc.Status -eq $Estado)
}

function Esperar-ServicioEliminado {
  param([int]$TimeoutSeg = 30)
  $fin = (Get-Date).AddSeconds($TimeoutSeg)
  while ((Get-Date) -lt $fin) {
    $svc = Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue
    if (-not $svc) { return $true }
    Start-Sleep -Milliseconds 500
  }
  return $false
}

function Invoke-Sc {
  param([string[]]$Argumentos, [switch]$PermitirFallo)
  # Start-Process pasa la línea de argumentos tal cual (con comillas internas);
  # invocar `sc.exe @args` en PowerShell 5.1 se come las comillas del binPath.
  $linea = ($Argumentos -join " ")
  Write-Log ("  > sc.exe " + $linea)
  $p = Start-Process -FilePath "sc.exe" -ArgumentList $linea -Wait -PassThru -NoNewWindow
  $codigo = $p.ExitCode
  if ($codigo -ne 0 -and -not $PermitirFallo) {
    throw "Falló 'sc.exe $linea' (código $codigo)"
  }
  return $codigo
}

function Matar-ProcesoSilencioso {
  param([string]$NombreProceso)
  $procs = Get-Process -Name $NombreProceso -ErrorAction SilentlyContinue
  if ($procs) {
    foreach ($p in $procs) {
      try {
        Stop-Process -Id $p.Id -Force -ErrorAction Stop
        Write-Log "  proceso $NombreProceso (PID $($p.Id)) detenido"
      } catch {
        Write-Log "  aviso: no se pudo detener $NombreProceso (PID $($p.Id)): $($_.Exception.Message)"
      }
    }
  }
}

function Detener-Interfaz {
  try {
    $t = Get-ScheduledTask -TaskName $TAREA_UI -ErrorAction SilentlyContinue
    if ($t) {
      Stop-ScheduledTask -TaskName $TAREA_UI -ErrorAction SilentlyContinue
      Write-Log "  tarea $TAREA_UI detenida"
    }
  } catch { Write-Log "  aviso: Stop-ScheduledTask ${TAREA_UI}: $($_.Exception.Message)" }
  Matar-ProcesoSilencioso "nice-panel-puesto"
}

function Detener-ServicioAgente {
  $svc = Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue
  if ($svc) {
    if ([string]$svc.Status -ne "Stopped") {
      Write-Log "Deteniendo servicio $NOMBRE_SERVICIO..."
      $null = Invoke-Sc -Argumentos @("stop", $NOMBRE_SERVICIO) -PermitirFallo
      if (-not (Esperar-ServicioEstado -Estado "Stopped" -TimeoutSeg 30)) {
        Write-Log "  aviso: el servicio no llegó a Stopped en 30s; se intenta terminar el proceso"
        Matar-ProcesoSilencioso "ciber-agente"
      }
    } else {
      Write-Log "  servicio $NOMBRE_SERVICIO ya estaba detenido"
    }
  } else {
    Write-Log "  servicio $NOMBRE_SERVICIO no está instalado"
  }
}

function Eliminar-TareasLegacy {
  Write-Log "Limpiando tareas programadas legadas del agente de consola..."
  try {
    $tareas = Get-ScheduledTask -ErrorAction SilentlyContinue | Where-Object {
      $_.TaskName -like "NicePanel-Agente-*" -and $_.TaskName -ne $TAREA_UI
    }
    foreach ($t in $tareas) {
      try { Stop-ScheduledTask -TaskName $t.TaskName -ErrorAction SilentlyContinue } catch { }
      try {
        Unregister-ScheduledTask -TaskName $t.TaskName -Confirm:$false -ErrorAction Stop
        Write-Log "  tarea legada eliminada: $($t.TaskName)"
      } catch {
        Write-Log "  aviso: no se pudo eliminar la tarea legada $($t.TaskName): $($_.Exception.Message)"
      }
    }
  } catch {
    Write-Log "  aviso: no se pudieron enumerar tareas programadas: $($_.Exception.Message)"
  }
  # Procesos de consola ciber-agente.exe (sin --service) que sigan vivos.
  try {
    $procs = Get-CimInstance Win32_Process -Filter "Name='ciber-agente.exe'" -ErrorAction SilentlyContinue
    foreach ($p in $procs) {
      $cmd = [string]$p.CommandLine
      if ($cmd -notmatch "--service") {
        try {
          Stop-Process -Id $p.ProcessId -Force -ErrorAction Stop
          Write-Log "  proceso legado ciber-agente (PID $($p.ProcessId)) detenido"
        } catch {
          Write-Log "  aviso: no se pudo detener ciber-agente legado (PID $($p.ProcessId))"
        }
      }
    }
  } catch { }
}

function Asegurar-Directorios {
  foreach ($d in @($BinDir, $DataDir, (Join-Path $DataDir "logs"))) {
    if (-not (Test-Path $d)) {
      New-Item -ItemType Directory -Force -Path $d | Out-Null
      Write-Log "  directorio creado: $d"
    }
  }
}

function Copiar-Binarios {
  if ([string]::IsNullOrWhiteSpace($OrigenExe)) {
    throw "Falta -OrigenExe (carpeta con $NOMBRE_EXE_AGENTE y $NOMBRE_EXE_PUESTO compilados)"
  }
  $origAgente = Join-Path $OrigenExe $NOMBRE_EXE_AGENTE
  $origPuesto = Join-Path $OrigenExe $NOMBRE_EXE_PUESTO
  foreach ($f in @($origAgente, $origPuesto)) {
    if (-not (Test-Path $f)) { throw "No existe el binario de origen: $f" }
  }
  $destAgente = Join-Path $BinDir $NOMBRE_EXE_AGENTE
  $destPuesto = Join-Path $BinDir $NOMBRE_EXE_PUESTO
  try {
    Copy-Item -Path $origAgente -Destination $destAgente -Force
    Copy-Item -Path $origPuesto -Destination $destPuesto -Force
  } catch {
    throw "No se pudieron copiar los binarios (¿están en uso?): $($_.Exception.Message)"
  }
  Write-Log "  binarios copiados a $BinDir"
}

function Asegurar-Config {
  param([string]$SidUsuario)
  $cfgPath = Join-Path $DataDir "agente.json"
  $hayOrigen = (-not [string]::IsNullOrWhiteSpace($OrigenConfig)) -and (Test-Path $OrigenConfig)
  if (-not (Test-Path $cfgPath)) {
    if ($hayOrigen) {
      Copy-Item -Path $OrigenConfig -Destination $cfgPath -Force
      Write-Log "  agente.json copiado desde $OrigenConfig"
    } else {
      Write-Log "  AVISO: no existe $cfgPath y no se pasó -OrigenConfig; el servicio no podrá conectar hasta crearlo"
      return
    }
  } elseif ($hayOrigen) {
    # El instalador acaba de enrolar la estación (token nuevo): reemplazar la
    # configuración anterior y guardar respaldo. Reparar/actualizar no pasan
    # -OrigenConfig, así que conservan la configuración existente.
    try { Copy-Item -Path $cfgPath -Destination ($cfgPath + ".bak") -Force -ErrorAction SilentlyContinue } catch { }
    Copy-Item -Path $OrigenConfig -Destination $cfgPath -Force
    Write-Log "  agente.json reemplazado por la nueva configuración enrolada (respaldo: agente.json.bak)"
  }
  # Reescribir compacto UTF-8 sin BOM garantizando ui_sid (si se conoce el SID).
  try {
    $raw = [IO.File]::ReadAllText($cfgPath)
    if ($raw.Length -gt 0 -and $raw[0] -eq [char]0xFEFF) { $raw = $raw.Substring(1) }
    $obj = $raw | ConvertFrom-Json
    $cambio = $false
    if ($SidUsuario) {
      $actual = $null
      if ($obj.PSObject.Properties['ui_sid']) { $actual = [string]$obj.ui_sid }
      if ($actual -ne $SidUsuario) {
        $obj | Add-Member -NotePropertyName "ui_sid" -NotePropertyValue $SidUsuario -Force
        $cambio = $true
        Write-Log "  agente.json: ui_sid=$SidUsuario"
      } else {
        Write-Log "  agente.json: ui_sid ya estaba correcto"
      }
      # Fase 11: también se guarda el nombre del usuario del puesto para que el
      # servicio informe si hay sesión interactiva (usuario_interactivo).
      $usuarioActual = $null
      if ($obj.PSObject.Properties['ui_usuario']) { $usuarioActual = [string]$obj.ui_usuario }
      if ($Usuario -and $usuarioActual -ne $Usuario) {
        $obj | Add-Member -NotePropertyName "ui_usuario" -NotePropertyValue $Usuario -Force
        $cambio = $true
      }
    } else {
      # Sin SID no hay DACL del pipe del puesto: cancelar (no usar permisos amplios).
      throw "No se pudo obtener el SID del usuario del puesto '$Usuario'; no se puede proteger el pipe de la interfaz."
    }
    if ($cambio -or $true) {
      # Normaliza a JSON compacto UTF-8 sin BOM (idempotente).
      $out = $obj | ConvertTo-Json -Depth 10 -Compress
      Escribir-ConfigUtf8SinBom -Ruta $cfgPath -Texto $out
    }
  } catch {
    Write-Log "  ERROR: no se pudo actualizar la configuración ${cfgPath}: $($_.Exception.Message)"
    throw
  }
}

function Aplicar-AclDatos {
  Write-Log "Aplicando ACL a $DataDir (sin herencia; SYSTEM y Administradores F, NT SERVICE\NicePanelAgent M)..."
  $icArgs = @(
    $DataDir, "/inheritance:r", "/grant:r",
    "*S-1-5-18:(OI)(CI)F",
    "*S-1-5-32-544:(OI)(CI)F",
    ("NT SERVICE\" + $NOMBRE_SERVICIO + ":(OI)(CI)M"),
    "/T", "/C"
  )
  try {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $salida = & icacls.exe @icArgs 2>&1
    $rc = $LASTEXITCODE
    $ErrorActionPreference = $prev
    if ($rc -ne 0) {
      Write-Log "  ERROR: icacls devolvió código $rc al aplicar ACL a $DataDir"
      throw "No se pudieron aplicar las ACL de $DataDir (icacls $rc). Instalación cancelada."
    }
    Write-Log "  ACL aplicada correctamente"
  } catch {
    if ($_.Exception.Message -like '*icacls*' -or $_.Exception.Message -like '*ACL*') { throw }
    throw "No se pudieron aplicar las ACL de $DataDir : $($_.Exception.Message)"
  }
}

function Verificar-AclDatos {
  # Verificación estricta: en $DataDir (agente.json, respaldos, logs y demás)
  # solo pueden tener acceso ACE explícitas (no heredadas) de SYSTEM, el grupo
  # Administradores y la cuenta del servicio. Cualquier otro principal o ACE
  # heredada se considera insegura y cancela la instalación.
  $permitidos = @("S-1-5-18", "S-1-5-32-544")
  try {
    $svcSid = (New-Object System.Security.Principal.NTAccount("NT SERVICE\$NOMBRE_SERVICIO")).Translate([System.Security.Principal.SecurityIdentifier]).Value
    $permitidos += $svcSid
  } catch {
    Write-Log "  AVISO: no se resolvió el SID del servicio; se exigirá prefijo S-1-5-80- (servicio) además de SYSTEM/Administradores"
  }
  $objetivos = @()
  $objetivos += Get-Item -LiteralPath $DataDir
  $objetivos += Get-ChildItem -LiteralPath $DataDir -Recurse -Force -ErrorAction SilentlyContinue
  foreach ($obj in $objetivos) {
    $acl = Get-Acl -LiteralPath $obj.FullName
    foreach ($regla in $acl.Access) {
      $sid = $null
      try { $sid = $regla.IdentityReference.Translate([System.Security.Principal.SecurityIdentifier]).Value } catch { }
      if ($null -eq $sid) { throw "ACL de $($obj.FullName): principal no resoluble ($($regla.IdentityReference)). Instalación cancelada." }
      $esServicio = ($sid -like 'S-1-5-80-*')
      if ($regla.IsInherited) { throw "ACL de $($obj.FullName): contiene permisos heredados (no debe quedar herencia). Instalación cancelada." }
      if (-not ($permitidos -contains $sid) -and -not $esServicio) {
        throw "ACL de $($obj.FullName): acceso para principal no autorizado ($($regla.IdentityReference) / $sid). Instalación cancelada."
      }
      if (($regla.FileSystemRights -band [System.Security.AccessControl.FileSystemRights]::ChangePermissions) -or
          ($regla.FileSystemRights -band [System.Security.AccessControl.FileSystemRights]::TakeOwnership)) {
        # Administradores y SYSTEM sí pueden cambiar permisos; nadie más.
        if (-not ($permitidos -contains $sid)) {
          throw "ACL de $($obj.FullName): $($regla.IdentityReference) puede cambiar permisos sin ser Administradores/SYSTEM. Instalación cancelada."
        }
      }
    }
  }
  Write-Log "  ACL verificada en $($objetivos.Count) objeto(s) de $DataDir (solo SYSTEM, Administradores y servicio)"
}

function Crear-Servicio {
  $exeAgente = Join-Path $BinDir $NOMBRE_EXE_AGENTE
  $cfgPath = Join-Path $DataDir "agente.json"
  # sc.exe: binPath va entre comillas y las comillas internas escapadas con \"
  $binPath = '"' + '\"' + $exeAgente + '\" --service --config \"' + $cfgPath + '\"' + '"'
  Write-Log "Creando servicio $NOMBRE_SERVICIO..."
  $null = Invoke-Sc -Argumentos @(
    "create", $NOMBRE_SERVICIO,
    "binPath=", $binPath,
    "start=", "auto",
    "obj=", ('"NT SERVICE\' + $NOMBRE_SERVICIO + '"'),
    "DisplayName=", '"Nice Panel Agent"'
  )
  $null = Invoke-Sc -Argumentos @("description", $NOMBRE_SERVICIO, '"Servicio nativo del agente de Nice Panel Control (heartbeat TLS y pipe del puesto)."') -PermitirFallo
  $null = Invoke-Sc -Argumentos @("sidtype", $NOMBRE_SERVICIO, "unrestricted") -PermitirFallo
  $null = Invoke-Sc -Argumentos @("failure", $NOMBRE_SERVICIO, "reset=", "86400", "actions=", "restart/5000/restart/15000/restart/30000") -PermitirFallo
  $null = Invoke-Sc -Argumentos @("failureflag", $NOMBRE_SERVICIO, "1") -PermitirFallo
  Write-Log "  servicio creado (auto, cuenta NT SERVICE\$NOMBRE_SERVICIO, failure actions)"
}

function Iniciar-Servicio {
  $svc = Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue
  if (-not $svc) {
    Write-Log "ERROR: el servicio $NOMBRE_SERVICIO no está instalado"
    exit 1
  }
  if ([string]$svc.Status -eq "Running") {
    Write-Log "  servicio $NOMBRE_SERVICIO ya está Running"
    return
  }
  Write-Log "Iniciando servicio $NOMBRE_SERVICIO..."
  $null = Invoke-Sc -Argumentos @("start", $NOMBRE_SERVICIO) -PermitirFallo
  if (Esperar-ServicioEstado -Estado "Running" -TimeoutSeg 25) {
    Write-Log "  servicio $NOMBRE_SERVICIO Running"
  } else {
    $estado = (Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue).Status
    Write-Log "ERROR: el servicio $NOMBRE_SERVICIO no llegó a Running (estado=$estado). Revisar $DataDir\logs\agente.log"
    exit 1
  }
}

function Aplicar-PoliticasUsuario {
  # Politicas de Windows para cuenta estandar de uso publico (se escriben en el
  # hive HKCU del usuario, por lo que se aplican con su sesion CERRADA).
  # No se desactiva Ctrl+Alt+Supr, UAC, antivirus ni recuperacion.
  param([string]$Nombre)
  $hive = Join-Path (Join-Path "C:\Users" $Nombre) "NTUSER.DAT"
  if (-not (Test-Path -LiteralPath $hive)) { Write-Log "  AVISO: no existe $hive; no se aplican politicas"; return }
  if (Usuario-Conectado -Nombre $Nombre) {
    Write-Log "  AVISO: $Nombre tiene sesion iniciada; las politicas HKCU se aplicaran cuando se ejecute la instalacion/actualizacion con la sesion cerrada"
    return
  }
  $clave = "HKU\NicePanelCyberTemp"
  $prev = $ErrorActionPreference; $ErrorActionPreference = "Continue"
  & reg.exe load $clave $hive *> $null
  $rc = $LASTEXITCODE
  $ErrorActionPreference = $prev
  if ($rc -ne 0) { Write-Log "  AVISO: no se pudo cargar el hive de $Nombre (reg load rc=$rc); politicas no aplicadas"; return }
  try {
    & reg.exe add "$clave\Software\Microsoft\Windows\CurrentVersion\Policies\System" /v DisableTaskMgr /t REG_DWORD /d 1 /f *> $null
    & reg.exe add "$clave\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer" /v NoWinKeys /t REG_DWORD /d 1 /f *> $null
    & reg.exe add "$clave\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer" /v NoRun /t REG_DWORD /d 1 /f *> $null
    Write-Log "  politicas HKCU aplicadas a $Nombre (DisableTaskMgr, NoWinKeys, NoRun)"
  } finally {
    [gc]::Collect(); Start-Sleep -Milliseconds 300
    & reg.exe unload $clave *> $null
  }
}

function Registrar-TareaUI {
  # Comprobación de la cuenta local sin Get-LocalUser (también válido en PowerShell de 32 bits).
  $existeUsuario = $false
  try {
    & net.exe user $Usuario *> $null
    $existeUsuario = ($LASTEXITCODE -eq 0)
  } catch { $existeUsuario = $false }
  if (-not $existeUsuario) {
    Write-Log "  AVISO: el usuario '$Usuario' no existe; no se registra la tarea $TAREA_UI"
    return
  }
  $exePuesto = Join-Path $BinDir $NOMBRE_EXE_PUESTO
  Write-Log "Registrando tarea programada $TAREA_UI para $Usuario (AtLogOn, Interactive, Limited)..."
  $action = New-ScheduledTaskAction -Execute $exePuesto
  $trigger = New-ScheduledTaskTrigger -AtLogOn -User $Usuario
  $principal = New-ScheduledTaskPrincipal -UserId $Usuario -LogonType Interactive -RunLevel Limited
  $settings = New-ScheduledTaskSettingsSet `
    -AllowStartIfOnBatteries `
    -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit ([TimeSpan]::Zero) `
    -MultipleInstances IgnoreNew `
    -RestartCount 99 `
    -RestartInterval (New-TimeSpan -Minutes 1)
  Register-ScheduledTask -TaskName $TAREA_UI -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Description "Interfaz de bloqueo de Nice Panel Control (sesion del usuario)" -Force | Out-Null
  Write-Log "  tarea $TAREA_UI registrada"
}

function Iniciar-TareaUI {
  $t = Get-ScheduledTask -TaskName $TAREA_UI -ErrorAction SilentlyContinue
  if (-not $t) {
    Write-Log "  AVISO: la tarea $TAREA_UI no existe; no se inicia"
    return
  }
  if (Usuario-Conectado -Nombre $Usuario) {
    try {
      Start-ScheduledTask -TaskName $TAREA_UI -ErrorAction Stop
      Write-Log "  tarea $TAREA_UI iniciada (usuario $Usuario con sesión)"
    } catch {
      Write-Log "  AVISO: no se pudo iniciar ${TAREA_UI}: $($_.Exception.Message)"
    }
  } else {
    Write-Log "  usuario $Usuario sin sesión interactiva; $TAREA_UI arrancará en su próximo inicio de sesión"
  }
}

function Instalar-Completo {
  param([string]$Modo)
  if ([string]::IsNullOrWhiteSpace($OrigenExe)) {
    Write-Log "ERROR: la acción '$Modo' requiere -OrigenExe"
    exit 2
  }
  Write-Log "== Nice Panel Control · $Modo del servicio $NOMBRE_SERVICIO =="
  Asegurar-Directorios

  # Detener todo antes de tocar binarios/servicio/tarea.
  Detener-Interfaz
  Detener-ServicioAgente
  Eliminar-TareasLegacy

  $svc = Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue
  if ($svc) {
    Write-Log "Eliminando servicio existente $NOMBRE_SERVICIO para recrearlo..."
    $null = Invoke-Sc -Argumentos @("stop", $NOMBRE_SERVICIO) -PermitirFallo
    $null = Esperar-ServicioEstado -Estado "Stopped" -TimeoutSeg 20
    $null = Invoke-Sc -Argumentos @("delete", $NOMBRE_SERVICIO) -PermitirFallo
    if (-not (Esperar-ServicioEliminado -TimeoutSeg 30)) {
      Write-Log "  AVISO: el servicio existente sigue apareciendo tras delete; se intenta continuar"
    }
  }

  # La tarea UI se re-registra al final (y su proceso ya está detenido).
  try {
    $t = Get-ScheduledTask -TaskName $TAREA_UI -ErrorAction SilentlyContinue
    if ($t) {
      Stop-ScheduledTask -TaskName $TAREA_UI -ErrorAction SilentlyContinue
      Unregister-ScheduledTask -TaskName $TAREA_UI -Confirm:$false -ErrorAction SilentlyContinue
      Write-Log "  tarea $TAREA_UI existente retirada"
    }
  } catch { }

  $sid = Obtener-SidUsuario -Nombre $Usuario
  if (-not $sid) {
    Write-Log "  ERROR: no se encontró el usuario '$Usuario' o su SID; instalación cancelada (el pipe del puesto exige SID)."
    throw "No se pudo obtener el SID del usuario del puesto '$Usuario'."
  }
  $habiaServicio = $null -ne (Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue)
  $cfgPath = Join-Path $DataDir "agente.json"
  $bakPath = $cfgPath + ".bak"
  # 1) Proteger el directorio ANTES de copiar secretos (token en agente.json).
  Aplicar-AclDatos
  Verificar-AclDatos
  try {
    Copiar-Binarios
    Asegurar-Config -SidUsuario $sid
    Crear-Servicio
    # Refuerza ACL incluyendo los archivos recién copiados (agente.json/.bak).
    Aplicar-AclDatos
    Verificar-AclDatos
  } catch {
    Write-Log "  ERROR: instalación cancelada de forma segura: $($_.Exception.Message)"
    # Restaurar la configuración funcional anterior si existe respaldo.
    try {
      if (Test-Path $bakPath) {
        Copy-Item -Path $bakPath -Destination $cfgPath -Force
        Write-Log "  agente.json anterior restaurado desde agente.json.bak"
      }
    } catch { Write-Log "  AVISO: no se pudo restaurar agente.json.bak: $($_.Exception.Message)" }
    if (-not $habiaServicio) {
      try {
        $null = Invoke-Sc -Argumentos @("stop", $NOMBRE_SERVICIO) -PermitirFallo
        $null = Invoke-Sc -Argumentos @("delete", $NOMBRE_SERVICIO) -PermitirFallo
      } catch { }
    } else {
      try { Start-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue } catch { }
    }
    throw
  }
  Aplicar-PoliticasUsuario -Nombre $Usuario
  Iniciar-Servicio
  Registrar-TareaUI
  Iniciar-TareaUI
  Write-Log "== $Modo completado =="
}

# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------
Confirmar-Admin
switch ($Accion) {
  'instalar' {
    Instalar-Completo -Modo "instalar"
    exit 0
  }
  'actualizar' {
    Instalar-Completo -Modo "actualizar"
    exit 0
  }
  'iniciar' {
    Write-Log "== Acción: iniciar =="
    Iniciar-Servicio
    Iniciar-TareaUI
    Write-Log "== iniciar completado =="
    exit 0
  }
  'detener' {
    Write-Log "== Acción: detener =="
    Detener-Interfaz
    Detener-ServicioAgente
    Write-Log "== detener completado =="
    exit 0
  }
  'mantenimiento' {
    Write-Log "== Acción: mantenimiento (servicio y UI detenidos para trabajo del admin) =="
    Detener-Interfaz
    Detener-ServicioAgente
    Write-Log "== mantenimiento: servicio $NOMBRE_SERVICIO y tarea $TAREA_UI detenidos =="
    exit 0
  }
  'desinstalar' {
    Write-Log "== Acción: desinstalar =="
    Detener-Interfaz
    Detener-ServicioAgente
    try {
      $t = Get-ScheduledTask -TaskName $TAREA_UI -ErrorAction SilentlyContinue
      if ($t) {
        Unregister-ScheduledTask -TaskName $TAREA_UI -Confirm:$false -ErrorAction Stop
        Write-Log "  tarea $TAREA_UI eliminada"
      }
    } catch { Write-Log "  aviso: no se pudo eliminar ${TAREA_UI}: $($_.Exception.Message)" }
    Eliminar-TareasLegacy
    $svc = Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue
    if ($svc) {
      $null = Invoke-Sc -Argumentos @("delete", $NOMBRE_SERVICIO) -PermitirFallo
      if (-not (Esperar-ServicioEliminado -TimeoutSeg 30)) {
        Write-Log "  AVISO: el servicio todavía aparece en el SCM; puede requerir reinicio"
      }
    } else {
      Write-Log "  servicio $NOMBRE_SERVICIO no estaba instalado"
    }
    # Quitar solo nuestros binarios de BinDir (dejar el resto del directorio si existe).
    foreach ($n in @($NOMBRE_EXE_AGENTE, $NOMBRE_EXE_PUESTO)) {
      $f = Join-Path $BinDir $n
      if (Test-Path $f) {
        try { Remove-Item -Path $f -Force -ErrorAction Stop; Write-Log "  binario eliminado: $f" }
        catch { Write-Log "  aviso: no se pudo eliminar ${f}: $($_.Exception.Message)" }
      }
    }
    if ($BorrarDatos) {
      # No volver a crear el directorio de datos con más líneas de log.
      $script:SinLog = $true
      if (Test-Path $DataDir) {
        try {
          Remove-Item -Path $DataDir -Recurse -Force -ErrorAction Stop
          Write-Host "Datos eliminados: $DataDir"
        } catch {
          Write-Host "AVISO: no se pudo eliminar ${DataDir}: $($_.Exception.Message)"
        }
      }
    } else {
      Write-Host "Se conserva $DataDir (use -BorrarDatos para eliminarlo)."
    }
    Write-Log "== desinstalar completado =="
    exit 0
  }
  'estado' {
    Write-Log "== Acción: estado =="
    Write-Host "== Estado NicePanelAgent =="
    $svc = Get-Service -Name $NOMBRE_SERVICIO -ErrorAction SilentlyContinue
    if ($svc) {
      Write-Host ("Servicio  : {0} ({1})" -f $svc.Name, $svc.Status)
      try {
        $wmi = Get-CimInstance Win32_Service -Filter "Name='$NOMBRE_SERVICIO'" -ErrorAction Stop
        Write-Host ("Cuenta    : {0} · StartMode: {1} · Path: {2}" -f $wmi.StartName, $wmi.StartMode, $wmi.PathName)
      } catch { }
    } else {
      Write-Host "Servicio  : NO INSTALADO"
    }
    $t = Get-ScheduledTask -TaskName $TAREA_UI -ErrorAction SilentlyContinue
    if ($t) {
      Write-Host ("Tarea UI  : {0} · Estado: {1}" -f $t.TaskName, $t.State)
    } else {
      Write-Host "Tarea UI  : NO REGISTRADA"
    }
    $p = Get-Process -Name "nice-panel-puesto" -ErrorAction SilentlyContinue
    if ($p) { Write-Host ("Puesto    : EN EJECUCIÓN (PID {0})" -f (($p | ForEach-Object { $_.Id }) -join ",")) }
    else { Write-Host "Puesto    : no está corriendo" }

    $logs = @(
      (Join-Path $DataDir "logs\agente.log"),
      (Join-Path $DataDir "logs\instalacion.log")
    )
    foreach ($lf in $logs) {
      Write-Host "--- últimas líneas de $lf ---"
      if (Test-Path $lf) {
        try { Get-Content -Path $lf -Tail 15 | ForEach-Object { Write-Host $_ } } catch { Write-Host "(no se pudo leer)" }
      } else {
        Write-Host "(no existe)"
      }
    }
    $puestoLog = Join-Path $env:LOCALAPPDATA "NicePanelPuesto\puesto.log"
    Write-Host "--- últimas líneas de $puestoLog (admin actual) ---"
    if (Test-Path $puestoLog) {
      try { Get-Content -Path $puestoLog -Tail 10 | ForEach-Object { Write-Host $_ } } catch { Write-Host "(no se pudo leer)" }
    } else { Write-Host "(no existe)" }

    if ($svc -and [string]$svc.Status -eq "Running") { exit 0 } else { exit 1 }
  }
  default {
    Write-Host "Acción desconocida: $Accion"
    exit 2
  }
}
