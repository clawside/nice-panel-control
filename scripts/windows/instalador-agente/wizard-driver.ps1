# wizard-driver.ps1 — conductor automático del asistente NSIS (solo pruebas).
# Se ejecuta en la sesión interactiva (tarea elevada) para pulsar los botones,
# rellenar los campos y capturar cada página. Al final escribe FIN en el log.
# Fase 11: la página de estación pide PC, CÓDIGO de enrolamiento y usuario del
# puesto (ya no pide usuario/clave admin). El código se pasa en -Codigo o en la
# variable de entorno NP_CODIGO (nunca en este archivo).
param([string]$Codigo = $env:NP_CODIGO)
$ErrorActionPreference = "Stop"
$Instalador = "C:\NicePanelAgente\NicePanel-Agent-Setup.exe"
$Shots = "C:\NicePanelAgente\shots"
$log = "C:\NicePanelAgente\wizard-driver.log"
New-Item -ItemType Directory -Force -Path $Shots | Out-Null
"" | Out-File $log -Encoding UTF8
function L($m) { Add-Content -Path $log -Value ((Get-Date -Format "HH:mm:ss") + " " + $m) -Encoding UTF8 }
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, System.Text.StringBuilder l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public static List<IntPtr> Hijos(IntPtr p) {
    var l = new List<IntPtr>();
    EnumChildWindows(p, new EnumProc((h, x) => { l.Add(h); return true; }), IntPtr.Zero);
    return l;
  }
  public static string Clase(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static string Texto(IntPtr h) {
    var s = new StringBuilder(1024);
    SendMessage(h, 0x000D, (IntPtr)1024, s);
    return s.ToString();
  }
  public static bool Visible(IntPtr h) { return IsWindowVisible(h); }
  public static bool Habilitado(IntPtr h) { return IsWindowEnabled(h); }
  public static int Top(IntPtr h) { RECT r; GetWindowRect(h, out r); return r.T; }
  public static int Left(IntPtr h) { RECT r; GetWindowRect(h, out r); return r.L; }
  public static void SetTexto(IntPtr h, string s) { SendMessage(h, 0x000C, IntPtr.Zero, s); }
  public static void Click(IntPtr h) { PostMessageW(h, 0x00F5, IntPtr.Zero, IntPtr.Zero); }
  public static void Foco(IntPtr h) { SetForegroundWindow(h); }
}
"@

function Shot($name) {
  try {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $bmp.Save((Join-Path $Shots ($name + ".png")), [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    L ("captura " + $name)
  } catch { L ("captura-error " + $_) }
}

$hwnd = [IntPtr]::Zero
$edits = @()
$botones = @()
$estaticos = @()
function Refrescar {
  $script:edits = @([W]::Hijos($hwnd) | Where-Object { [W]::Visible($_) -and [W]::Clase($_) -eq "Edit" } | Sort-Object { [W]::Top($_) })
  $script:botones = @([W]::Hijos($hwnd) | Where-Object { [W]::Visible($_) -and [W]::Clase($_) -eq "Button" })
  $script:estaticos = @([W]::Hijos($hwnd) | Where-Object { [W]::Visible($_) -and [W]::Clase($_) -eq "Static" } | ForEach-Object { [W]::Texto($_) })
}
function Boton($pat) {
  return $botones | Where-Object { ([W]::Texto($_) -like $pat) -and [W]::Habilitado($_) } | Select-Object -First 1
}
function EsperarBoton($pat, $ms) {
  $t = 0
  while ($t -lt $ms) {
    Refrescar
    $b = Boton $pat
    if ($b) { return $b }
    Start-Sleep -Milliseconds 250
    $t += 250
  }
  return $null
}
function EsperarTexto($pat, $ms) {
  $t = 0
  while ($t -lt $ms) {
    Refrescar
    foreach ($e in $estaticos) { if ($e -like $pat) { return $e } }
    Start-Sleep -Milliseconds 300
    $t += 300
  }
  return $null
}

try {
  L "iniciando instalador"
  $p = Start-Process -FilePath $Instalador -PassThru
  for ($i = 0; $i -lt 60; $i++) {
    Start-Sleep -Milliseconds 500
    $p.Refresh()
    if ($p.MainWindowHandle -ne [IntPtr]::Zero) { $hwnd = $p.MainWindowHandle; break }
  }
  if ($hwnd -eq [IntPtr]::Zero) { throw "No apareció la ventana del instalador" }
  [W]::Foco($hwnd)
  L ("ventana: " + $p.MainWindowTitle)

  # --- 1) Bienvenida
  Start-Sleep -Milliseconds 800
  Refrescar; Shot "wiz-01-bienvenida"
  $b = EsperarBoton "*Siguiente*" 6000
  if (-not $b) { throw "Sin boton Siguiente en bienvenida" }
  [W]::Click($b)
  Start-Sleep -Milliseconds 500

  # --- 2) Servidor
  if (-not (EsperarTexto "*Conexión al servidor*" 15000)) { throw "No llegó la página de servidor" }
  Start-Sleep -Milliseconds 400
  Refrescar; Shot "wiz-02-servidor"
  L ("edits=" + $edits.Count + " botones=" + (($botones | ForEach-Object { [W]::Texto($_) }) -join "|"))
  if ($edits.Count -lt 3) { throw "Faltan campos en la página de servidor" }
  [W]::SetTexto($edits[0], "192.168.200.1")
  [W]::SetTexto($edits[1], "8787")
  $b = Boton "*Obtener huella*"
  if (-not $b) { throw "Sin boton Obtener huella" }
  [W]::Click($b)
  Start-Sleep -Milliseconds 500
  $ok = $false
  for ($i = 0; $i -lt 70; $i++) {
    Start-Sleep -Milliseconds 400
    Refrescar
    if ($edits.Count -ge 3) {
      $h = [W]::Texto($edits[2])
      if ($h.Length -eq 64) { $ok = $true; L ("huella=" + $h); break }
    }
  }
  if (-not $ok) {
    Shot "wiz-02-error-huella"
    Refrescar
    throw ("No se obtuvo la huella; estaticos: " + ($estaticos -join " / "))
  }
  Shot "wiz-03-huella"
  # confirmar huella (checkbox)
  $chk = $botones | Where-Object { [W]::Texto($_) -like "*Confirmo*" } | Select-Object -First 1
  if (-not $chk) { throw "Sin casilla de confirmación" }
  [W]::Click($chk)
  Start-Sleep -Milliseconds 600
  $b = EsperarBoton "*Siguiente*" 6000
  if (-not $b) { throw "Sin Siguiente tras huella" }
  [W]::Click($b)
  Start-Sleep -Milliseconds 500

  # --- 3) Estación
  if (-not (EsperarTexto "*Estación y autorización*" 15000)) { throw "No llegó la página de estación" }
  Start-Sleep -Milliseconds 400
  Refrescar; Shot "wiz-04-estacion"
  L ("edits estacion=" + $edits.Count)
  if ($edits.Count -lt 3) { throw "Faltan campos en la página de estación" }
  if ([string]::IsNullOrWhiteSpace($Codigo)) { throw "Falta -Codigo / NP_CODIGO para el asistente" }
  [W]::SetTexto($edits[0], "PC-02")
  [W]::SetTexto($edits[1], $Codigo)
  [W]::SetTexto($edits[2], "Cyber")
  $b = EsperarBoton "*Siguiente*" 6000
  if (-not $b) { throw "Sin Siguiente en estación" }
  [W]::Click($b)
  Start-Sleep -Milliseconds 500

  # --- 4) Prueba de conexión
  if (-not (EsperarTexto "*Prueba de conexión*" 15000)) { throw "No llegó la página de prueba" }
  $res = EsperarTexto "*PRUEBA CORRECTA*" 30000
  $mal = $false
  if (-not $res) { $mal = EsperarTexto "*NO PAS*" 1000 }
  Start-Sleep -Milliseconds 300
  Refrescar
  if (-not $res -or $mal) {
    Shot "wiz-05-prueba-fallo"
    $textos = ($estaticos -join " / ")
    throw ("Prueba de conexión falló: " + $textos)
  }
  Shot "wiz-05-prueba-ok"
  $b = EsperarBoton "*Instalar*" 6000
  if (-not $b) { $b = EsperarBoton "*Siguiente*" 2000 }
  if (-not $b) { throw "Sin boton Instalar en prueba" }
  [W]::Click($b)
  Start-Sleep -Milliseconds 500

  # --- 5) Instalación
  Start-Sleep -Milliseconds 1500
  Shot "wiz-06-instalando"
  $fin = $null
  for ($i = 0; $i -lt 300; $i++) {
    Start-Sleep -Milliseconds 500
    Refrescar
    $fin = $botones | Where-Object { ([W]::Texto($_) -like "*Terminar*" -or [W]::Texto($_) -like "*Finalizar*") -and [W]::Habilitado($_) } | Select-Object -First 1
    if ($fin) { break }
    if ($p.HasExited) { break }
  }
  if (-not $fin) { Shot "wiz-06-sin-fin"; throw "No llegó la pantalla final (botón Terminar)" }
  # La ventana de bloqueo (topmost) puede tapar la página final: ocultarla para la captura.
  try { Get-Process nice-panel-puesto -ErrorAction SilentlyContinue | Stop-Process -Force } catch { }
  Start-Sleep -Milliseconds 900
  [W]::Foco($hwnd)
  Refrescar; Shot "wiz-06-fin"
  [W]::Click($fin)
  Start-Sleep -Milliseconds 1200
  L ("instalador salio=" + $p.HasExited + " code=" + $(if ($p.HasExited) { $p.ExitCode } else { "?" }))
  L "FIN OK"
} catch {
  try { Shot "wiz-error" } catch { }
  L ("FIN ERROR: " + $_)
} finally {
  try { if ($p -and -not $p.HasExited) { $p.CloseMainWindow() | Out-Null } } catch { }
}
