; AegisPC Custom NSIS Installer & Uninstaller Hooks (100% American English / en-US)
; - Smart Update vs. Repair/Reinstall detection (graceful process shutdown before overwrite)
; - Custom Interactive Uninstaller ("Are you sure?" + Task Scheduler/Startup cleanup
;   + optional deletion of %APPDATA%\AegisPC preferences & local SQLite aegis.db)
; - Fully safe under /S (silent), /P (passive), and /UPDATE modes.

!macro NSIS_HOOK_PREINSTALL
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} $UpdateMode <> 1
    StrCpy $R0 ""
    ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AegisPC" "DisplayVersion"
    ${If} $R0 == ""
      ReadRegStr $R0 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\AegisPC" "DisplayVersion"
    ${EndIf}

    ${If} $R0 != ""
      ${If} $R0 != "${VERSION}"
        MessageBox MB_YESNO|MB_ICONQUESTION "AegisPC version $R0 is currently installed on this computer.$\n$\nDo you want to UPDATE to version ${VERSION}?$\n(Your preferences, Terms of Service consent, and local aegis.db database will be safely preserved.)" IDYES +2
        Abort
      ${Else}
        MessageBox MB_YESNO|MB_ICONQUESTION "AegisPC version ${VERSION} is already installed on this computer.$\n$\nDo you want to repair or reinstall AegisPC ${VERSION}?" IDYES +2
        Abort
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ; Gracefully close running processes so executables are not locked during update/overwrite
  nsExec::ExecToStack 'taskkill /F /IM aegis-pc.exe'
  Pop $R1
  Pop $R2
  nsExec::ExecToStack 'taskkill /F /IM cloudflared.exe'
  Pop $R1
  Pop $R2
  Sleep 400
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Preserve all user data, preferences, and SQLite database during install/update
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} $UpdateMode <> 1
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Are you sure you want to uninstall AegisPC from this computer?$\n$\nBackground monitoring, the Floating Pill HUD, and Auto-Start will be stopped." IDYES +2
    Abort
  ${EndIf}

  ; Stop running AegisPC and cloudflared processes before removing files
  nsExec::ExecToStack 'taskkill /F /IM aegis-pc.exe'
  Pop $R1
  Pop $R2
  nsExec::ExecToStack 'taskkill /F /IM cloudflared.exe'
  Pop $R1
  Pop $R2
  Sleep 400

  ; Clean up Auto-Start entries only on full uninstall (never during /UPDATE)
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
