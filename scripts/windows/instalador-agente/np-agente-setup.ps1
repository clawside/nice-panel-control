# np-agente-setup.ps1 — Helper del instalador NSIS de NicePanelAgent (fase 10).
#
# Fase 11: NO recibe contraseñas de administrador. El enrolamiento usa un
# código de un solo uso, con caducidad y revocable, generado en el panel
# (Configuración → Estaciones). El código llega por -CodigoArchivo (archivo
# temporal que se borra al leerlo) y no se registra en logs ni en la salida.
#
# Modos:
#   huella  - consulta la huella SHA-256 del certificado TLS del servidor.
#   probar  - verifica (con huella fijada) el código y el usuario local.
#   enrolar - prueba + enrola la PC (token pendiente) + escribe agente.json.
#
# Salida para NSIS en -SalidaDir:
#   resultado.ok   ("1" o "0", ASCII)
#   resultado.msg  (mensaje en español, UTF-16LE sin BOM)
#   huella.txt     (solo modo huella, ASCII)
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)]
  [ValidateSet('huella', 'probar', 'enrolar')]
  [string]$Modo,
  [string]$ServidorHost = "",
  [string]$Puerto = "8787",
  [string]$Huella = "",
  [string]$PcId = "",
  [string]$CodigoArchivo = "",
  [string]$UsuarioPuesto = "Cyber",
  [string]$SalidaDir = $env:TEMP,
  [string]$SalidaConfig = ""
)

$ErrorActionPreference = "Stop"
# Evitar que el compilador de Add-Type resuelva System.dll contra el CWD
# (NSIS deja plugins nativos como System.dll en $PLUGINSDIR).
try { [Environment]::CurrentDirectory = [IO.Path]::GetTempPath() } catch { }

Add-Type -TypeDefinition @"
using System;
using System.Net;
using System.Net.Security;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.IO;
using System.Text;

public static class NpTls
{
    public static string Huella(string host, int puerto, int timeoutMs)
    {
        using (var tcp = new TcpClient())
        {
            var ar = tcp.BeginConnect(host, puerto, null, null);
            if (!ar.AsyncWaitHandle.WaitOne(timeoutMs))
                throw new TimeoutException("timed out");
            tcp.EndConnect(ar);
            string huella = null;
            using (var ssl = new SslStream(tcp.GetStream(), false, (s, cert, ch, err) =>
            {
                if (cert == null) return true;
                var sha = SHA256.Create().ComputeHash(cert.GetRawCertData());
                huella = BitConverter.ToString(sha).Replace("-", "").ToLowerInvariant();
                return true;
            }))
            {
                ssl.AuthenticateAsClient(host);
            }
            if (huella == null) throw new Exception("El servidor no presentó un certificado TLS.");
            return huella;
        }
    }

    public static string Request(string metodo, string url, string token, string cuerpoJson, string huellaHex, int timeoutMs)
    {
        ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
        var esperada = (huellaHex ?? "").ToLowerInvariant();
        ServicePointManager.ServerCertificateValidationCallback = (s, cert, ch, err) =>
        {
            if (cert == null) return false;
            var sha = SHA256.Create().ComputeHash(cert.GetRawCertData());
            var hex = BitConverter.ToString(sha).Replace("-", "").ToLowerInvariant();
            return hex == esperada;
        };
        var req = (HttpWebRequest)WebRequest.Create(url);
        req.Method = (metodo ?? "GET").ToUpperInvariant();
        req.Timeout = timeoutMs;
        req.ReadWriteTimeout = timeoutMs;
        req.Accept = "application/json";
        if (!string.IsNullOrEmpty(token)) req.Headers["Authorization"] = "Bearer " + token;
        if (!string.IsNullOrEmpty(cuerpoJson))
        {
            req.ContentType = "application/json; charset=utf-8";
            var bytes = Encoding.UTF8.GetBytes(cuerpoJson);
            req.ContentLength = bytes.Length;
            using (var rs = req.GetRequestStream()) rs.Write(bytes, 0, bytes.Length);
        }
        using (var resp = (HttpWebResponse)req.GetResponse())
        using (var sr = new StreamReader(resp.GetResponseStream(), Encoding.UTF8))
            return sr.ReadToEnd();
    }
}
"@

try { [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false) } catch { }

function Escribir-Resultado {
  param([bool]$Ok, [string]$Mensaje)
  try {
    if (-not (Test-Path $SalidaDir)) { New-Item -ItemType Directory -Force -Path $SalidaDir | Out-Null }
    $ascii = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllText((Join-Path $SalidaDir "resultado.ok"), $(if ($Ok) { "1" } else { "0" }), $ascii)
    $uni = New-Object System.Text.UnicodeEncoding($false, $true)
    [IO.File]::WriteAllText((Join-Path $SalidaDir "resultado.msg"), $Mensaje, $uni)
  } catch { }
  if (-not $Ok) { Write-Output ("ERROR: " + $Mensaje) }
  exit $(if ($Ok) { 0 } else { 1 })
}

function Clasificar-ErrorRed {
  param($ErrObj, [string]$HostSrv, [string]$PuertoSrv)
  $status = ""
  $msg = ""
  try { $status = [string]$ErrObj.Status } catch { }
  try { $msg = [string]$ErrObj.Message } catch { }
  try { if ($ErrObj.InnerException) { $msg += " | " + $ErrObj.InnerException.Message } } catch { }
  switch ($status) {
    "NameResolutionFailure" { return "No se encontró el servidor '$HostSrv'. Verifique la IP o el nombre y que esté en la red local." }
    "ConnectFailure" { return "No se pudo conectar con '$HostSrv`:$PuertoSrv' (conexión rechazada o equipo apagado). Verifique la IP, el puerto y que el servidor esté iniciado." }
    "Timeout" { return "El servidor '$HostSrv`:$PuertoSrv' no respondió (tiempo de espera agotado). Verifique la IP, el puerto y la red." }
    "TrustFailure" { return "La huella TLS del servidor '$HostSrv`:$PuertoSrv' NO coincide con la configurada. Vuelva a obtener la huella y verifíquela en el panel." }
    "SecureChannelFailure" { return "No se pudo establecer TLS con '$HostSrv`:$PuertoSrv': ¿es ese el puerto del panel de Nice Panel Control?" }
  }
  if ($status -eq "ProtocolError") { return "El servidor respondió con error HTTP. Verifique el puerto y los datos." }
  if ($msg -match "timed out|tiempo de espera|Timeout") { return "El servidor '$HostSrv`:$PuertoSrv' no respondió (tiempo de espera agotado)." }
  if ($msg -match "No such host|remote name could not be resolved|host desconocido|resolver") { return "No se encontró el servidor '$HostSrv'. Verifique la IP o el nombre." }
  if ($msg -match "SSL|TLS|secure channel|certificado|trust") { return "Falló el TLS seguro con '$HostSrv`:$PuertoSrv': la huella no coincide o el puerto no es el del panel." }
  return "No se pudo conectar con el servidor '$HostSrv`:$PuertoSrv'. Verifique la IP, el puerto y la red."
}

function Invoke-Api {
  param([string]$Metodo, [string]$Url, [string]$Token, $Cuerpo)
  $json = $null
  if ($null -ne $Cuerpo) { $json = $Cuerpo | ConvertTo-Json -Compress -Depth 6 }
  $raw = [NpTls]::Request($Metodo, $Url, $Token, $json, $script:npHuella, 15000)
  if ([string]::IsNullOrWhiteSpace($raw)) { return $null }
  return ($raw | ConvertFrom-Json)
}

# ------------------------------- validaciones -------------------------------
$ServidorHost = $ServidorHost.Trim()
$Puerto = "$Puerto".Trim()
$Huella = $Huella.Trim().ToLower()
$PcId = $PcId.Trim()
$UsuarioPuesto = $UsuarioPuesto.Trim()

# Código de enrolamiento: solo por archivo temporal; se lee y se borra ya.
$Codigo = ""
if (-not [string]::IsNullOrWhiteSpace($CodigoArchivo)) {
  try {
    $Codigo = [IO.File]::ReadAllText($CodigoArchivo)
  } catch {
    Escribir-Resultado $false "No se pudo leer el código de enrolamiento."
  } finally {
    try { Remove-Item -LiteralPath $CodigoArchivo -Force -ErrorAction SilentlyContinue } catch { }
  }
}
$Codigo = ($Codigo -replace '\s', '')

if ([string]::IsNullOrWhiteSpace($ServidorHost)) {
  Escribir-Resultado $false "Indique la IP o el nombre del servidor del panel."
}
$pNum = 0
if (-not [int]::TryParse($Puerto, [ref]$pNum) -or $pNum -lt 1 -or $pNum -gt 65535) {
  Escribir-Resultado $false "El puerto debe ser un número entre 1 y 65535 (normalmente 8787)."
}

# ---------------------------------- huella ----------------------------------
if ($Modo -eq "huella") {
  try {
    $hex = [NpTls]::Huella($ServidorHost, [int]$Puerto, 6000)
    $ascii = New-Object System.Text.UTF8Encoding($false)
    if (-not (Test-Path $SalidaDir)) { New-Item -ItemType Directory -Force -Path $SalidaDir | Out-Null }
    [IO.File]::WriteAllText((Join-Path $SalidaDir "huella.txt"), $hex, $ascii)
    Escribir-Resultado $true "Huella TLS del servidor obtenida correctamente."
  } catch {
    $e = $_.Exception
    if ($e.InnerException -and -not ($e -is [System.Net.WebException])) { $e = $e.InnerException }
    Escribir-Resultado $false (Clasificar-ErrorRed $e $ServidorHost $Puerto)
  }
}

# ------------------------------ probar / enrolar ----------------------------
if ($PcId -notmatch '^[A-Za-z0-9][A-Za-z0-9_-]{1,23}$') {
  Escribir-Resultado $false "El identificador de estación debe ser como PC-01 (de 2 a 24 letras, números o guiones)."
}
if ($Huella -notmatch '^[0-9a-f]{64}$') {
  Escribir-Resultado $false "La huella TLS debe tener 64 caracteres hexadecimales. Pulse «Obtener huella TLS del servidor»."
}
if ($Codigo -notmatch '^[A-Za-z0-9]{4}-?[A-Za-z0-9]{4}$') {
  Escribir-Resultado $false "Escriba el código de enrolamiento de 8 caracteres (formato XXXX-XXXX) generado en el panel: Configuración → Estaciones → Generar código de instalación."
}
if ([string]::IsNullOrWhiteSpace($UsuarioPuesto)) {
  Escribir-Resultado $false "Escriba el usuario estándar de Windows que usará el puesto (por ejemplo Cyber)."
}

# El usuario del puesto debe existir como cuenta local.
$existeUsuario = $false
try {
  $null = & net.exe user $UsuarioPuesto 2>&1
  $existeUsuario = ($LASTEXITCODE -eq 0)
} catch { $existeUsuario = $false }
if (-not $existeUsuario) {
  Escribir-Resultado $false "El usuario del puesto «$UsuarioPuesto» no existe en este equipo. Cree la cuenta local estándar o escriba un usuario local existente."
}

$script:npHuella = $Huella
$base = "https://" + $ServidorHost + ":" + $Puerto

# 1) Verifica el código de enrolamiento SIN consumirlo (huella TLS fijada).
try {
  $chk = Invoke-Api -Metodo Post -Url "$base/api/v1/agente/verificar-codigo" -Cuerpo @{ pc_id = $PcId; codigo = $Codigo }
} catch {
  $e = $_.Exception
  if ($e -is [System.Management.Automation.MethodInvocationException] -and $e.InnerException) { $e = $e.InnerException }
  $code = 0
  try { if ($e.Response) { $code = [int]$e.Response.StatusCode } } catch { }
  if ($code -eq 429) {
    Escribir-Resultado $false "Demasiados intentos de enrolamiento desde este equipo. Espere unos minutos e intente con un código nuevo."
  }
  if ($code -eq 404) {
    Escribir-Resultado $false "El servidor respondió, pero no es la API de Nice Panel Control (HTTP 404). Verifique el puerto."
  }
  if ($code -ne 0) {
    Escribir-Resultado $false "El servidor respondió con error HTTP $code al verificar el código."
  }
  Escribir-Resultado $false (Clasificar-ErrorRed $e $ServidorHost $Puerto)
}
if (-not $chk) {
  Escribir-Resultado $false "El servidor no respondió a la verificación del código de enrolamiento."
}
if (-not $chk.valido) {
  $det = [string]$chk.detalle
  if ([string]::IsNullOrWhiteSpace($det)) { $det = "El código de enrolamiento no es válido." }
  Escribir-Resultado $false ("Código de enrolamiento no válido: " + $det + " Genere uno nuevo en el panel (Configuración → Estaciones).")
}

if ($Modo -eq "probar") {
  Escribir-Resultado $true ("Conexión verificada: huella TLS correcta y código de enrolamiento válido para la estación $PcId. Al continuar se instalará el servicio para el usuario $UsuarioPuesto.")
}

# 2) Enrolar la estación: el servidor emite un token PENDIENTE (la credencial
#    anterior sigue válida hasta que este agente haga su primer heartbeat).
try {
  $enr = Invoke-Api -Metodo Post -Url "$base/api/v1/agente/enrolar" -Cuerpo @{ pc_id = $PcId; codigo = $Codigo }
} catch {
  $e = $_.Exception
  if ($e -is [System.Management.Automation.MethodInvocationException] -and $e.InnerException) { $e = $e.InnerException }
  $code = 0
  try { if ($e.Response) { $code = [int]$e.Response.StatusCode } } catch { }
  if ($code -eq 401 -or $code -eq 403) {
    Escribir-Resultado $false "El código de enrolamiento no es válido, venció, fue revocado o ya se usó. Genere uno nuevo en el panel (Configuración → Estaciones)."
  }
  if ($code -eq 409) {
    Escribir-Resultado $false "El código de enrolamiento ya fue utilizado (otra caja o reintento). Genere uno nuevo en el panel."
  }
  if ($code -eq 429) {
    Escribir-Resultado $false "Demasiados intentos de enrolamiento desde este equipo. Espere unos minutos e intente con un código nuevo."
  }
  Escribir-Resultado $false "No se pudo enrolar la estación $PcId. Revise que el servidor esté sano e intente de nuevo."
}
if (-not $enr -or -not $enr.token) {
  Escribir-Resultado $false "El servidor no devolvió el token de la estación $PcId."
}
if ([string]::IsNullOrWhiteSpace($SalidaConfig)) {
  Escribir-Resultado $false "Falta la ruta de salida de agente.json."
}

$cfg = [ordered]@{
  servidor        = $base
  pc_id           = [string]$enr.pc_id
  token           = [string]$enr.token
  huella_cert     = $Huella
  ui_sid          = $null
  ui_usuario      = $UsuarioPuesto
  intervalo_seg   = 10
  backoff_max_seg = 60
  dev_insecure    = $false
}
$carpeta = Split-Path -Parent $SalidaConfig
if ($carpeta -and -not (Test-Path $carpeta)) { New-Item -ItemType Directory -Force -Path $carpeta | Out-Null }
$utf8 = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText($SalidaConfig, ($cfg | ConvertTo-Json -Depth 4 -Compress), $utf8)

Escribir-Resultado $true ("Estación " + $cfg.pc_id + " enrolada correctamente en " + $ServidorHost + ".")
