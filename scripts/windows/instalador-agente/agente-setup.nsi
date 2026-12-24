; =============================================================================
; agente-setup.nsi — Instalador gráfico NicePanel-Agent-Setup.exe
; Nice Panel Control · Agente de puesto (fase 10 · fase 9.1).
;
; Asistente en español:
;   Bienvenida -> (Mantenimiento si ya hay instalación) -> Servidor (IP/puerto
;   + huella TLS verificada) -> Estación (PC-XX) y código de enrolamiento de
;   un solo uso -> Prueba de conexión -> Instalar -> Listo.
;
; Instala: servicio Windows NicePanelAgent (auto, session 0), interfaz de
; puesto (nice-panel-puesto.exe) en la sesión del usuario estándar (Cyber por
; defecto), configuración agente.json y tarea de la interfaz al iniciar sesión.
; Fase 11: no pide contraseñas de administrador. El enrolamiento usa un
; código de un solo uso (generado en el panel: Configuración → Estaciones),
; con caducidad y revocable. El código se pasa al helper por un archivo
; temporal que se borra al leerlo; el token se guarda solo en agente.json con
; ACL restringida a SYSTEM, Administradores y NT SERVICE\NicePanelAgent.
;
; Modo silencioso / desatendido:
;   NicePanel-Agent-Setup.exe /S /SERVIDOR=192.168.1.10 /PUERTO=8787 ^
;     /HUELLA=<64 hex> /PCID=PC-02 /CODIGO_ARCHIVO=C:\ruta\codigo.txt ^
;     /USUARIO=Cyber [/ACCION=instalar|reparar|actualizar|desinstalar] ^
;     [/BORRARDATOS=1]
;   (El código de enrolamiento se lee de un archivo; nunca va en los argumentos.)
;
; Compilar (NSIS 3.x Unicode):
;   makensis /INPUTCHARSET UTF8 /DPAYLOAD_DIR="<carpeta>" /DICON_FILE="<ico>" ^
;            /DOUTFILE="<salida exe>" agente-setup.nsi
; =============================================================================

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
SetCompressorDictSize 16

!define APP_NOMBRE "Nice Panel Control · Agente de puesto"
!define APP_VER "0.2.0"
!define APP_ID "NicePanelAgent"
!define REG_APP "Software\NicePanel\Agente"
!define REG_UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\NicePanelAgent"

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "nsDialogs.nsh"
!include "WinMessages.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"

!ifndef PAYLOAD_DIR
  !define PAYLOAD_DIR "payload"
!endif
!ifndef ICON_FILE
  !define ICON_FILE "icon.ico"
!endif
!ifndef OUTFILE
  !define OUTFILE "NicePanel-Agent-Setup.exe"
!endif

Name "${APP_NOMBRE}"
Caption "Instalador · Nice Panel Control — Agente de puesto"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\NicePanel\Agente"
InstallDirRegKey HKLM "${REG_APP}" "InstallDir"
RequestExecutionLevel admin
BrandingText "Nice Panel Control · Nice Photo Store"
Icon "${ICON_FILE}"
UninstallIcon "${ICON_FILE}"
ShowInstDetails show

VIProductVersion "0.2.0.0"
VIAddVersionKey "ProductName" "Nice Panel Control · Agente de puesto"
VIAddVersionKey "CompanyName" "Nice Photo Store"
VIAddVersionKey "FileDescription" "Instalador del agente de puesto de Nice Panel Control"
VIAddVersionKey "FileVersion" "0.2.0"
VIAddVersionKey "ProductVersion" "0.2.0"
VIAddVersionKey "LegalCopyright" "Nice Photo Store"

; ----------------------------- interfaz MUI ---------------------------------
!define MUI_ABORTWARNING
!define MUI_ICON "${ICON_FILE}"
!define MUI_UNICON "${ICON_FILE}"
!define MUI_WELCOMEPAGE_TITLE "Bienvenido a Nice Panel Control"
!define MUI_WELCOMEPAGE_TEXT "Este asistente instala el Agente de puesto de Nice Panel Control en esta PC.$\r$\n$\r$\nSe instalará:$\r$\n  •  El servicio $\"NicePanelAgent$\" (en segundo plano, inicio automático).$\r$\n  •  La interfaz de puesto (pantalla de bloqueo) para el usuario estándar (por defecto $\"Cyber$\").$\r$\n$\r$\nLa PC quedará enlazada al panel del local mediante un enrolamiento autorizado. No se guardan contraseñas en el instalador.$\r$\n$\r$\nFunciona en la red local, sin internet. Para instalar se pedirá permiso de administrador una sola vez."

!define MUI_FINISHPAGE_TITLE "Instalación completada"
!define MUI_FINISHPAGE_TEXT "El servicio $\"NicePanelAgent$\" y la interfaz de puesto quedaron instalados.$\r$\n$\r$\nEl servicio arranca automáticamente y se reconectará también después de reiniciar. Si algo falla, el motivo se muestra en la pantalla del puesto:$\r$\n  •  $\"Estamos restableciendo la conexión...$\" = no se alcanza el servidor.$\r$\n$\r$\nPuede volver a ejecutar este mismo instalador para reparar, actualizar, cambiar la configuración o desinstalar, y ver el estado en Configuración → Aplicaciones."
!define MUI_FINISHPAGE_NOREBOOTSUPPORT

!insertmacro MUI_PAGE_WELCOME
Page custom pgMantenerCreate pgMantenerLeave
Page custom pgServidorCreate pgServidorLeave
Page custom pgEstacionCreate pgEstacionLeave
Page custom pgPruebaCreate pgPruebaLeave
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_LANGUAGE "Spanish"

; ------------------------------ variables -----------------------------------
Var Modo
Var YaInstalado
Var BorrarDatos
Var InstOk
Var SrvHost
Var SrvPuerto
Var HuellaVal
Var PcIdVal
Var Codigo
Var PuestoUsr
Var ResDir
Var PsExe

Var hHost
Var hPuerto
Var hBtnHuella
Var hHuellaLbl
Var hHuella
Var hChkHuella
Var hPcId
Var hCodigo
Var hPuestoUsr
Var hPruebaLbl
Var hBtnProbar
Var hPruebaOk
Var hPruebaMsg
Var hRadRep
Var hRadAct
Var hRadRec
Var hRadDes

; ============================================================================
;  Inicialización
; ============================================================================
Function .onInit
  SetRegView 64
  InitPluginsDir
  ${If} ${RunningX64}
    ${DisableX64FSRedirection}
  ${EndIf}
  StrCpy $PsExe "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe"
  StrCpy $ResDir "$PLUGINSDIR\res"
  CreateDirectory "$ResDir"
  SetOutPath "$PLUGINSDIR\payload"
  File "${PAYLOAD_DIR}\ciber-agente.exe"
  File "${PAYLOAD_DIR}\nice-panel-puesto.exe"
  File "${PAYLOAD_DIR}\agente-servicio.ps1"
  File "${PAYLOAD_DIR}\np-agente-setup.ps1"
  SetOutPath "$TEMP"

  StrCpy $Modo ""
  StrCpy $BorrarDatos "0"
  StrCpy $InstOk "0"
  StrCpy $SrvHost ""
  StrCpy $SrvPuerto "8787"
  StrCpy $HuellaVal ""
  StrCpy $PcIdVal "PC-01"
  StrCpy $Codigo ""
  StrCpy $PuestoUsr "Cyber"

  ; ¿Hay una instalación previa?
  StrCpy $YaInstalado "0"
  ReadRegStr $0 HKLM "${REG_APP}" "Instalado"
  ${If} $0 == "1"
    StrCpy $YaInstalado "1"
  ${Else}
    ${If} ${FileExists} "$INSTDIR\ciber-agente.exe"
    ${AndIf} ${FileExists} "C:\ProgramData\NicePanel\agente\agente.json"
      StrCpy $YaInstalado "1"
    ${EndIf}
  ${EndIf}
  ReadRegStr $0 HKLM "${REG_APP}" "PcId"
  ${If} $0 != ""
    StrCpy $PcIdVal $0
  ${EndIf}
  ReadRegStr $0 HKLM "${REG_APP}" "UsuarioPuesto"
  ${If} $0 != ""
    StrCpy $PuestoUsr $0
  ${EndIf}
  ReadRegStr $0 HKLM "${REG_APP}" "ServidorHost"
  ${If} $0 != ""
    StrCpy $SrvHost $0
  ${EndIf}
  ReadRegStr $0 HKLM "${REG_APP}" "ServidorPuerto"
  ${If} $0 != ""
    StrCpy $SrvPuerto $0
  ${EndIf}
  ReadRegStr $0 HKLM "${REG_APP}" "HuellaCert"
  ${If} $0 != ""
    StrCpy $HuellaVal $0
  ${EndIf}

  ; Modo silencioso: leer parámetros /S ...
  ${If} ${Silent}
    ${GetParameters} $R0
    ${GetOptions} $R0 "/ACCION=" $0
    ${If} $0 != ""
      StrCpy $Modo $0
    ${Else}
      StrCpy $Modo "instalar"
    ${EndIf}
    ${GetOptions} $R0 "/SERVIDOR=" $0
    ${If} $0 != ""
      StrCpy $SrvHost $0
    ${EndIf}
    ${GetOptions} $R0 "/PUERTO=" $0
    ${If} $0 != ""
      StrCpy $SrvPuerto $0
    ${EndIf}
    ${GetOptions} $R0 "/HUELLA=" $0
    ${If} $0 != ""
      StrCpy $HuellaVal $0
    ${EndIf}
    ${GetOptions} $R0 "/PCID=" $0
    ${If} $0 != ""
      StrCpy $PcIdVal $0
    ${EndIf}
    ${GetOptions} $R0 "/CODIGO_ARCHIVO=" $0
    ${If} $0 != ""
      ClearErrors
      FileOpen $9 "$0" r
      ${If} $9 != ""
        FileRead $9 $Codigo
        FileClose $9
      ${EndIf}
    ${EndIf}
    ${GetOptions} $R0 "/USUARIO=" $0
    ${If} $0 != ""
      StrCpy $PuestoUsr $0
    ${EndIf}
    ${GetOptions} $R0 "/BORRARDATOS=" $0
    ${If} $0 == "1"
      StrCpy $BorrarDatos "1"
    ${EndIf}
  ${EndIf}

  ; En modo interactivo: si es instalación nueva, ir directo al asistente.
  ${If} $Modo == ""
  ${AndIf} $YaInstalado != "1"
    StrCpy $Modo "instalar"
  ${EndIf}
FunctionEnd

; ============================================================================
;  Utilidades: llamar al helper y leer su resultado
; ============================================================================
; Escribe el código de enrolamiento en un archivo temporal del instalador para
; pasarlo al helper sin exponerlo en la línea de comandos. El helper lo lee y
; lo borra de inmediato; $PLUGINSDIR se elimina al salir.
Function PrepararCodigoTmp
  ClearErrors
  Delete "$PLUGINSDIR\codigo.txt"
  FileOpen $9 "$PLUGINSDIR\codigo.txt" w
  ${If} $9 != ""
    FileWrite $9 "$Codigo"
    FileClose $9
  ${EndIf}
FunctionEnd

; In: $R0 = argumentos extra del helper. Out: $R9 = código de salida (0 = ok).
Function LlamarHelper
  nsExec::ExecToStack '"$PsExe" -NoProfile -ExecutionPolicy Bypass -File "$PLUGINSDIR\payload\np-agente-setup.ps1" -SalidaDir "$ResDir" $R0'
  Pop $R9
  Pop $8
FunctionEnd

; Out: $R0 = "1" ok / "0" fallo ; $R1 = mensaje (UTF-16LE).
Function LeerResultado
  StrCpy $R0 "0"
  StrCpy $R1 ""
  ClearErrors
  FileOpen $9 "$ResDir\resultado.ok" r
  ${If} $9 != ""
    FileRead $9 $R0
    FileClose $9
    StrCpy $R0 $R0 1
  ${EndIf}
  ClearErrors
  FileOpen $9 "$ResDir\resultado.msg" r
  ${If} $9 != ""
    FileReadUTF16LE $9 $R1
    FileClose $9
  ${EndIf}
FunctionEnd

; Lee huella.txt en $R1.
Function LeerHuellaTxt
  StrCpy $R1 ""
  ClearErrors
  FileOpen $9 "$ResDir\huella.txt" r
  ${If} $9 != ""
    FileRead $9 $R1
    FileClose $9
  ${EndIf}
FunctionEnd

; ============================================================================
;  Página: mantenimiento (solo si ya hay instalación)
; ============================================================================
Function pgMantenerCreate
  ${If} $Modo != ""
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "Mantenimiento" "Ya existe una instalación de Nice Panel Control en esta PC ($PcIdVal)."
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0 100% 12u "¿Qué desea hacer? No se borra nada sin confirmación."
  Pop $0
  ${NSD_CreateRadioButton} 0 16u 100% 12u "Reparar instalación (mismos datos; reinstala el servicio y la interfaz de puesto)"
  Pop $hRadRep
  ${NSD_CreateRadioButton} 0 32u 100% 12u "Actualizar con esta versión del instalador (conserva la configuración)"
  Pop $hRadAct
  ${NSD_CreateRadioButton} 0 48u 100% 12u "Cambiar configuración (servidor, estación o usuario; vuelve a enrolar)"
  Pop $hRadRec
  ${NSD_CreateRadioButton} 0 64u 100% 12u "Desinstalar (se conserva la configuración salvo que confirme borrarla)"
  Pop $hRadDes
  ${NSD_Check} $hRadRep
  ${NSD_CreateLabel} 0 90u 100% 30u "Consejo: para consultar el estado use Configuración → Aplicaciones, o vuelva a abrir este instalador. El servicio se llama NicePanelAgent."
  nsDialogs::Show
FunctionEnd

Function pgMantenerLeave
  ${NSD_GetState} $hRadRep $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $Modo "reparar"
    Return
  ${EndIf}
  ${NSD_GetState} $hRadAct $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $Modo "actualizar"
    Return
  ${EndIf}
  ${NSD_GetState} $hRadRec $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $Modo "instalar"
    Return
  ${EndIf}
  ; Desinstalar
  MessageBox MB_YESNO|MB_ICONQUESTION "¿Desinstalar Nice Panel Control · Agente de puesto de este equipo?$\r$\n$\r$\nSe detendrá el servicio NicePanelAgent y se quitará la interfaz de puesto. La PC dejará de estar controlada por el panel." IDYES DlContinuar
  Abort
DlContinuar:
  StrCpy $BorrarDatos "0"
  MessageBox MB_YESNO|MB_ICONQUESTION "¿Desea CONSERVAR la configuración y los registros de la estación?$\r$\n$\r$\nSí = conservar (recomendado). No = se le preguntará si desea borrarlos." IDYES DlKeep
  MessageBox MB_YESNO|MB_ICONEXCLAMATION "¿Confirma que desea BORRAR la configuración de la estación (servidor, estación y token)? Esta acción no se puede deshacer." IDYES DlBorrar
DlKeep:
  Goto DlHacer
DlBorrar:
  StrCpy $BorrarDatos "1"
DlHacer:
  Call DesinstalarTodo
  Quit
FunctionEnd

; ============================================================================
;  Página: conexión al servidor (IP/puerto + huella TLS)
; ============================================================================
Function pgServidorCreate
  ${If} $Modo != "instalar"
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "Conexión al servidor" "Indique el servidor del panel (misma red local) y verifique su huella TLS."
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0u 100% 9u "IP o nombre del servidor del panel (la PC principal del local, p. ej. 192.168.1.10):"
  Pop $0
  ${NSD_CreateText} 0 10u 70% 13u "$SrvHost"
  Pop $hHost
  ${NSD_CreateLabel} 0 27u 20% 9u "Puerto:"
  Pop $0
  ${NSD_CreateText} 0 36u 20% 13u "$SrvPuerto"
  Pop $hPuerto
  ${NSD_CreateButton} 0 55u 58% 14u "Obtener huella TLS del servidor"
  Pop $hBtnHuella
  ${NSD_OnClick} $hBtnHuella OnObtenerHuella
  ${NSD_CreateLabel} 0 74u 100% 9u "Huella TLS del servidor (SHA-256):"
  Pop $0
  ${NSD_CreateLabel} 0 84u 100% 9u "Pulse el botón para consultarla en el servidor."
  Pop $hHuellaLbl
  ${NSD_CreateLabel} 0 97u 100% 9u "Huella TLS verificada (64 hex; puede escribirla o corregirla):"
  Pop $0
  ${NSD_CreateText} 0 107u 100% 13u "$HuellaVal"
  Pop $hHuella
  ${NSD_CreateCheckbox} 0 124u 100% 11u "Confirmo que esta huella coincide con la que muestra el panel."
  Pop $hChkHuella
  nsDialogs::Show
FunctionEnd

Function pgServidorLeave
  ${NSD_GetText} $hHost $SrvHost
  ${NSD_GetText} $hPuerto $SrvPuerto
  ${NSD_GetText} $hHuella $HuellaVal
  ${NSD_GetState} $hChkHuella $0
  ${If} $SrvHost == ""
    MessageBox MB_ICONEXCLAMATION "Escriba la IP o el nombre del servidor del panel."
    Abort
  ${EndIf}
  ${If} $SrvPuerto == ""
    MessageBox MB_ICONEXCLAMATION "Escriba el puerto del servidor (normalmente 8787)."
    Abort
  ${EndIf}
  StrLen $0 $HuellaVal
  ${If} $0 != "64"
    MessageBox MB_ICONEXCLAMATION "La huella TLS debe tener 64 caracteres hexadecimales. Pulse «Obtener huella TLS del servidor»."
    Abort
  ${EndIf}
  ${NSD_GetState} $hChkHuella $0
  ${If} $0 != ${BST_CHECKED}
    MessageBox MB_ICONEXCLAMATION "Marque la casilla de confirmación: la huella debe coincidir con la que muestra el panel."
    Abort
  ${EndIf}
FunctionEnd

Function OnObtenerHuella
  ${NSD_GetText} $hHost $SrvHost
  ${NSD_GetText} $hPuerto $SrvPuerto
  ${If} $SrvHost == ""
    MessageBox MB_ICONEXCLAMATION "Escriba primero la IP o el nombre del servidor."
    Return
  ${EndIf}
  ${If} $SrvPuerto == ""
    MessageBox MB_ICONEXCLAMATION "Escriba primero el puerto del servidor (normalmente 8787)."
    Return
  ${EndIf}
  ${NSD_SetText} $hHuellaLbl "Consultando el servidor..."
  StrCpy $R0 '-Modo huella -ServidorHost "$SrvHost" -Puerto "$SrvPuerto"'
  Call LlamarHelper
  ${If} $R9 == "0"
    Call LeerHuellaTxt
    ${If} $R1 != ""
      ${NSD_SetText} $hHuella $R1
      ${NSD_SetText} $hHuellaLbl "Huella obtenida. Verifíquela y marque la casilla."
    ${Else}
      ${NSD_SetText} $hHuellaLbl "No se recibió huella del servidor."
    ${EndIf}
  ${Else}
    Call LeerResultado
    ${NSD_SetText} $hHuellaLbl "No se pudo obtener la huella."
    MessageBox MB_ICONSTOP|MB_OK "$R1"
  ${EndIf}
FunctionEnd

; ============================================================================
;  Página: estación (PC-XX) y autorización de administrador
; ============================================================================
Function pgEstacionCreate
  ${If} $Modo != "instalar"
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "Estación y autorización" "Identifique esta PC y autorice el enrolamiento con un administrador del panel."
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0u 100% 9u "Nombre de la estación (igual que en el panel: PC-01, PC-02, PC-03 o PC-04):"
  Pop $0
  ${NSD_CreateText} 0 9u 30% 13u "$PcIdVal"
  Pop $hPcId
  ${NSD_CreateLabel} 0 25u 100% 17u "Código de enrolamiento (genérelo en el panel: Configuración → Estaciones; un solo uso, vence en 15 min):"
  Pop $0
  ${NSD_CreateText} 0 43u 40% 13u "$Codigo"
  Pop $hCodigo
  ${NSD_CreateLabel} 0 60u 100% 17u "Usuario estándar de Windows de la interfaz de puesto (pantalla de bloqueo); debe existir aquí. Por defecto Cyber."
  Pop $0
  ${NSD_CreateText} 0 78u 40% 13u "$PuestoUsr"
  Pop $hPuestoUsr
  ${NSD_CreateLabel} 0 96u 100% 20u "Ya no se piden contraseñas de administrador. El código se lee de un archivo temporal que se borra al instante y el token se guarda con permisos restringidos (C:\ProgramData\NicePanel\agente)."
  nsDialogs::Show
FunctionEnd

Function pgEstacionLeave
  ${NSD_GetText} $hPcId $PcIdVal
  ${NSD_GetText} $hCodigo $Codigo
  ${NSD_GetText} $hPuestoUsr $PuestoUsr
  ${If} $PcIdVal == ""
    MessageBox MB_ICONEXCLAMATION "Escriba el nombre de la estación (por ejemplo PC-01)."
    Abort
  ${EndIf}
  ${If} $Codigo == ""
    MessageBox MB_ICONEXCLAMATION "Escriba el código de enrolamiento que muestra el panel (Configuración → Estaciones)."
    Abort
  ${EndIf}
  ${If} $PuestoUsr == ""
    MessageBox MB_ICONEXCLAMATION "Escriba el usuario estándar de Windows para la interfaz de puesto (por ejemplo Cyber)."
    Abort
  ${EndIf}
FunctionEnd

; ============================================================================
;  Página: prueba de conexión
; ============================================================================
Function pgPruebaCreate
  ${If} $Modo != "instalar"
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "Prueba de conexión" "Verificando el servidor, la huella TLS y el código de enrolamiento."
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0u 100% 22u "Se comprobará: huella TLS fijada, respuesta del panel, el código de enrolamiento (sin consumirlo) y que el usuario del puesto exista en esta PC. No se instala nada todavía."
  Pop $0
  ${NSD_CreateLabel} 0 26u 100% 66u "Probando conexión..."
  Pop $hPruebaLbl
  ${NSD_CreateButton} 0 100u 30% 15u "Probar de nuevo"
  Pop $hBtnProbar
  ${NSD_OnClick} $hBtnProbar OnProbar
  Call EjecutarPrueba
  ${NSD_SetText} $hPruebaLbl $hPruebaMsg
  nsDialogs::Show
FunctionEnd

Function EjecutarPrueba
  StrCpy $hPruebaOk "0"
  StrCpy $hPruebaMsg "Probando conexión con $SrvHost`:$SrvPuerto ..."
  Call PrepararCodigoTmp
  StrCpy $R0 '-Modo probar -ServidorHost "$SrvHost" -Puerto "$SrvPuerto" -Huella "$HuellaVal" -PcId "$PcIdVal" -CodigoArchivo "$PLUGINSDIR\codigo.txt" -UsuarioPuesto "$PuestoUsr"'
  Call LlamarHelper
  Call LeerResultado
  ${If} $R0 == "1"
    StrCpy $hPruebaOk "1"
    StrCpy $hPruebaMsg "PRUEBA CORRECTA. $R1"
  ${Else}
    StrCpy $hPruebaOk "0"
    ${If} $R1 == ""
      StrCpy $hPruebaMsg "La prueba no pasó (código $R9). Revise los datos de conexión."
    ${Else}
      StrCpy $hPruebaMsg "LA PRUEBA NO PASÓ: $R1"
    ${EndIf}
  ${EndIf}
FunctionEnd

Function OnProbar
  Call EjecutarPrueba
  ${NSD_SetText} $hPruebaLbl $hPruebaMsg
FunctionEnd

Function pgPruebaLeave
  ${If} $hPruebaOk != "1"
    MessageBox MB_ICONEXCLAMATION "La prueba de conexión no pasó. Use «Probar de nuevo» o vuelva atrás (botón Atrás) para corregir servidor, puerto, huella, estación o código."
    Abort
  ${EndIf}
FunctionEnd

; ============================================================================
;  Sección principal de instalación
; ============================================================================
Section "Instalar"
  ${If} $Modo == "desinstalar"
    Call DesinstalarTodo
    Quit
  ${EndIf}

  StrCpy $InstOk "0"

  ${If} $Modo == "instalar"
    DetailPrint "== Enrolando la estación $PcIdVal en $SrvHost`:$SrvPuerto =="
    Call PrepararCodigoTmp
    StrCpy $R0 '-Modo enrolar -ServidorHost "$SrvHost" -Puerto "$SrvPuerto" -Huella "$HuellaVal" -PcId "$PcIdVal" -CodigoArchivo "$PLUGINSDIR\codigo.txt" -UsuarioPuesto "$PuestoUsr" -SalidaConfig "$PLUGINSDIR\payload\agente.json"'
    Call LlamarHelper
    ${If} $R9 != "0"
      Call LeerResultado
      ${If} $R1 == ""
        StrCpy $R1 "No se pudo enrolar la estación (código $R9)."
      ${EndIf}
      Goto fallo
    ${EndIf}
    DetailPrint "== Instalando servicio NicePanelAgent e interfaz de puesto =="
    nsExec::ExecToStack '"$PsExe" -NoProfile -ExecutionPolicy Bypass -File "$PLUGINSDIR\payload\agente-servicio.ps1" -Accion instalar -OrigenExe "$PLUGINSDIR\payload" -OrigenConfig "$PLUGINSDIR\payload\agente.json" -Usuario "$PuestoUsr"'
  ${Else}
    DetailPrint "== $Modo: reinstalando servicio NicePanelAgent e interfaz de puesto (se conserva la configuración) =="
    nsExec::ExecToStack '"$PsExe" -NoProfile -ExecutionPolicy Bypass -File "$PLUGINSDIR\payload\agente-servicio.ps1" -Accion actualizar -OrigenExe "$PLUGINSDIR\payload" -Usuario "$PuestoUsr"'
  ${EndIf}
  Pop $R9
  Pop $R8
  Delete "$PLUGINSDIR\payload\agente.json"
  ${If} $R8 != ""
    DetailPrint "$R8"
  ${EndIf}
  ${If} $R9 != "0"
    Call LeerResultado
    StrCpy $R1 "El servicio no pudo instalarse (código $R9). Revise C:\ProgramData\NicePanel\agente\logs\instalacion.log"
    Goto fallo
  ${EndIf}

  ; Registro de la instalación
  CreateDirectory "$INSTDIR"
  WriteRegStr HKLM "${REG_APP}" "Instalado" "1"
  WriteRegStr HKLM "${REG_APP}" "Version" "${APP_VER}"
  WriteRegStr HKLM "${REG_APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${REG_APP}" "UsuarioPuesto" "$PuestoUsr"
  ${If} $Modo == "instalar"
    WriteRegStr HKLM "${REG_APP}" "PcId" "$PcIdVal"
    WriteRegStr HKLM "${REG_APP}" "ServidorHost" "$SrvHost"
    WriteRegStr HKLM "${REG_APP}" "ServidorPuerto" "$SrvPuerto"
    WriteRegStr HKLM "${REG_APP}" "HuellaCert" "$HuellaVal"
  ${EndIf}

  ; Programas y características
  WriteRegStr HKLM "${REG_UNINST}" "DisplayName" "Nice Panel Control · Agente de puesto"
  WriteRegStr HKLM "${REG_UNINST}" "DisplayVersion" "${APP_VER}"
  WriteRegStr HKLM "${REG_UNINST}" "Publisher" "Nice Photo Store"
  WriteRegStr HKLM "${REG_UNINST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${REG_UNINST}" "DisplayIcon" "$INSTDIR\ciber-agente.exe,0"
  WriteRegStr HKLM "${REG_UNINST}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKLM "${REG_UNINST}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKLM "${REG_UNINST}" "NoModify" 1
  WriteRegDWORD HKLM "${REG_UNINST}" "NoRepair" 1
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  StrCpy $InstOk "1"
  DetailPrint "== Listo: estación instalada; servicio NicePanelAgent en ejecución =="
  Goto fin

fallo:
  SetErrorLevel 1
  ${IfNot} ${Silent}
    MessageBox MB_ICONSTOP|MB_OK "$R1"
  ${EndIf}
  Quit

fin:
SectionEnd

; ============================================================================
;  Desinstalación (compartida por el instalador y el desinstalador)
; ============================================================================
Function DesinstalarTodo
  DetailPrint "== Desinstalando el agente (servicio, tarea e interfaz de puesto) =="
  StrCpy $0 0
  ${If} $BorrarDatos == "1"
    nsExec::ExecToStack '"$PsExe" -NoProfile -ExecutionPolicy Bypass -File "$PLUGINSDIR\payload\agente-servicio.ps1" -Accion desinstalar -BorrarDatos'
  ${Else}
    nsExec::ExecToStack '"$PsExe" -NoProfile -ExecutionPolicy Bypass -File "$PLUGINSDIR\payload\agente-servicio.ps1" -Accion desinstalar'
  ${EndIf}
  Pop $0
  Pop $1
  ${If} $1 != ""
    DetailPrint "$1"
  ${EndIf}
  DeleteRegKey HKLM "${REG_APP}"
  DeleteRegKey HKLM "${REG_UNINST}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
FunctionEnd

Function un.DesinstalarTodo
  StrCpy $0 0
  ${If} $BorrarDatos == "1"
    nsExec::ExecToStack '"$PsExe" -NoProfile -ExecutionPolicy Bypass -File "$PLUGINSDIR\payload\agente-servicio.ps1" -Accion desinstalar -BorrarDatos'
  ${Else}
    nsExec::ExecToStack '"$PsExe" -NoProfile -ExecutionPolicy Bypass -File "$PLUGINSDIR\payload\agente-servicio.ps1" -Accion desinstalar'
  ${EndIf}
  Pop $0
  Pop $1
  DeleteRegKey HKLM "${REG_APP}"
  DeleteRegKey HKLM "${REG_UNINST}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
FunctionEnd

Section "Uninstall"
  ${If} ${Silent}
    Goto unHacer
  ${EndIf}
  MessageBox MB_YESNO|MB_ICONQUESTION "¿Desinstalar Nice Panel Control · Agente de puesto de este equipo?$\r$\n$\r$\nSe detendrá el servicio NicePanelAgent y se quitará la interfaz de puesto." IDYES unCont
  Goto unFin
unCont:
  MessageBox MB_YESNO|MB_ICONQUESTION "¿Desea CONSERVAR la configuración y los registros de la estación?$\r$\n$\r$\nSí = conservar (recomendado). No = se le preguntará si desea borrarlos." IDYES unKeep
  MessageBox MB_YESNO|MB_ICONEXCLAMATION "¿Confirma que desea BORRAR la configuración de la estación (servidor, estación y token)? Esta acción no se puede deshacer." IDYES unDel
  Goto unKeep
unDel:
  StrCpy $BorrarDatos "1"
unKeep:
unHacer:
  Call un.DesinstalarTodo
unFin:
SectionEnd

Function un.onInit
  SetRegView 64
  InitPluginsDir
  ${If} ${RunningX64}
    ${DisableX64FSRedirection}
  ${EndIf}
  StrCpy $PsExe "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe"
  StrCpy $BorrarDatos "0"
  SetOutPath "$PLUGINSDIR\payload"
  File "${PAYLOAD_DIR}\agente-servicio.ps1"
  SetOutPath "$PLUGINSDIR"
  ${GetParameters} $R0
  ${GetOptions} $R0 "/BORRARDATOS=" $0
  ${If} $0 == "1"
    StrCpy $BorrarDatos "1"
  ${EndIf}
FunctionEnd
