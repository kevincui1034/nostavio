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

!macro NSIS_HOOK_PREINSTALL
  !insertmacro NV_CloseInstalledCopies
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro NV_CloseInstalledCopies
!macroend
