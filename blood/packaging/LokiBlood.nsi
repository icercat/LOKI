; Standalone per-user Blood test package. Build with package.ps1 only.
Unicode true
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma
CRCCheck force
!include "LogicLib.nsh"
!include "x64.nsh"
!include "Contents.nsh"
!define DEST "$LOCALAPPDATA\Programs\Loki Blood"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\LokiBlood.LocalTest.x64"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define REMOVE_EXE "Uninstall-Loki-Blood.exe"
!define LINK "Loki Blood.lnk"
!include "Ownership.nsh"

Name "Loki Blood ${BLOOD_VERSION} (x64)"
OutFile "LokiBloodPackage.exe"
InstallDir "${DEST}"
VIProductVersion "${BLOOD_QUAD}"
VIAddVersionKey /LANG=1028 "ProductName" "Loki Blood"
VIAddVersionKey /LANG=1028 "ProductVersion" "${BLOOD_VERSION}"
VIAddVersionKey /LANG=1028 "FileDescription" "Loki Blood 本機測試版安裝程式 (x64)"
VIAddVersionKey /LANG=1028 "FileVersion" "${BLOOD_VERSION}"
VIAddVersionKey /LANG=1028 "LegalCopyright" "© 2026 Suko Kuo"

Page components
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles
LoadLanguageFile "${NSISDIR}\Contrib\Language files\TradChinese.nlf"
ComponentText "僅供目前的使用者安裝。保留正式版設定，不會自動啟動或檢查更新。請先關閉 Loki Blood。"
UninstallText "請先關閉 Loki Blood。只移除本次安裝的程式與未變更的捷徑。個人資料、對話、設定及修改過的檔案都會保留。"
ShowInstDetails show
ShowUninstDetails show

Var RootCreated
Var KeyCreated
Var UninstallHash
!insertmacro BloodOwnership ""
!insertmacro BloodOwnership "un."

!macro BloodContext
    SetShellVarContext current
    SetRegView 64
    ${IfNot} ${RunningX64}
        MessageBox MB_OK|MB_ICONSTOP "需要 64 位元 Windows。" /SD IDOK
        SetErrorLevel 1
        Abort
    ${EndIf}
!macroend

Function .onInit
    !insertmacro BloodContext
    ; Never accept /D= as an install target.
    StrCpy $INSTDIR "${DEST}"
    StrCpy $ProbePath "$LOCALAPPDATA"
    Call CheckDirectory
    StrCmp $VerifiedDir 1 0 unsafe
    StrLen $0 $INSTDIR
    IntCmpU $0 200 check_chars check_chars unsafe
check_chars:
    IntOp $0 $0 - 1
    StrCpy $1 "$INSTDIR" 1 $0
    StrCmp $1 "%" unsafe
    StrCmp $0 0 done check_chars
unsafe:
    MessageBox MB_OK|MB_ICONSTOP "請使用本機固定磁碟上的標準短路徑安裝 Loki Blood。" /SD IDOK
    SetErrorLevel 1
    Abort
done:
FunctionEnd

!macro AddBloodFile Source Directory Name Hash
    ClearErrors
    SetOutPath "$INSTDIR${Directory}"
    IfErrors failed
    StrCpy $ProbePath "$INSTDIR${Directory}"
    Call CheckDirectory
    StrCmp $VerifiedDir 1 0 failed
    ClearErrors
    File "/oname=${Name}" "${Source}"
    IfErrors failed
    StrCpy $ProbePath "$INSTDIR${Directory}\${Name}"
    Call Digest
    StrCmp $FileDigest "${Hash}" 0 failed
!macroend

!macro RemoveBloodFile Source Directory Name Hash
    StrCpy $ProbePath "$INSTDIR${Directory}\${Name}"
    Call un.Digest
    ${If} $FileDigest == "${Hash}"
        ClearErrors
        Delete "$ProbePath"
        IfErrors busy
    ${EndIf}
!macroend

!macro RollbackBloodFile Source Directory Name Hash
    StrCpy $ProbePath "$INSTDIR${Directory}\${Name}"
    Call Digest
    ${If} $FileDigest == "${Hash}"
        Delete "$ProbePath"
    ${EndIf}
!macroend

!macro EmptyOnly Prefix Relative
    StrCpy $ProbePath "$INSTDIR${Relative}"
    Call ${Prefix}CheckDirectory
    ${If} $VerifiedDir == 1
        RMDir "$ProbePath"
    ${EndIf}
!macroend

!macro RemoveEmptyDirs Prefix
    SetOutPath "$TEMP"
    !insertmacro EmptyOnly "${Prefix}" "\themes\loki"
    !insertmacro EmptyOnly "${Prefix}" "\themes\classic"
    !insertmacro EmptyOnly "${Prefix}" "\themes"
    !insertmacro EmptyOnly "${Prefix}" "\assets\games"
    !insertmacro EmptyOnly "${Prefix}" "\assets"
    !insertmacro EmptyOnly "${Prefix}" "\tools\obs"
    !insertmacro EmptyOnly "${Prefix}" "\tools"
    !insertmacro EmptyOnly "${Prefix}" "\notices"
    !insertmacro EmptyOnly "${Prefix}" ""
!macroend

!macro RollbackPayload
    !insertmacro BloodFiles RollbackBloodFile
    ${If} $UninstallHash != ""
        StrCpy $ProbePath "$INSTDIR\${REMOVE_EXE}"
        Call Digest
        ${If} $FileDigest == $UninstallHash
            Delete "$ProbePath"
        ${EndIf}
    ${EndIf}
!macroend
!macro ClearRegistration
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "DisplayName"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "DisplayVersion"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "DisplayIcon"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "InstallLocation"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "UninstallString"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "NoModify"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "NoRepair"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "Package"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "UninstallerSHA256"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "MenuSHA256"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "DesktopSHA256"
    DeleteRegValue HKCU "${UNINSTALL_KEY}" "PetLogin"
    DeleteRegKey /ifempty HKCU "${UNINSTALL_KEY}"
!macroend

; Create the link in a private directory, then copy with fail-if-exists.
; An unrelated shortcut is never opened for writing or claimed.
!macro OfferLink Folder Value
    StrCpy $ProbePath "${Folder}"
    Call CheckDirectory
    ${If} $VerifiedDir == 1
        StrCpy $0 "$PLUGINSDIR\${LINK}"
        StrCpy $1 "${Folder}\${LINK}"
        System::Call 'kernel32::CopyFileW(w r0, w r1, i 1) i .r2'
        ${If} $2 == 1
            ClearErrors
            WriteRegStr HKCU "${UNINSTALL_KEY}" "${Value}" "$FileDigest"
            ${If} ${Errors}
                StrCpy $3 "$FileDigest"
                StrCpy $ProbePath "$1"
                Call Digest
                ${If} $FileDigest == $3
                    Delete "$ProbePath"
                ${EndIf}
            ${EndIf}
        ${Else}
            DetailPrint "已保留現有捷徑，或無法建立 $1。"
        ${EndIf}
    ${EndIf}
!macroend

Section "Loki Blood 本機測試版（含桌面與開始功能表捷徑）" SEC_MAIN
    SectionIn RO
    StrCpy $INSTDIR "${DEST}"
    SetOverwrite off
    CreateDirectory "$LOCALAPPDATA\Programs"
    StrCpy $ProbePath "$LOCALAPPDATA\Programs"
    Call CheckDirectory
    StrCmp $VerifiedDir 1 0 failed
    ; Refuse any occupied directory or existing uninstall key. This package
    ; never invokes an older, foreign or stable uninstaller.
    StrCpy $0 "$INSTDIR"
    System::Call 'kernel32::CreateDirectoryW(w r0, p 0) i .r1'
    StrCmp $1 1 0 occupied
    StrCpy $RootCreated 1
    StrCpy $ProbePath "$INSTDIR"
    Call CheckDirectory
    StrCmp $VerifiedDir 1 0 failed
    System::Call 'advapi32::RegCreateKeyExW(p 0x80000001, w "${UNINSTALL_KEY}", i 0, p 0, i 0, i 0x103, p 0, *p .r0, *i .r1) i .r2'
    StrCmp $2 0 0 failed
    System::Call 'advapi32::RegCloseKey(p r0)'
    StrCmp $1 1 0 occupied
    StrCpy $KeyCreated 1
    !insertmacro BloodFiles AddBloodFile
    SetOutPath "$INSTDIR"
    ClearErrors
    WriteUninstaller "$INSTDIR\${REMOVE_EXE}"
    IfErrors failed
    StrCpy $ProbePath "$INSTDIR\${REMOVE_EXE}"
    Call Digest
    StrCmp $FileDigest "" failed
    StrCpy $UninstallHash "$FileDigest"
    ClearErrors
    WriteRegStr HKCU "${UNINSTALL_KEY}" "Package" "${BLOOD_PACKAGE}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallerSHA256" "$UninstallHash"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\${REMOVE_EXE}"'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" '"$INSTDIR\Loki-Blood.exe",0'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${BLOOD_VERSION}"
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Loki Blood (x64 本機測試版)"
    IfErrors failed

    ; Running from either shortcut gives relative profiles/blood its own
    ; writable home, entirely outside the package. Never remove this folder.
    CreateDirectory "$LOCALAPPDATA\Loki Blood"
    StrCpy $ProbePath "$LOCALAPPDATA\Loki Blood"
    Call CheckDirectory
    StrCmp $VerifiedDir 1 0 failed
    SetOutPath "$LOCALAPPDATA\Loki Blood"
    InitPluginsDir
    ClearErrors
    CreateShortCut "$PLUGINSDIR\${LINK}" "$INSTDIR\Loki-Blood.exe" "" "$INSTDIR\Loki-Blood.exe" 0
    IfErrors failed
    StrCpy $ProbePath "$PLUGINSDIR\${LINK}"
    Call Digest
    StrCmp $FileDigest "" failed
    !insertmacro OfferLink "$SMPROGRAMS" "MenuSHA256"
    !insertmacro OfferLink "$DESKTOP" "DesktopSHA256"
    Goto installed
occupied:
    MessageBox MB_OK|MB_ICONSTOP "安裝目錄或登錄項目已存在。請先解除安裝舊的 Loki Blood，並保留剩餘檔案。" /SD IDOK
    Goto rollback
failed:
    MessageBox MB_OK|MB_ICONSTOP "無法安全完成安裝，請確認檔案完整性與資料夾權限。" /SD IDOK
rollback:
    ${If} $KeyCreated == 1
        !insertmacro RollbackPayload
        !insertmacro ClearRegistration
    ${EndIf}
    ${If} $RootCreated == 1
        !insertmacro RemoveEmptyDirs ""
    ${EndIf}
    SetErrorLevel 1
    Abort
installed:
SectionEnd

Section /o "登入 Windows 時只啟動桌面寵物（--pet）" SEC_PET
    Call PetLogin
    ${If} $RunChanged != 1
        DetailPrint "已保留目前的登入設定。"
        MessageBox MB_OK|MB_ICONINFORMATION "已有登入項目，或 Windows 無法安全更新設定。已保留原有設定。" /SD IDOK
    ${EndIf}
SectionEnd

Function un.onInit
    !insertmacro BloodContext
    Call un.CheckInstall
FunctionEnd

Function un.CheckInstall
    StrCmpS $INSTDIR "${DEST}" 0 foreign
    StrCpy $ProbePath "$INSTDIR"
    Call un.CheckDirectory
    StrCmp $VerifiedDir 1 0 foreign
    ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
    StrCmpS $0 "$INSTDIR" 0 foreign
    ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "Package"
    StrCmpS $0 "${BLOOD_PACKAGE}" 0 foreign
    ReadRegStr $UninstallHash HKCU "${UNINSTALL_KEY}" "UninstallerSHA256"
    StrCmp $UninstallHash "" foreign
    StrCpy $ProbePath "$INSTDIR\${REMOVE_EXE}"
    Call un.Digest
    StrCmp $FileDigest $UninstallHash 0 foreign
    Return
foreign:
    MessageBox MB_OK|MB_ICONSTOP "安裝位置或版本記錄不符。為保護其他安裝與個人資料，已停止解除安裝。" /SD IDOK
    SetErrorLevel 1
    Abort
FunctionEnd

!macro ReleaseLink Folder Value
    ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "${Value}"
    ${If} $0 != ""
        StrCpy $ProbePath "${Folder}"
        Call un.CheckDirectory
        ${If} $VerifiedDir == 1
            StrCpy $ProbePath "${Folder}\${LINK}"
            Call un.Digest
            ${If} $FileDigest == $0
                Delete "$ProbePath"
            ${EndIf}
        ${EndIf}
    ${EndIf}
!macroend

Section "Uninstall"
    ; Repeat ownership checks after the confirmation page.
    Call un.CheckInstall
    StrCpy $ProbePath "$INSTDIR\Loki-Blood.exe"
    IfFileExists "$ProbePath" 0 remove
    Call un.Digest
    StrCmp $FileDigest "${IMAGE_HASH}" 0 busy
remove:
    !insertmacro BloodFiles RemoveBloodFile
    !insertmacro ReleaseLink "$SMPROGRAMS" "MenuSHA256"
    !insertmacro ReleaseLink "$DESKTOP" "DesktopSHA256"
    ReadRegDWORD $0 HKCU "${UNINSTALL_KEY}" "PetLogin"
    ${If} $0 == 1
        Call un.PetLogin
    ${EndIf}
    StrCpy $ProbePath "$INSTDIR\${REMOVE_EXE}"
    Call un.Digest
    StrCmp $FileDigest $UninstallHash 0 busy
    ClearErrors
    Delete "$ProbePath"
    IfErrors busy
    !insertmacro ClearRegistration
    !insertmacro RemoveEmptyDirs "un."
    DetailPrint "個人資料和使用者修改過的檔案已保留。"
    Goto done
busy:
    MessageBox MB_OK|MB_ICONSTOP "程式仍在使用中或已變更。請關閉 Loki Blood，核對安裝位置後再試。" /SD IDOK
    SetErrorLevel 1
    Abort
done:
SectionEnd
