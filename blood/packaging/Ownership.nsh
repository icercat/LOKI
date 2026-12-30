; All paths passed to these functions are fixed by the installer. A failed
; check is never permission to replace a file or remove a registry value.
Var ProbePath
Var VerifiedDir
Var FileDigest
Var RunChanged

!macro BloodOwnership Prefix
Function ${Prefix}CheckDirectory
    System::Store S
    StrCpy $VerifiedDir 0
    StrCpy $9 "$ProbePath"
    StrCpy $1 "$9" 2 1
    StrCmp $1 ":\" 0 done
    StrCpy $1 "$9" 3
    System::Call 'kernel32::GetDriveTypeW(w r1) i .r0'
    StrCmp $0 3 0 done
    System::Call 'kernel32::GetFileAttributesW(w r9) i .r0'
    IntOp $0 $0 & 0x410
    StrCmp $0 16 0 done
    System::Call 'kernel32::CreateFileW(w r9, i 0, i 7, p 0, i 3, i 0x02000000, p 0) p .r0'
    StrCmp $0 -1 done
    System::Call 'kernel32::GetFinalPathNameByHandleW(p r0, w .r1, i ${NSIS_MAX_STRLEN}, i 0) i .r2'
    System::Call 'kernel32::CloseHandle(p r0)'
    StrCmp $2 0 done
    StrCmp $1 "\\?\$ProbePath" 0 done
    StrCpy $VerifiedDir 1
done:
    System::Store L
FunctionEnd

; Hash the exact, regular file through a read-only mapping. Check its final
; DOS path too, so a junction substituted after setup cannot redirect cleanup.
Function ${Prefix}Digest
    System::Store S
    StrCpy $FileDigest ""
    StrCpy $9 "$ProbePath"
    System::Call 'kernel32::GetFileAttributesW(w r9) i .r1'
    IntOp $1 $1 & 0x410
    StrCmp $1 0 0 done
    System::Call 'kernel32::CreateFileW(w r9, i 0x80000000, i 1, p 0, i 3, i 0, p 0) p .r0'
    StrCmp $0 -1 done
    System::Call 'kernel32::GetFinalPathNameByHandleW(p r0, w .r1, i ${NSIS_MAX_STRLEN}, i 0) i .r2'
    StrCmp $2 0 close_file
    StrCmp $1 "\\?\$ProbePath" 0 close_file
    System::Call 'kernel32::GetFileSize(p r0, *i .r1) i .r2'
    StrCmp $1 0 0 close_file
    StrCmp $2 0 close_file
    IntCmpU $2 536870912 size_ok size_ok close_file
size_ok:
    System::Call 'kernel32::CreateFileMappingW(p r0, p 0, i 2, i 0, i 0, p 0) p .r3'
    StrCmp $3 0 close_file
    System::Call 'kernel32::MapViewOfFile(p r3, i 4, i 0, i 0, p 0) p .r4'
    StrCmp $4 0 close_map
    System::Alloc 32
    Pop $5
    StrCmp $5 0 unmap
    System::Call 'crypt32::CryptHashCertificate2(w "SHA256", i 0, p 0, p r4, i r2, p r5, *i 32) i .r6'
    StrCmp $6 1 0 free
    System::Call 'crypt32::CryptBinaryToStringW(p r5, i 32, i 0x4000000c, w .r7, *i ${NSIS_MAX_STRLEN}) i .r6'
    StrCmp $6 1 0 free
    StrLen $6 $7
    StrCmp $6 64 0 free
    StrCpy $FileDigest $7
free:
    System::Free $5
unmap:
    System::Call 'kernel32::UnmapViewOfFile(p r4)'
close_map:
    System::Call 'kernel32::CloseHandle(p r3)'
close_file:
    System::Call 'kernel32::CloseHandle(p r0)'
done:
    System::Store L
FunctionEnd

; Match platform/login/run_entry.c. Only an explicit optional component
; may create the exact quoted --pet entry. Never replace an existing value,
; including an empty REG_SZ or a value owned by another Blood executable.
; On removal require both our receipt and an exact REG_SZ (including size).
Function ${Prefix}PetLogin
    System::Store S
    StrCpy $RunChanged 0
    StrCpy $9 '"$INSTDIR\Loki-Blood.exe" --pet'
    StrLen $8 $9
    IntCmpU $8 260 valid_length valid_length done
valid_length:
    IntOp $8 $8 + 1
    IntOp $8 $8 * 2
    System::Call 'ktmw32::CreateTransaction(p 0, p 0, i 0, i 0, i 0, i 0, p 0) p .r0'
    StrCmp $0 -1 done
    StrCmp $0 0 done
    StrCpy $1 0
    StrCpy $7 0
    ; KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY.
    System::Call 'advapi32::RegOpenKeyTransactedW(p 0x80000001, w "${UNINSTALL_KEY}", i 0, i 0x103, *p .r7, p r0, p 0) i .r2'
    StrCmp $2 0 0 rollback
    !if "${Prefix}" == ""
        System::Call 'advapi32::RegCreateKeyTransactedW(p 0x80000001, w "${RUN_KEY}", i 0, p 0, i 0, i 0x103, p 0, *p .r1, p 0, p r0, p 0) i .r2'
    !else
        System::Call 'advapi32::RegOpenKeyTransactedW(p 0x80000001, w "${RUN_KEY}", i 0, i 0x103, *p .r1, p r0, p 0) i .r2'
    !endif
    StrCmp $2 0 0 rollback
    System::Call 'advapi32::RegQueryValueExW(p r1, w "Loki Blood", p 0, *i .r3, p 0, *i .r4) i .r2'
    !if "${Prefix}" == ""
        StrCmp $2 2 0 rollback
        System::Call 'advapi32::RegSetValueExW(p r1, w "Loki Blood", i 0, i 1, w r9, i r8) i .r2'
        StrCmp $2 0 0 rollback
        System::Call 'advapi32::RegSetValueExW(p r7, w "PetLogin", i 0, i 4, *i 1, i 4) i .r2'
    !else
        StrCmp $2 0 0 rollback
        StrCmp $3 1 0 rollback
        StrCmp $4 $8 0 rollback
        System::Call 'advapi32::RegQueryValueExW(p r1, w "Loki Blood", p 0, *i .r3, w .r5, *i r4r4) i .r2'
        StrCmp $2 0 0 rollback
        StrCmp $3 1 0 rollback
        StrCmp $4 $8 0 rollback
        StrCmpS $5 $9 0 rollback
        System::Call 'advapi32::RegDeleteValueW(p r1, w "Loki Blood") i .r2'
    !endif
    StrCmp $2 0 0 rollback
    System::Call 'ktmw32::CommitTransaction(p r0) i .r2'
    StrCmp $2 1 0 rollback
    StrCpy $RunChanged 1
    Goto cleanup
rollback:
    System::Call 'ktmw32::RollbackTransaction(p r0)'
cleanup:
    StrCmp $1 0 +2
    System::Call 'advapi32::RegCloseKey(p r1)'
    StrCmp $7 0 +2
    System::Call 'advapi32::RegCloseKey(p r7)'
    System::Call 'kernel32::CloseHandle(p r0)'
done:
    System::Store L
FunctionEnd
!macroend
