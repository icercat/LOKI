; Tauri's confirmation checkbox is only an invitation to review. Never let
; its built-in recursive removal bypass the choices or the Rust path checks.
Var LokiReviewData
Var LokiFixedDrives
Var LokiReviewResult

!macro LokiReviewFunctions
  Function un.LokiFixedDrive
    ; FileFunc's GetDrives callback supplies the root in $9.
    StrCpy $0 $9 1
    StrCpy $LokiFixedDrives "$LokiFixedDrives$0"
    Push ""
  FunctionEnd

  Function un.LokiReview
    ; An uninstall-first reinstall runs the original executable in place
    ; (_?=). A standalone NSIS uninstall runs a temporary copy.
    System::Call 'kernel32::GetModuleFileNameW(p 0, w .r0, i ${NSIS_MAX_STRLEN}) i .r1'
    ${If} $1 = 0
    ${OrIf} $1 >= ${NSIS_MAX_STRLEN}
      Return
    ${EndIf}
    ${un.GetParent} "$0" $1
    ${If} $1 == $INSTDIR
      Return
    ${EndIf}

    ; Only allow a review when Restart Manager can verify a clean exit.
    ; Never force-close an app with a live profile for data cleanup.
    verify_loki_exit:
    StrCpy $LokiReviewResult "busy"
    !insertmacro RestartManager_StartSession $RestartManagerSession
    ${If} $RestartManagerSession != ""
      !insertmacro RestartManager_RegisterFile $RestartManagerSession "$INSTDIR\${MAINBINARYNAME}.exe"
      ${If} $0 == "0"
        System::Call 'RSTRTMGR::RmGetList(i $RestartManagerSession, *i .r1, *i 0, p 0, *i .r3) i .r0'
        ${If} $0 == "0"
        ${AndIf} $1 == "0"
          StrCpy $LokiReviewResult "closed"
        ${EndIf}
      ${EndIf}
      !insertmacro RestartManager_EndSession $RestartManagerSession
    ${EndIf}
    ${If} $LokiReviewResult != "closed"
      !insertmacro LokiText "尚未確認 Loki Omni 已關閉。請從系統匣結束 Loki Omni 後重試。" "Cannot verify that Loki Omni has exited. Quit Loki Omni from the system tray and retry."
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$LokiLoginText" IDRETRY verify_loki_exit
      SetErrorLevel 1
      Abort
    ${EndIf}
    StrCpy $LokiProbeDir $INSTDIR
    Call un.LokiReadRun
    ${If} $LokiMode == "error"
      !insertmacro LokiText "無法確認登入項目，已停止解除安裝。" "Cannot verify the sign-in entry. Uninstall stopped."
      !insertmacro LokiWarn
      SetErrorLevel 1
      Abort
    ${EndIf}
    StrCpy $LokiFixedDrives ""
    ${un.GetDrives} "HDD" "un.LokiFixedDrive"
    ClearErrors
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --review-uninstall $LANGUAGE "$LokiFixedDrives"' $LokiReviewResult
    ${If} ${Errors}
      StrCpy $LokiReviewResult "error"
    ${EndIf}
    BringToFront
    ; Only explicit completion codes count. Closing the review cancels.
    ${If} $LokiReviewResult == "42"
    ${OrIf} $LokiReviewResult == "43"
      Return
    ${EndIf}
    ${If} $LokiReviewResult != "44"
      !insertmacro LokiText "無法完成資料檢查。請重試，或取消勾選刪除資料以只解除安裝程式。" "The data review did not finish. Retry or uncheck data removal to uninstall just the program."
      !insertmacro LokiWarn
    ${EndIf}
    SetErrorLevel 1
    Abort
  FunctionEnd
!macroend

!macro LokiReviewData
  StrCpy $LokiReviewData $DeleteAppDataCheckboxState
  StrCpy $DeleteAppDataCheckboxState 0
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode != 1
  ${AndIf} $UpdateMode != 1
  ${AndIf} $LokiReviewData == 1
  ${AndIf} $DeleteAppDataCheckbox != ""
  ${AndIf} $DeleteAppDataCheckbox != 0
    Call un.LokiReview
  ${EndIf}
!macroend

!macro LokiForgetInstallerSettings
  ; Only after successful removal of the local profile. Leave unrelated
  ; registry values and other products from the same publisher alone.
  ${If} $LokiReviewResult == "42"
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" ""
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
  ${EndIf}
!macroend
