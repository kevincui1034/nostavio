; Nostavio's NSIS hooks (tauri.conf.json > bundle > windows > nsis > installerHooks), included
; by nsis/installer.nsi.
;
; Two programs run from the install folder: the window (nostavio.exe) and the host it starts
; beside itself (nostavio-host.exe). Their files cannot be replaced or deleted while they run,
; so setup and uninstall first close the copies running FROM THE INSTALL FOLDER. Processes are
; found through the Windows Restart Manager by the full path of the file they run
; ($INSTDIR\nostavio.exe, $INSTDIR\nostavio-host.exe), never by name: a copy running from a
; build folder (target\release) or any other folder is not touched.
;
; Interactive setup or uninstall asks first (OK closes them, Cancel stops); silent (/S) and
; passive (/P) runs close them without asking, as the stock check does for the main binary.
; Both are closed in one Restart Manager session, so the window cannot start a new host
; between the two. The host is crash-safe (its store is SQLite with a write-ahead log), so
; being ended is acceptable. The stock template then runs its own check for nostavio.exe,
; which finds nothing left to close.

!macro NV_CloseInstalledCopies
  !define NV_ID ${__LINE__}

  nsis_tauri_utils::StrReplace "$(appRunning)" "{{product_name}}" "${PRODUCTNAME}"
  Pop $R1
  nsis_tauri_utils::StrReplace "$(appRunningOkKill)" "{{product_name}}" "${PRODUCTNAME}"
  Pop $R2
  nsis_tauri_utils::StrReplace "$(failedToKillApp)" "{{product_name}}" "${PRODUCTNAME}"
  Pop $R3

  !insertmacro RestartManager_StartSession $R0
  ${If} $R0 != ""
    StrCpy $R4 0
    !insertmacro RestartManager_RegisterFile $R0 "$INSTDIR\${MAINBINARYNAME}.exe"
    ${IfThen} $0 <> 0 ${|} StrCpy $R4 1 ${|}
    !insertmacro RestartManager_RegisterFile $R0 "$INSTDIR\nostavio-host.exe"
    ${IfThen} $0 <> 0 ${|} StrCpy $R4 1 ${|}
    ${If} $R4 = 0
      System::Call 'RSTRTMGR::RmGetList(p R0, *i .r1, *i .r2, p 0, *i .r3) i .r0'
      ; ERROR_SUCCESS: nothing runs from these files; ERROR_MORE_DATA: something does
      ${If} $0 = ${ERROR_MORE_DATA}
        DetailPrint "Closing ${PRODUCTNAME} programs running from $INSTDIR"
        IfSilent nv_kill_${NV_ID} 0
        ${IfThen} $PassiveMode != 1 ${|} MessageBox MB_OKCANCEL $R2 IDOK nv_kill_${NV_ID} IDCANCEL nv_cancel_${NV_ID} ${|}
        nv_kill_${NV_ID}:
          System::Call 'RSTRTMGR::RmShutdown(p R0, i ${RmForceShutdown}, p 0) i .r0'
          ${If} $0 = 0
            Goto nv_done_${NV_ID}
          ${EndIf}
          IfSilent nv_silent_${NV_ID} nv_ui_${NV_ID}
          nv_silent_${NV_ID}:
            System::Call 'kernel32::AttachConsole(i -1)i.r0'
            ${If} $0 != 0
              System::Call 'kernel32::GetStdHandle(i -11)i.r0'
              System::call 'kernel32::SetConsoleTextAttribute(i r0, i 0x0004)' ; set red color
              FileWrite $0 "$R1$\n"
            ${EndIf}
            !insertmacro RestartManager_EndSession $R0
            Abort
          nv_ui_${NV_ID}:
            !insertmacro RestartManager_EndSession $R0
            Abort $R3
        nv_cancel_${NV_ID}:
          !insertmacro RestartManager_EndSession $R0
          Abort $R1
        nv_done_${NV_ID}:
      ${EndIf}
    ${EndIf}
    !insertmacro RestartManager_EndSession $R0
  ${EndIf}

  !undef NV_ID
!macroend

; ---------------------------------------------------------------------------------------------
; Google Chrome
;
; Nostavio fills in application forms in Chrome. When Chrome is not on the PC, an interactive
; setup offers to install it: it asks first, downloads Google's own installer from dl.google.com,
; runs it only if Windows says it is signed by Google LLC, and never fails setup over it (the
; app's first screen offers Chrome again). Silent (/S), passive (/P) and update (/UPDATE) runs
; skip the whole step: an update must never start installing a browser.
;
; The address is Google's "tagged" installer, the one google.com/chrome serves, with usage
; statistics OFF (usagestats=0) and needsadmin=prefers: it installs for all users when the
; Windows permission prompt is accepted and for the current user when it is declined.

!define NV_CHROME_SETUP_URL "https://dl.google.com/tag/s/appguid%3D%7B8A69D345-D564-463C-AFF1-A69D9E530F96%7D%26browser%3D0%26usagestats%3D0%26appname%3DGoogle%2520Chrome%26needsadmin%3Dprefers/update2/installers/ChromeSetup.exe"
!define NV_CHROME_SETUP_FILE "$TEMP\nostavio-ChromeSetup.exe"

; $R9 = the full path of chrome.exe, or "" when Chrome is not installed. The same places the
; app looks in (nv-browser `find_chrome`): the usual install folders, then the `App Paths` key.
!macro NV_FindChrome
  StrCpy $R9 ""
  ${If} ${FileExists} "$PROGRAMFILES64\Google\Chrome\Application\chrome.exe"
    StrCpy $R9 "$PROGRAMFILES64\Google\Chrome\Application\chrome.exe"
  ${ElseIf} ${FileExists} "$PROGRAMFILES32\Google\Chrome\Application\chrome.exe"
    StrCpy $R9 "$PROGRAMFILES32\Google\Chrome\Application\chrome.exe"
  ${ElseIf} ${FileExists} "$LOCALAPPDATA\Google\Chrome\Application\chrome.exe"
    StrCpy $R9 "$LOCALAPPDATA\Google\Chrome\Application\chrome.exe"
  ${EndIf}
  ${If} $R9 == ""
    ReadRegStr $R8 HKCU "SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\chrome.exe" ""
    ${If} $R8 != ""
    ${AndIf} ${FileExists} "$R8"
      StrCpy $R9 "$R8"
    ${EndIf}
  ${EndIf}
  ${If} $R9 == ""
    ReadRegStr $R8 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\chrome.exe" ""
    ${If} $R8 != ""
    ${AndIf} ${FileExists} "$R8"
      StrCpy $R9 "$R8"
    ${EndIf}
  ${EndIf}
  ${If} $R9 == ""
  ${AndIf} ${RunningX64}
    SetRegView 64
    ReadRegStr $R8 HKLM "SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\chrome.exe" ""
    SetRegView lastused
    ${If} $R8 != ""
    ${AndIf} ${FileExists} "$R8"
      StrCpy $R9 "$R8"
    ${EndIf}
  ${EndIf}
!macroend

; Downloads Google's installer to NV_CHROME_SETUP_FILE. $R7 = "success", or what went wrong.
!macro NV_DownloadChromeSetup
  Delete "${NV_CHROME_SETUP_FILE}"
  NSISdl::download /TIMEOUT=30000 "${NV_CHROME_SETUP_URL}" "${NV_CHROME_SETUP_FILE}"
  Pop $R7
!macroend

; $R6 = "0" when Windows says the downloaded file carries a valid signature of Google LLC,
; anything else when it does not (or the check could not run). The path goes to PowerShell in
; an environment variable, so no character in it can be read as part of the command.
!macro NV_VerifyChromeSetup
  StrCpy $R6 "1"
  ${If} ${FileExists} "${NV_CHROME_SETUP_FILE}"
    System::Call 'Kernel32::SetEnvironmentVariable(t "NV_CHROME_SETUP", t "${NV_CHROME_SETUP_FILE}")'
    nsExec::ExecToStack `"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$s = Get-AuthenticodeSignature -LiteralPath $$env:NV_CHROME_SETUP; if ($$s.Status -eq 'Valid' -and $$s.SignerCertificate.Subject -like '*O=Google LLC*') { exit 0 } else { exit 3 }"`
    Pop $R6 ; the exit code, or "error" / "timeout"
    Pop $R8 ; its output, unused
    System::Call 'Kernel32::SetEnvironmentVariable(t "NV_CHROME_SETUP", p 0)'
  ${EndIf}
!macroend

; The whole step, for an interactive first install only.
!macro NV_OfferChrome
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} $UpdateMode <> 1
    !insertmacro NV_FindChrome
    ${If} $R9 == ""
      MessageBox MB_YESNO|MB_ICONQUESTION "${PRODUCTNAME} fills in job application forms in Google Chrome, and Chrome was not found on this PC.$\r$\n$\r$\nDownload and install Chrome now? It comes straight from Google.$\r$\n$\r$\nIf you choose No, ${PRODUCTNAME}'s first screen will offer it again." IDNO nv_chrome_done
      DetailPrint "Downloading Google Chrome"
      !insertmacro NV_DownloadChromeSetup
      ${If} $R7 == "success"
        !insertmacro NV_VerifyChromeSetup
        ${If} $R6 == "0"
          DetailPrint "Installing Google Chrome"
          ExecWait '"${NV_CHROME_SETUP_FILE}"' $R5
          DetailPrint "Google's installer ended with code $R5"
        ${Else}
          DetailPrint "Google Chrome was not installed: the download is not signed by Google"
          StrCpy $R5 "unsigned"
        ${EndIf}
      ${Else}
        DetailPrint "Google Chrome was not downloaded: $R7"
        StrCpy $R5 "download"
      ${EndIf}
      Delete "${NV_CHROME_SETUP_FILE}"
      ${If} $R5 != "0"
        MessageBox MB_OK|MB_ICONINFORMATION "Chrome was not installed.$\r$\n$\r$\n${PRODUCTNAME} is installed. Its first screen has an Install button for Chrome, or get it from google.com/chrome."
      ${EndIf}
    ${EndIf}
    nv_chrome_done:
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro NV_CloseInstalledCopies
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro NV_OfferChrome
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro NV_CloseInstalledCopies
!macroend
