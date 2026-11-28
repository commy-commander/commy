!include LogicLib.nsh

!define OLD_TEST_BUILD_PRODUCT "Commy"
!define OLD_TEST_BUILD_FOLDER_KEY "Software\${MANUFACTURER}\${OLD_TEST_BUILD_PRODUCT}"

Var TakeOverTestBuild

!macro NSIS_HOOK_PREINSTALL
  StrCpy $TakeOverTestBuild 0
  ${If} $UpdateMode = 1
    ReadRegStr $0 SHCTX "${UNINSTKEY}" "UninstallString"
    ${If} $0 == ""
      StrCpy $UpdateMode 0
      StrCpy $TakeOverTestBuild 1
    ${EndIf}
  ${EndIf}
!macroend

!macro COMMY_AFTER_INSTALL
  ${If} $TakeOverTestBuild = 1
    ReadRegStr $0 HKCU "${OLD_TEST_BUILD_FOLDER_KEY}" ""
    ${If} $0 != ""
    ${AndIf} $0 != $INSTDIR
    ${AndIf} ${FileExists} "$0\uninstall.exe"
      ExecWait '"$0\uninstall.exe" /S _?=$0'
      Delete "$0\uninstall.exe"
      RMDir "$0"
    ${EndIf}
  ${EndIf}
!macroend
