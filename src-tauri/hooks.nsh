; Canonical Vxray NSIS hooks (referenced by bundle.windows.nsis.installerHooks in tauri.conf.json).
; `installer-hooks.nsh` was an unreferenced duplicate and has been removed.

!macro VXRAY_KILL_CORES
  nsExec::ExecToLog 'taskkill /F /IM vxray-rust.exe /T'
  nsExec::ExecToLog 'taskkill /F /IM sing-box.exe /T'
  nsExec::ExecToLog 'taskkill /F /IM xray.exe /T'
  ; Legacy v2.2 helper process names (upgrades from older builds may still have these alive)
  nsExec::ExecToLog 'taskkill /F /IM vxray-tun.exe /T'
  nsExec::ExecToLog 'taskkill /F /IM stat-tracker.exe /T'
  nsExec::ExecToLog 'taskkill /F /IM vxray-core.exe /T'
  Sleep 800
!macroend

!macro VXRAY_RESET_SYSTEM_PROXY
  ; Reset only Vxray's own local proxy (default 2080 or configured settings.local_port),
  ; never a proxy configured manually or by another application on a different port.
  Push $1
  Push $2
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyServer"
  ${If} $0 != ""
    nsExec::ExecToStack "powershell -NoProfile -NonInteractive -Command $\"try { $$s = Get-Content -Raw (Join-Path $$env:APPDATA 'Vxray\settings.json') | ConvertFrom-Json; if ($$s.local_port) { [Console]::Write($$s.local_port) } } catch {}$\""
    Pop $1
    Pop $2
    ${If} $0 == "127.0.0.1:2080"
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyServer"
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyOverride"
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "AutoConfigURL"
      WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyEnable" 0
    ${ElseIf} $2 != ""
      ${If} $0 == "127.0.0.1:$2"
        DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyServer"
        DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyOverride"
        DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "AutoConfigURL"
        WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Internet Settings" "ProxyEnable" 0
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Pop $2
  Pop $1
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro VXRAY_KILL_CORES
  !insertmacro VXRAY_RESET_SYSTEM_PROXY
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro VXRAY_KILL_CORES
  !insertmacro VXRAY_RESET_SYSTEM_PROXY
!macroend
