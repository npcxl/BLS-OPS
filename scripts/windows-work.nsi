Unicode true
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "MUI2.nsh"
!include "x64.nsh"
Name "Airlock"
OutFile "${OUTPUT}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 32
!define APP "bls-ops-windows.exe"
!define REG "Software\Microsoft\Windows\CurrentVersion\Uninstall\BLS-OPS-Windows-Work"
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Airlock"
VIAddVersionKey "CompanyName" "Airlock contributors"
VIAddVersionKey "FileDescription" "Airlock Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright (c) 2026 Airlock contributors"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

Var ParentPID
Var Backup
Var Lock
Function .onInit
    ${IfNot} ${RunningX64}
        Abort
    ${EndIf}
    System::Call 'kernel32::CreateMutexW(p 0, i 0, w "Local\BLSOPS.Work.Install") p.r0 ?e'
    Pop $1
    StrCpy $Lock $0
    StrCmp $1 183 0 +2
    Abort
    ; A fixed, per-user installation, independent of the Tauri installation.
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\BLS-OPS Work"
!ifdef TEST_INSTALL_DIR
    StrCpy $INSTDIR "${TEST_INSTALL_DIR}"
!endif
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/WORKPID=" $ParentPID
    IfErrors 0 +2
    StrCpy $ParentPID ""
    StrCmp $ParentPID "" done
    StrCpy $2 $ParentPID
    System::Call 'kernel32::OpenProcess(i 0x100000, i 0, i r2) p.r0'
    StrCmp $0 0 done
    System::Call 'kernel32::WaitForSingleObject(p r0,i 60000) i.r1'
    System::Call 'kernel32::CloseHandle(p r0)'
    StrCmp $1 0 done
    Abort
done:
FunctionEnd

Section "Airlock"
    SetShellVarContext current
    SetOutPath "$INSTDIR"
    StrCpy $Backup ""
    ; Recover from interruption between renaming the two files.
    IfFileExists "$INSTDIR\${APP}" stage
    IfFileExists "$INSTDIR\work.previous" 0 stage
    Rename "$INSTDIR\work.previous" "$INSTDIR\${APP}"
stage:
    Delete "$INSTDIR\.work-ready"
    Delete "$INSTDIR\work.pending"
    ClearErrors
    File /oname=work.pending "${INPUT}"
    IfErrors failed
    IfFileExists "$INSTDIR\${APP}" 0 switch
    ; Do not terminate a running client or replace a locked executable.
    ClearErrors
    FileOpen $3 "$INSTDIR\${APP}" a
    IfErrors locked
    FileClose $3
    Delete "$INSTDIR\work.previous"
    ClearErrors
    Rename "$INSTDIR\${APP}" "$INSTDIR\work.previous"
    IfErrors locked
    StrCpy $Backup "yes"
switch:
    ClearErrors
    Rename "$INSTDIR\work.pending" "$INSTDIR\${APP}"
    IfErrors restore
    StrCmp $ParentPID "" commit
    ClearErrors
    Exec '"$INSTDIR\${APP}" --work-update-probe'
    IfErrors rollback
    StrCpy $4 0
wait:
    Sleep 250
    IfFileExists "$INSTDIR\.work-ready" commit
    IntOp $4 $4 + 1
!ifdef TEST_WAIT
    IntCmp $4 ${TEST_WAIT} rollback wait rollback
!else
    IntCmp $4 180 rollback wait rollback
!endif
rollback:
    ; Never kill an unresponsive process. Keep its backup for recovery.
    ClearErrors
    Delete "$INSTDIR\${APP}"
    IfErrors failed
restore:
    StrCmp $Backup "yes" 0 failed
    ClearErrors
    Rename "$INSTDIR\work.previous" "$INSTDIR\${APP}"
    IfErrors failed
    StrCmp $ParentPID "" failed
    Exec '"$INSTDIR\${APP}" --work-rollback'
    Goto failed
locked:
    MessageBox MB_OK|MB_ICONEXCLAMATION "请先从托盘退出 Airlock，再重新安装。$\r$\nQuit Airlock from the tray and retry." /SD IDOK
failed:
    Delete "$INSTDIR\work.pending"
    SetErrorLevel 1
    Abort
commit:
    Delete "$INSTDIR\.work-ready"
    Delete "$INSTDIR\work.previous"
!ifndef TEST_INSTALL_DIR
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    ClearErrors
    CreateShortcut "$SMPROGRAMS\Airlock.lnk" "$INSTDIR\${APP}"
    IfErrors +2
    Delete "$SMPROGRAMS\BLS-OPS Work.lnk"
    WriteRegStr HKCU "${REG}" "DisplayName" "Airlock"
    WriteRegStr HKCU "${REG}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${REG}" "DisplayIcon" "$INSTDIR\${APP}"
    WriteRegStr HKCU "${REG}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
!endif
    StrCmp $ParentPID "" 0 finish
    IfSilent finish
    Exec '"$INSTDIR\${APP}"'
finish:
SectionEnd

Section "Uninstall"
    SetShellVarContext current
    ClearErrors
    Delete "$INSTDIR\${APP}"
    IfErrors 0 +3
    MessageBox MB_OK "请先退出 Airlock。 / Quit Airlock first." /SD IDOK
    Abort
    Delete "$INSTDIR\work.previous"
    Delete "$INSTDIR\work.pending"
    Delete "$INSTDIR\.work-ready"
    Delete "$INSTDIR\Uninstall.exe"
    Delete "$SMPROGRAMS\BLS-OPS Work.lnk"
    Delete "$SMPROGRAMS\Airlock.lnk"
    DeleteRegKey HKCU "${REG}"
    RMDir "$INSTDIR"
SectionEnd
