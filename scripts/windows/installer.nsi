; Per-machine setup. The running app updates itself with `setup.exe /S /UPDATE`:
; close the old process, replace the files, start the new one in the tray.
; An existing install (the Tauri builds wrote this key) is replaced in place.

!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include x64.nsh

!ifndef VER
  !define VER "0.0.0"
!endif
!ifndef STAGE
  !error "STAGE is the folder with clockmanage.exe, cm-guard.exe and resources\android"
!endif
!ifndef OUT
  !error "OUT is the installer path"
!endif

!define APP "ClockManage"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"

Name "${APP} ${VER}"
OutFile "${OUT}"
InstallDir "$PROGRAMFILES64\${APP}"
RequestExecutionLevel admin
Unicode True
SetCompressor lzma

VIProductVersion "${VER}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "CompanyName" "NikGob"
VIAddVersionKey "FileDescription" "${APP} setup"
VIAddVersionKey "FileVersion" "${VER}"
VIAddVersionKey "LegalCopyright" "NikGob"

!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"

Var UpdateMode

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "ClockManage needs 64-bit Windows."
    Abort
  ${EndIf}
  StrCpy $UpdateMode 0
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
  ; The 0.6 installer stored the path in quotes. A quoted $INSTDIR would create a new folder.
  ReadRegStr $R2 HKLM "${UNINSTKEY}" "InstallLocation"
  StrCpy $R1 $R2 1
  ${If} $R1 == '"'
    StrLen $R3 $R2
    IntOp $R3 $R3 - 2
    StrCpy $R2 $R2 $R3 1
  ${EndIf}
  ${If} $R2 != ""
    StrCpy $INSTDIR $R2
  ${EndIf}
FunctionEnd

Section "Install"
  nsExec::Exec 'taskkill /F /T /IM clockmanage.exe'
  Pop $0
  nsExec::Exec 'taskkill /F /IM cm-guard.exe'
  Pop $0
  Sleep 800

  ; Paths are relative to the stage folder: package-windows.ps1 runs makensis /NOCD from there.
  ; A ${STAGE}/... path is a File option, not a folder, so the compiler finds nothing.
  SetOutPath $INSTDIR
  File "clockmanage.exe"
  File "cm-guard.exe"
  SetOutPath "$INSTDIR\resources\android"
  File "resources\android\ClockManage-android.apk"
  File "resources\android\apk.json"

  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\clockmanage.exe"

  WriteRegStr HKLM "${UNINSTKEY}" "DisplayName" "${APP}"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayVersion" "${VER}"
  WriteRegStr HKLM "${UNINSTKEY}" "Publisher" "NikGob"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\clockmanage.exe"
  WriteRegStr HKLM "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoRepair" 1

  ${If} $UpdateMode = 1
    Exec '"$INSTDIR\clockmanage.exe" --background'
  ${EndIf}
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /F /T /IM clockmanage.exe'
  Pop $0
  nsExec::Exec 'taskkill /F /IM cm-guard.exe'
  Pop $0
  Sleep 800
  nsExec::Exec '"$INSTDIR\clockmanage.exe" --cleanup'
  Pop $0

  Delete "$INSTDIR\clockmanage.exe"
  Delete "$INSTDIR\cm-guard.exe"
  Delete "$INSTDIR\resources\android\ClockManage-android.apk"
  Delete "$INSTDIR\resources\android\apk.json"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR\resources\android"
  RMDir "$INSTDIR\resources"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"
  DeleteRegKey HKLM "${UNINSTKEY}"
SectionEnd
