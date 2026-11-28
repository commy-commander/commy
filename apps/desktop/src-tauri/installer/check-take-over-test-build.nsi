Unicode true
!include MUI2.nsh

!define MANUFACTURER "Commy"
!define PRODUCTNAME "Commy Beta"
!define BUNDLEID "chat.commy.desktop.beta"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"

Name "${PRODUCTNAME}"
OutFile "${OUTPUT}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\${PRODUCTNAME}"

Var PassiveMode
Var UpdateMode
Var DeleteAppDataCheckboxState

!insertmacro MUI_PAGE_DIRECTORY
!include "take-over-test-build.nsh"
!include "data-folder.nsh"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  StrCpy $PassiveMode 0
  StrCpy $UpdateMode 1
FunctionEnd

Function un.onInit
  StrCpy $UpdateMode 0
  StrCpy $DeleteAppDataCheckboxState 0
FunctionEnd

Section Install
  !insertmacro NSIS_HOOK_PREINSTALL
  SetOutPath $INSTDIR
  !insertmacro NSIS_HOOK_POSTINSTALL
  WriteUninstaller "$INSTDIR\uninstall.exe"
SectionEnd

Section Uninstall
  !insertmacro NSIS_HOOK_PREUNINSTALL
  !insertmacro NSIS_HOOK_POSTUNINSTALL
SectionEnd
