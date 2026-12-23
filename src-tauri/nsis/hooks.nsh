; AegisPC Custom NSIS Installer & Uninstaller Hooks (Tauri v2 compatible)
; - Smart Update vs Reinstall detection (with graceful process close before overwrite)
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
        MessageBox MB_YESNO|MB_ICONQUESTION "AegisPC versi $R0 terdeteksi di perangkat Anda.$\n$\nApakah Anda ingin melakukan UPDATE ke versi ${VERSION}?$\n(Preferensi, persetujuan TOS, dan database lokal aegis.db Anda akan tetap aman dipertahankan.)" IDYES +2
        Abort
      ${Else}
        MessageBox MB_YESNO|MB_ICONQUESTION "AegisPC versi ${VERSION} sudah terpasang di perangkat Anda.$\n$\nApakah Anda ingin memperbaiki / menginstal ulang AegisPC ${VERSION}?" IDYES +2
        Abort
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ; Tutup proses aktif dengan bersih agar file .exe tidak terkunci saat overwrite/update
  nsExec::ExecToStack 'taskkill /F /IM aegis-pc.exe'
  Pop $R1
  Pop $R2
  nsExec::ExecToStack 'taskkill /F /IM cloudflared.exe'
  Pop $R1
  Pop $R2
  Sleep 400
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Tidak melakukan penghapusan data pengguna saat install/update agar TOS & aegis.db tetap utuh
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} $UpdateMode <> 1
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Apakah Anda yakin ingin menghapus AegisPC dari komputer ini?$\n$\nAplikasi pemantauan, Floating Pill, dan Auto-Start AegisPC akan dihentikan." IDYES +2
    Abort
  ${EndIf}

  ; Hentikan proses AegisPC dan cloudflared jika masih aktif di latar belakang
  nsExec::ExecToStack 'taskkill /F /IM aegis-pc.exe'
  Pop $R1
  Pop $R2
  nsExec::ExecToStack 'taskkill /F /IM cloudflared.exe'
  Pop $R1
  Pop $R2
  Sleep 400

  ; Bersihkan jejak Auto-Start hanya saat uninstall penuh (bukan saat /UPDATE)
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
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Hapus juga data preferensi, persetujuan TOS, dan riwayat database lokal AegisPC?$\n$\nLokasi: $APPDATA\AegisPC$\n$\n• Pilih YES untuk menghapus bersih seluruh data.$\n• Pilih NO untuk menyimpan preferensi Anda jika berencana menginstal ulang nanti." IDYES aegis_del_appdata IDNO aegis_keep_appdata
      aegis_del_appdata:
        RMDir /r "$APPDATA\AegisPC"
      aegis_keep_appdata:
    aegis_skip_appdata_prompt:

    MessageBox MB_OK|MB_ICONINFORMATION "AegisPC telah berhasil dihapus dari komputer Anda."
  ${EndIf}
!macroend
