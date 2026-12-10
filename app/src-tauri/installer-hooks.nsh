; Re-Route installer hooks: offer to install / remove the virtual audio driver (needs administrator permission).
; Only active when this build ships a driver package ($INSTDIR\driver-package\reroute-audio.inf).
; The app does the work: "reroute-app.exe --driver status|install DIR|uninstall" (status exit codes: 0 running, 10 not installed).

!macro NSIS_HOOK_POSTINSTALL
  IfFileExists "$INSTDIR\driver-package\reroute-audio.inf" 0 reroute_post_done
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --driver status' $0
  IntCmp $0 0 reroute_post_done 0 0
  MessageBox MB_YESNO|MB_ICONQUESTION "Install the Re-Route virtual audio devices (System, Browser, Stream, Music, Game, AUX, Stream Mic, Aux Mic)?$\r$\n$\r$\nWindows will ask for administrator permission." /SD IDNO IDNO reroute_post_done
  ExecShell "runas" "$INSTDIR\${MAINBINARYNAME}.exe" '--driver install "$INSTDIR\driver-package"' SW_HIDE
  reroute_post_done:
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --driver status' $0
    IntCmp $0 10 reroute_pre_done 0 0
    MessageBox MB_YESNO|MB_ICONQUESTION "Also remove the Re-Route virtual audio devices from Windows?" /SD IDNO IDNO reroute_pre_done
    ExecShell "runas" "$INSTDIR\${MAINBINARYNAME}.exe" '--driver uninstall' SW_HIDE
    Sleep 4000
    reroute_pre_done:
  ${EndIf}
!macroend
