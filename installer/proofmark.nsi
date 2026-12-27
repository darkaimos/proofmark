; Instalador de Proofmark para Windows. Se instala solo para el usuario, sin permisos de administrador.
;   makensis -DVERSION=0.1.1 -DORIGEN=carpeta-con-el-programa -DSALIDA=proofmark-setup.exe installer/proofmark.nsi

Unicode true
Target amd64-unicode
SetCompressor /SOLID lzma
RequestExecutionLevel user
ManifestDPIAware true

!include MUI2.nsh
!include LogicLib.nsh

; 0.1.1-rc.2 -> 0.1.1, que es lo que admiten los datos del archivo.
!searchparse /noerrors "${VERSION}-" "" NUMERO "-"
!define REG_APP "Software\Microsoft\Windows\CurrentVersion\Uninstall\Proofmark"
!define TIPO "Proofmark.tex"

Name "Proofmark"
OutFile "${SALIDA}"
InstallDir "$LOCALAPPDATA\Programs\Proofmark"
InstallDirRegKey HKCU "${REG_APP}" "InstallLocation"
BrandingText "Proofmark ${VERSION}"
VIProductVersion "${NUMERO}.0"
VIAddVersionKey /LANG=0 "ProductName" "Proofmark"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileDescription" "Proofmark Setup"
VIAddVersionKey /LANG=0 "LegalCopyright" "MIT"

!define MUI_ICON "..\assets\proofmark.ico"
!define MUI_UNICON "..\assets\proofmark.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "panel.bmp"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\proofmark.exe"

!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Spanish"

LangString ESCRITORIO ${LANG_ENGLISH} "Desktop shortcut"
LangString ESCRITORIO ${LANG_SPANISH} "Acceso directo en el escritorio"
LangString ABRIR_TEX ${LANG_ENGLISH} "Open .tex files with Proofmark"
LangString ABRIR_TEX ${LANG_SPANISH} "Abrir los archivos .tex con Proofmark"
LangString DOCUMENTO ${LANG_ENGLISH} "LaTeX document"
LangString DOCUMENTO ${LANG_SPANISH} "Documento de LaTeX"
LangString EN_USO ${LANG_ENGLISH} "Proofmark is open. Close it and press Retry."
LangString EN_USO ${LANG_SPANISH} "Proofmark está abierto. Ciérralo y pulsa Reintentar."

; Con el programa abierto no se puede cambiar ni borrar.
!macro ESPERAR_CIERRE
  ${If} ${FileExists} "$INSTDIR\proofmark.exe"
    ${Do}
      ClearErrors
      FileOpen $0 "$INSTDIR\proofmark.exe" a
      ${IfNot} ${Errors}
        FileClose $0
        ${ExitDo}
      ${EndIf}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(EN_USO)" /SD IDCANCEL IDRETRY +3
      SetErrorLevel 2
      Quit
    ${Loop}
  ${EndIf}
!macroend

!define AVISAR_A_WINDOWS `System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'`

Section "Proofmark"
  SectionIn RO
  !insertmacro ESPERAR_CIERRE
  SetOutPath "$INSTDIR"
  File "${ORIGEN}/proofmark.exe"
  File "${ORIGEN}/LICENSE"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Proofmark.lnk" "$INSTDIR\proofmark.exe"

  WriteRegStr HKCU "${REG_APP}" "DisplayName" "Proofmark"
  WriteRegStr HKCU "${REG_APP}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${REG_APP}" "DisplayIcon" "$INSTDIR\proofmark.exe"
  WriteRegStr HKCU "${REG_APP}" "Publisher" "Dabi"
  WriteRegStr HKCU "${REG_APP}" "URLInfoAbout" "https://github.com/darkaimos/proofmark"
  WriteRegStr HKCU "${REG_APP}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${REG_APP}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${REG_APP}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${REG_APP}" "NoModify" 1
  WriteRegDWORD HKCU "${REG_APP}" "NoRepair" 1
  SectionGetSize 0 $0
  WriteRegDWORD HKCU "${REG_APP}" "EstimatedSize" $0
SectionEnd

Section "$(ABRIR_TEX)"
  WriteRegStr HKCU "Software\Classes\${TIPO}" "" "$(DOCUMENTO)"
  WriteRegStr HKCU "Software\Classes\${TIPO}\DefaultIcon" "" "$INSTDIR\proofmark.exe,0"
  WriteRegStr HKCU "Software\Classes\${TIPO}\shell\open\command" "" '"$INSTDIR\proofmark.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.tex\OpenWithProgids" "${TIPO}" ""
  ; Si otro programa ya abre los .tex, sigue siendo el predeterminado: Proofmark sale en «Abrir con».
  ReadRegStr $0 HKCU "Software\Classes\.tex" ""
  ${If} $0 == ""
    ReadRegStr $0 HKLM "Software\Classes\.tex" ""
  ${EndIf}
  ${If} $0 == ""
    WriteRegStr HKCU "Software\Classes\.tex" "" "${TIPO}"
  ${EndIf}
  ${AVISAR_A_WINDOWS}
SectionEnd

Section /o "$(ESCRITORIO)"
  CreateShortcut "$DESKTOP\Proofmark.lnk" "$INSTDIR\proofmark.exe"
SectionEnd

; Los documentos, los ajustes y las versiones guardadas no se tocan.
Section "Uninstall"
  !insertmacro ESPERAR_CIERRE
  Delete "$SMPROGRAMS\Proofmark.lnk"
  Delete "$DESKTOP\Proofmark.lnk"
  Delete "$INSTDIR\proofmark.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\uninstall.exe"
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"
  ReadRegStr $0 HKCU "Software\Classes\.tex" ""
  ${If} $0 == "${TIPO}"
    DeleteRegValue HKCU "Software\Classes\.tex" ""
  ${EndIf}
  DeleteRegValue HKCU "Software\Classes\.tex\OpenWithProgids" "${TIPO}"
  DeleteRegKey HKCU "Software\Classes\${TIPO}"
  DeleteRegKey HKCU "${REG_APP}"
  ${AVISAR_A_WINDOWS}
SectionEnd
