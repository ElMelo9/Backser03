; Instalador de CaronteSync 2 para Windows de 64 bits (Windows 10, 11 y Server 2016 o posterior).
; Lo compila construir.sh con: makensis -DVERSION=2.0.0 caronte.nsi
Unicode true
SetCompressor /SOLID lzma
SetCompressorDictSize 32
!include MUI2.nsh
!include x64.nsh
!include WinVer.nsh
!include LogicLib.nsh
!include FileFunc.nsh

!define EXE "..\target\x86_64-pc-windows-msvc\release"
!define BAJA "Software\Microsoft\Windows\CurrentVersion\Uninstall\CaronteSync2"

Name "CaronteSync"
OutFile "salida\CaronteSync-${VERSION}-instalador.exe"
InstallDir "$PROGRAMFILES64\CaronteSync"
InstallDirRegKey HKLM "Software\CaronteSync2" "Carpeta"
RequestExecutionLevel admin
ShowInstDetails show
BrandingText "CaronteSync ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "CaronteSync"
VIAddVersionKey "FileDescription" "Instalador de CaronteSync"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

!define MUI_ICON "..\ventana\iconos\caronte.ico"
!define MUI_UNICON "..\ventana\iconos\caronte.ico"
!define MUI_WELCOMEPAGE_TITLE "CaronteSync ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "Copias de seguridad de carpetas a discos, carpetas de red, Dropbox y Google Drive.$\r$\n$\r$\nSe instala como un servicio de Windows: las copias se hacen aunque nadie inicie sesión.$\r$\n$\r$\nPulse Siguiente para continuar."
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Abrir CaronteSync"
!define MUI_FINISHPAGE_RUN_FUNCTION Abrir
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Spanish"

Function .onInit
  SetRegView 64
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "CaronteSync 2 necesita Windows 10, Windows 11 o Windows Server 2016 o posterior, de 64 bits.$\r$\n$\r$\nPara Windows Server 2003 use CaronteSync 1.x." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

; La ventana se abre sin permisos de administrador, como la abrirá el usuario cada día.
Function Abrir
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\CaronteSync.exe"'
FunctionEnd

; Con el servicio nuevo, no con el instalado: las versiones anteriores a la 2.0.3 no saben detenerse
; sin borrar el servicio, y Windows tarda en soltar un servicio borrado.
!macro CerrarTodo PROGRAMA ORDEN
  DetailPrint "Cerrando CaronteSync..."
  nsExec::Exec 'taskkill /F /IM CaronteSync.exe'
  Pop $0
  nsExec::ExecToLog '"${PROGRAMA}" ${ORDEN}'
  Pop $0
  nsExec::Exec 'taskkill /F /IM caronte-servicio.exe'
  Pop $0
  Sleep 500
!macroend

Section "CaronteSync" Principal
  SectionIn RO
  SetRegView 64
  InitPluginsDir
  File "/oname=$PLUGINSDIR\caronte-preparar.exe" "${EXE}\caronte-servicio.exe"
  !insertmacro CerrarTodo "$PLUGINSDIR\caronte-preparar.exe" detener
  SetOutPath "$INSTDIR"
  File "${EXE}\CaronteSync.exe"
  File "${EXE}\caronte-servicio.exe"
  File "descargas\7za.exe"
  File /oname=LEAME.txt "..\README.md"
  SetOutPath "$INSTDIR\licencias"
  File /oname=7-Zip.txt "descargas\7-Zip-licencia.txt"
  File /oname=Hanken-Grotesk.txt "..\ventana\letra\OFL.txt"
  SetOutPath "$INSTDIR"

  ; Quien instala puede manejar CaronteSync sin ser administrador cada vez.
  ReadEnvStr $1 USERDOMAIN
  ReadEnvStr $2 USERNAME
  nsExec::ExecToLog '"$INSTDIR\caronte-servicio.exe" permitir "$1\$2"'
  Pop $0
  DetailPrint "Instalando el servicio..."
  nsExec::ExecToStack '"$INSTDIR\caronte-servicio.exe" instalar'
  Pop $0
  Pop $1
  DetailPrint "$1"
  ${If} $0 != 0
    SetErrorLevel 3
    MessageBox MB_ICONEXCLAMATION "No se pudo arrancar el servicio de CaronteSync.$\r$\n$\r$\n$1" /SD IDOK
  ${EndIf}

  SetShellVarContext all
  CreateShortcut "$SMPROGRAMS\CaronteSync.lnk" "$INSTDIR\CaronteSync.exe"

  WriteRegStr HKLM "Software\CaronteSync2" "Carpeta" "$INSTDIR"
  WriteUninstaller "$INSTDIR\desinstalar.exe"
  WriteRegStr HKLM "${BAJA}" "DisplayName" "CaronteSync"
  WriteRegStr HKLM "${BAJA}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${BAJA}" "DisplayIcon" "$INSTDIR\CaronteSync.exe"
  WriteRegStr HKLM "${BAJA}" "UninstallString" '"$INSTDIR\desinstalar.exe"'
  WriteRegStr HKLM "${BAJA}" "QuietUninstallString" '"$INSTDIR\desinstalar.exe" /S'
  WriteRegStr HKLM "${BAJA}" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKLM "${BAJA}" "NoModify" 1
  WriteRegDWORD HKLM "${BAJA}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "${BAJA}" "EstimatedSize" "$0"
SectionEnd

Section "Icono junto al reloj al iniciar sesión" Icono
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "CaronteSync" '"$INSTDIR\CaronteSync.exe" --bandeja'
SectionEnd

Section "Acceso directo en el escritorio" Escritorio
  SetShellVarContext all
  CreateShortcut "$DESKTOP\CaronteSync.lnk" "$INSTDIR\CaronteSync.exe"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${Principal} "El servicio que hace las copias y la ventana para configurarlas."
  !insertmacro MUI_DESCRIPTION_TEXT ${Icono} "Muestra el estado de las copias y los avisos."
  !insertmacro MUI_DESCRIPTION_TEXT ${Escritorio} "Un icono de CaronteSync en el escritorio."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  SetRegView 64
  SetShellVarContext all
  InitPluginsDir
  CopyFiles /SILENT "$INSTDIR\caronte-servicio.exe" "$PLUGINSDIR\caronte-preparar.exe"
  !insertmacro CerrarTodo "$PLUGINSDIR\caronte-preparar.exe" desinstalar
  Delete "$SMPROGRAMS\CaronteSync.lnk"
  Delete "$DESKTOP\CaronteSync.lnk"
  Delete "$INSTDIR\CaronteSync.exe"
  Delete "$INSTDIR\caronte-servicio.exe"
  Delete "$INSTDIR\7za.exe"
  Delete "$INSTDIR\LEAME.txt"
  Delete "$INSTDIR\licencias\7-Zip.txt"
  Delete "$INSTDIR\licencias\Hanken-Grotesk.txt"
  RMDir "$INSTDIR\licencias"
  Delete "$INSTDIR\desinstalar.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKLM "${BAJA}"
  DeleteRegKey HKLM "Software\CaronteSync2"
  DeleteRegKey HKCU "Software\CaronteSync2"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "CaronteSync"
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "¿Borrar también la configuración, las claves guardadas y el historial?$\r$\n$\r$\nLas copias de seguridad no se tocan." /SD IDNO IDNO conservar
    RMDir /r "$APPDATA\CaronteSync"
  conservar:
SectionEnd
