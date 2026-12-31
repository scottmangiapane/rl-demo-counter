; Up to 0.3.0 the app was called RL Demo Count, which Windows sees as another
; app. Uninstall it first. That keeps the count, which both store in one place.
!macro NSIS_HOOK_PREINSTALL
  !define OLDKEY "${MANUKEY}\RL Demo Count"
  ReadRegStr $R0 HKCU "${OLDKEY}" ""
  ${If} $R0 != ""
    ${If} ${FileExists} "$R0\uninstall.exe"
      ExecWait '"$R0\uninstall.exe" /S _?=$R0'
      Delete "$R0\uninstall.exe"
      RMDir "$R0"
    ${EndIf}
    DeleteRegKey HKCU "${OLDKEY}"
  ${EndIf}
!macroend

