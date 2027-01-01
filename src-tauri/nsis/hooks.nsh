; AegisPC Custom NSIS Installer & Uninstaller Hooks (100% American English / en-US)
; - Seamless in-place install & upgrade: users never have to uninstall first — just click Next.
; - Fast, zero-prompt silent/passive updates (ideal for in-app auto-updater).
; - Interactive Uninstaller ("Are you sure?" + Task Scheduler/Startup cleanup
;   + optional deletion of %APPDATA%\AegisPC preferences & local SQLite aegis.db).

!macro NSIS_HOOK_PREINSTALL
  ; Gracefully close running processes so executables are never locked during install or update.
  ; Works seamlessly in both interactive Setup and /S /P /UPDATE modes with zero blocking popups.
  nsExec::ExecToStack 'taskkill /F /IM aegis-pc.exe'
  Pop $R1
  Pop $R2
  nsExec::ExecToStack 'taskkill /F /IM cloudflared.exe'
  Pop $R1
  Pop $R2

  ; Brief pause only for interactive setup; keep automated updates as fast as possible.
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} $UpdateMode <> 1
    Sleep 250
  ${Else}
    Sleep 150
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Preserve all user preferences, TOS consent, Fleet settings, and local aegis.db database.
  ; perMachine installs must live under Program Files so the elevated Auto-Start task
  ; never launches a user-writable executable. Drop leftover tasks that point elsewhere.
  StrCpy $R4 0
  StrLen $R0 "$PROGRAMFILES64"
  ${If} $R0 > 0
    StrCpy $R1 "$INSTDIR" $R0
    ${If} $R1 == "$PROGRAMFILES64"
      StrCpy $R4 1
    ${EndIf}
  ${EndIf}
  StrLen $R0 "$PROGRAMFILES"
  ${If} $R0 > 0
    StrCpy $R1 "$INSTDIR" $R0
    ${If} $R1 == "$PROGRAMFILES"
      StrCpy $R4 1
    ${EndIf}
  ${EndIf}
  ${If} $R4 != 1
    nsExec::ExecToStack 'schtasks /Delete /F /TN "AegisPC_AutoStart"'
    Pop $R1
    Pop $R2
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Never prompt or delete Task Scheduler/Startup entries during an in-place /UPDATE run.
  ${If} $UpdateMode <> 1
    ${IfNot} ${Silent}
    ${AndIf} $PassiveMode <> 1
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Are you sure you want to uninstall AegisPC from this computer?$\n$\nBackground monitoring, the Floating Pill HUD, Fleet Monitor, and Auto-Start will be stopped." IDYES +2
      Abort
    ${EndIf}
  ${EndIf}

  ; Stop running AegisPC and cloudflared processes before removing files.
  nsExec::ExecToStack 'taskkill /F /IM aegis-pc.exe'
  Pop $R1
  Pop $R2
  nsExec::ExecToStack 'taskkill /F /IM cloudflared.exe'
  Pop $R1
  Pop $R2
  Sleep 250

  ; Clean up Auto-Start entries only on full uninstall (never during /UPDATE).
  ${If} $UpdateMode <> 1
    nsExec::ExecToStack 'schtasks /Delete /F /TN "AegisPC_AutoStart"'
    Pop $R1
    Pop $R2
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "AegisPC"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "AegisPC"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    IfFileExists "$APPDATA\AegisPC\*.*" 0 aegis_skip_appdata_prompt
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Do you also want to delete your preferences, Terms of Service consent, and local AegisPC database?$\n$\nLocation: $APPDATA\AegisPC$\n$\n- Select YES to permanently delete all local data.$\n- Select NO to keep your preferences in case you reinstall later." IDYES aegis_del_appdata IDNO aegis_keep_appdata
      aegis_del_appdata:
        RMDir /r "$APPDATA\AegisPC"
      aegis_keep_appdata:
    aegis_skip_appdata_prompt:

    MessageBox MB_OK|MB_ICONINFORMATION "AegisPC has been successfully uninstalled from your computer."
  ${EndIf}
!macroend
