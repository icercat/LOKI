; Tauri includes this file before declaring MAINBINARYNAME, the install flags
; and the pages. Expand the functions at PREFINISHPAGE, when all are available.
!define LOKI_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define LOKI_RUN_NAME "Loki"
!include "${TAURIDIR}\nsis\uninstall.nsh"

Var LokiLoginBox
Var LokiAvatarBox
Var LokiLoginText
Var LokiShownMode
Var LokiChoice
Var LokiProbeDir
Var LokiMode
Var LokiOldDir
Var LokiPreviousVersion
Var LokiOldMode
Var LokiSaveOther
Var LokiOtherKey
Var LokiOtherData
Var LokiOtherSize
Var LokiOtherType

; The hook runs before MUI_LANGUAGE defines LANG_TRADCHINESE (LCID 1028).
!macro LokiText zh en
  ${If} $LANGUAGE == 1028
    StrCpy $LokiLoginText "${zh}"
  ${Else}
    StrCpy $LokiLoginText "${en}"
  ${EndIf}
!macroend

!macro LokiWarn
  DetailPrint "$LokiLoginText"
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode != 1
    MessageBox MB_OK|MB_ICONEXCLAMATION "$LokiLoginText"
  ${EndIf}
!macroend

; Tauri's stock non-update uninstaller deletes Run\Loki by name. Keep a
; foreign value in memory across that deletion, preserving its type and bytes.
; Generate the same checks for the installer (legacy upgrades) and uninstaller.
!macro LokiRunFunctions prefix
  Function ${prefix}LokiReadRun
    System::Store S
    StrCpy $LokiMode "error"
    ; Match SetContext's registry view. Request query + set access so we can
    ; restore an unrelated value before allowing a destructive uninstall.
    System::Call 'advapi32::RegOpenKeyExW(p 0x80000001, w "${LOKI_RUN_KEY}", i 0, i ${LOKI_RUN_ACCESS}, *p .r0) i .r1'
    ${If} $1 == 2
      StrCpy $LokiMode "off"
      Goto done
    ${ElseIf} $1 != 0
      Goto done
    ${EndIf}
    System::Call 'advapi32::RegQueryValueExW(p r0, w "${LOKI_RUN_NAME}", p 0, *i .r2, p 0, *i .r3) i .r1'
    ${If} $1 == 2
      StrCpy $LokiMode "off"
      Goto close
    ${ElseIf} $1 != 0
      Goto close
    ${EndIf}

    ; Only a complete REG_SZ with the exact executable and arguments is ours.
    ; Check the byte count too, so embedded NULs cannot conceal extra data.
    StrCpy $LokiMode "other"
    ${If} $2 == 1
    ${AndIf} $3 <= 522
    ${AndIf} $LokiProbeDir != ""
      ClearErrors
      ReadRegStr $4 HKCU "${LOKI_RUN_KEY}" "${LOKI_RUN_NAME}"
      ${IfNot} ${Errors}
        StrLen $5 $4
        IntOp $5 $5 + 1
        IntOp $5 $5 * 2
        ${If} $5 = $3
          ${If} $4 S== '"$LokiProbeDir\${MAINBINARYNAME}.exe" --login'
            StrCpy $LokiMode "main"
          ${ElseIf} $4 S== '"$LokiProbeDir\${MAINBINARYNAME}.exe" --login --avatar-only'
            StrCpy $LokiMode "avatar"
          ${EndIf}
        ${EndIf}
      ${EndIf}
    ${EndIf}

    ${If} $LokiSaveOther == 1
    ${AndIf} $LokiMode == "other"
      StrCpy $LokiMode "error"
      ${If} $3 > 1048576
        Goto close
      ${EndIf}
      IntOp $4 $3 + 1
      System::Alloc $4
      Pop $4
      ${If} $4 = 0
        Goto close
      ${EndIf}
      System::Call 'advapi32::RegQueryValueExW(p r0, w "${LOKI_RUN_NAME}", p 0, *i .r2, p r4, *i r3r3) i .r1'
      ${If} $1 != 0
        System::Free $4
        Goto close
      ${EndIf}
      StrCpy $LokiOtherKey $0
      StrCpy $LokiOtherData $4
      StrCpy $LokiOtherSize $3
      StrCpy $LokiOtherType $2
      StrCpy $LokiMode "other"
      Goto done
    ${EndIf}
    close:
      System::Call 'advapi32::RegCloseKey(p r0)'
    done:
      ClearErrors
      System::Store L
  FunctionEnd

  Function ${prefix}LokiReleaseRun
    ${If} $LokiOtherData == ""
      Return
    ${EndIf}
    System::Store S
    StrCpy $0 0
    ${If} $LokiSaveOther == 1
      ; Never overwrite a value created while the wizard was running.
      System::Call 'advapi32::RegQueryValueExW(p $LokiOtherKey, w "${LOKI_RUN_NAME}", p 0, p 0, p 0, *i .r1) i .r0'
      ${If} $0 == 2
        System::Call 'advapi32::RegSetValueExW(p $LokiOtherKey, w "${LOKI_RUN_NAME}", i 0, i $LokiOtherType, p $LokiOtherData, i $LokiOtherSize) i .r0'
      ${EndIf}
    ${EndIf}
    System::Call 'advapi32::RegCloseKey(p $LokiOtherKey)'
    System::Free $LokiOtherData
    StrCpy $LokiOtherData ""
    ${If} $0 != 0
      !insertmacro LokiText "無法還原原有的 Loki 登入項目，請檢查 Windows 啟動設定。" "Could not restore the previous Loki sign-in entry. Check Windows Startup settings."
      !insertmacro LokiWarn
      SetErrorLevel 1
    ${EndIf}
    System::Store L
  FunctionEnd
!macroend

!macro NSIS_HOOK_PREFINISHPAGE
  !if "${ARCH}" == "x86"
    !define LOKI_RUN_ACCESS 0x203
  !else
    !define LOKI_RUN_ACCESS 0x103
  !endif
  !insertmacro LokiRunFunctions ""
  !insertmacro LokiRunFunctions "un."
  !insertmacro LokiReviewFunctions

  ; Leave SkipIfPassive, RunMainBinary and CreateOrUpdateDesktopShortcut intact.
  !define MUI_CUSTOMFUNCTION_GUIINIT LokiRememberStartup
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW LokiStartupShow
  !define MUI_PAGE_CUSTOMFUNCTION_LEAVE LokiStartupLeave

  ; PageLeaveReinstall can invoke an older uninstaller before PREINSTALL.
  Function LokiRememberStartup
    StrCpy $LokiPreviousVersion ""
    Push $PreviousInstallDir
    Call GetPreviousInstallLocation
    StrCpy $LokiOldDir $PreviousInstallDir
    Pop $PreviousInstallDir
    ClearErrors
    ${If} $LokiOldDir == ""
      Return
    ${EndIf}
    ; The uninstall key is indexed by display name alone. Only migrate an
    ; existing opt-in when the registered publisher and executable also match.
    StrCpy $LokiProbeDir ""
    ReadRegStr $LokiLoginText HKCU "${UNINSTKEY}" "Publisher"
    ${If} $LokiLoginText == "${MANUFACTURER}"
      ReadRegStr $LokiLoginText HKCU "${UNINSTKEY}" "MainBinaryName"
      ${If} $LokiLoginText == "${MAINBINARYNAME}.exe"
        StrCpy $LokiProbeDir $LokiOldDir
        ; The 0.3.23 installer does not know about health receipts. A restore
        ; to it can leave a stale LokiLastGood from the version being removed.
        ReadRegStr $LokiLoginText HKCU "${UNINSTKEY}" "DisplayVersion"
        ${If} $LokiLoginText == "0.3.23"
          StrCpy $LokiPreviousVersion $LokiLoginText
        ${Else}
          ReadRegStr $LokiPreviousVersion HKCU "${UNINSTKEY}" "LokiLastGood"
        ${EndIf}
        ClearErrors
      ${EndIf}
    ${EndIf}
    ${IfNot} ${Silent}
    ${AndIf} $UpdateMode != 1
      StrCpy $LokiSaveOther 1
    ${EndIf}
    Call LokiReadRun
    StrCpy $LokiOldMode $LokiMode
    ${If} $LokiMode == "error"
    ${AndIf} $LokiSaveOther == 1
      !insertmacro LokiText "無法確認原有的登入項目，已停止安裝。" "Setup stopped because the existing sign-in entry could not be checked."
      !insertmacro LokiWarn
      SetErrorLevel 1
      Quit
    ${EndIf}
  FunctionEnd

  Function LokiFinishPreviousUninstall
    ${If} $UninstallExitCode != "0"
    ${OrIf} $WixUninstallKey != ""
      StrCpy $LokiSaveOther 0
    ${EndIf}
    Call LokiReleaseRun
    StrCpy $LokiSaveOther 0
  FunctionEnd

  Function .onGUIEnd
    ; Also cover cancellation after the user chose uninstall-first.
    Call LokiFinishPreviousUninstall
  FunctionEnd

  Function LokiWriteStartup
    ; The caller just rechecked ownership or confirmed that the name is free.
    ClearErrors
    ${If} $LokiChoice == "off"
      DeleteRegValue HKCU "${LOKI_RUN_KEY}" "${LOKI_RUN_NAME}"
    ${Else}
      StrCpy $LokiLoginText '"$INSTDIR\${MAINBINARYNAME}.exe" --login'
      ${If} $LokiChoice == "avatar"
        StrCpy $LokiLoginText '$LokiLoginText --avatar-only'
      ${EndIf}
      StrLen $LokiMode $LokiLoginText
      ${If} $LokiMode > 260
      ${OrIfNot} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
        SetErrors
      ${Else}
        WriteRegStr HKCU "${LOKI_RUN_KEY}" "${LOKI_RUN_NAME}" "$LokiLoginText"
      ${EndIf}
    ${EndIf}
    ${If} ${Errors}
      !insertmacro LokiText "無法變更登入設定。請在 Loki 設定中重試。" "Could not change sign-in settings. Try again in Loki settings."
      !insertmacro LokiWarn
      ClearErrors
    ${EndIf}
  FunctionEnd

  Function LokiLoginChanged
    Pop $LokiLoginBox
    ${NSD_GetState} $LokiLoginBox $LokiChoice
    EnableWindow $LokiAvatarBox $LokiChoice
  FunctionEnd

  Function LokiStartupShow
    StrCpy $LokiLoginBox ""
    ${If} ${Silent}
    ${OrIf} $PassiveMode = 1
    ${OrIf} $UpdateMode = 1
    ${OrIf} ${RebootFlag}
      Return
    ${EndIf}
    StrCpy $LokiProbeDir $INSTDIR
    Call LokiReadRun
    StrCpy $LokiShownMode $LokiMode
    ${If} $LokiMode == "other"
    ${OrIf} $LokiMode == "error"
      !insertmacro LokiText "無法安全變更現有的 Loki 登入項目，已保留原設定。" "The existing Loki sign-in entry cannot be changed safely. It will be left alone."
      ${NSD_CreateLabel} 120u 130u 195u 34u "$LokiLoginText"
      Pop $LokiChoice
      SetCtlColors $LokiChoice "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
      Return
    ${EndIf}

    ; MUI2 Finish.nsh puts Run at 90u and the desktop shortcut at 110u.
    !insertmacro LokiText "登入 Windows 時啟動 Loki" "Start Loki when I sign in to Windows"
    ${NSD_CreateCheckbox} 120u 130u 195u 14u "$LokiLoginText"
    Pop $LokiLoginBox
    !insertmacro LokiText "登入時只顯示桌面角色" "Show only the avatar at sign-in"
    ${NSD_CreateCheckbox} 132u 150u 183u 14u "$LokiLoginText"
    Pop $LokiAvatarBox
    ${If} $LokiLoginBox = 0
    ${OrIf} $LokiAvatarBox = 0
      EnableWindow $LokiLoginBox 0
      EnableWindow $LokiAvatarBox 0
      StrCpy $LokiLoginBox ""
      Return
    ${EndIf}
    SetCtlColors $LokiLoginBox "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
    SetCtlColors $LokiAvatarBox "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
    ${NSD_Uncheck} $LokiLoginBox
    ${NSD_Uncheck} $LokiAvatarBox
    ${If} $LokiMode == "off"
      EnableWindow $LokiAvatarBox 0
    ${Else}
      ${NSD_Check} $LokiLoginBox
      ${If} $LokiMode == "avatar"
        ${NSD_Check} $LokiAvatarBox
      ${EndIf}
    ${EndIf}
    ${NSD_OnClick} $LokiLoginBox LokiLoginChanged
  FunctionEnd

  Function LokiStartupLeave
    ${If} $LokiLoginBox == ""
      Return
    ${EndIf}
    ${NSD_GetState} $LokiLoginBox $LokiChoice
    ${If} $LokiChoice == ${BST_CHECKED}
      ${NSD_GetState} $LokiAvatarBox $LokiChoice
      ${If} $LokiChoice == ${BST_CHECKED}
        StrCpy $LokiChoice "avatar"
      ${Else}
        StrCpy $LokiChoice "main"
      ${EndIf}
    ${Else}
      StrCpy $LokiChoice "off"
    ${EndIf}
    ${If} $LokiChoice != $LokiShownMode
      Call LokiReadRun
      ${If} $LokiMode == $LokiShownMode
        Call LokiWriteStartup
      ${Else}
        !insertmacro LokiText "登入項目已變更。請在 Loki 設定中確認。" "The sign-in entry changed. Check it in Loki settings."
        !insertmacro LokiWarn
      ${EndIf}
    ${EndIf}
  FunctionEnd
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; Silent setup skips GUI initialization and the reinstall page.
  ${If} ${Silent}
    Call LokiRememberStartup
  ${EndIf}
  Call LokiFinishPreviousUninstall
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $LokiPreviousVersion != ""
  ${AndIf} $LokiPreviousVersion != "${VERSION}"
    WriteRegStr SHCTX "${UNINSTKEY}" "LokiPrevious" "$LokiPreviousVersion"
    WriteRegStr SHCTX "${UNINSTKEY}" "LokiLastGood" "$LokiPreviousVersion"
    WriteRegStr SHCTX "${UNINSTKEY}" "LokiHealth" "pending"
    ${If} $NoShortcutMode != 1
      ${IfNot} ${FileExists} "$SMPROGRAMS\Loki 更新復原.lnk"
        CreateShortcut "$SMPROGRAMS\Loki 更新復原.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "--recover-update"
      ${EndIf}
    ${EndIf}
    ${If} $UpdateMode = 1
      ${GetParameters} $InstallerArgs
      ${GetOptions} $InstallerArgs "/R" $0
      ${IfNot} ${Errors}
        nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" "--watch-update"
      ${EndIf}
    ${EndIf}
    ClearErrors
  ${EndIf}
  ; Carry an existing opt-in across uninstall-first or a change of directory.
  ; A normal in-place update needs no change to the Run entry.
  ${If} $LokiOldMode == "main"
  ${OrIf} $LokiOldMode == "avatar"
    StrCpy $LokiProbeDir $LokiOldDir
    Call LokiReadRun
    StrCpy $LokiChoice $LokiOldMode
    ${If} $LokiMode == "off"
    ${AndIf} $UninstallExitCode == "0"
    ${AndIf} $WixUninstallKey == ""
      Call LokiWriteStartup
    ${ElseIf} $LokiMode == $LokiOldMode
    ${AndIf} $LokiOldDir != $INSTDIR
      Call LokiWriteStartup
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Snapshot the Run entry after the review, which may stay open for a while.
  !insertmacro LokiReviewData
  ${If} $UpdateMode != 1
    StrCpy $LokiProbeDir $INSTDIR
    StrCpy $LokiSaveOther 1
    Call un.LokiReadRun
    ${If} $LokiMode == "error"
      !insertmacro LokiText "無法保護現有的登入項目，已停止解除安裝。" "Uninstall stopped because the sign-in entry could not be protected."
      !insertmacro LokiWarn
      SetErrorLevel 1
      Abort
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro IsShortcutTarget "$SMPROGRAMS\Loki 更新復原.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  Pop $ShortcutTargetMatches
  ${If} $ShortcutTargetMatches = 1
    Delete "$SMPROGRAMS\Loki 更新復原.lnk"
  ${EndIf}
  Call un.LokiReleaseRun
  !insertmacro LokiForgetInstallerSettings
!macroend
