; D-3: Pixtorium's Windows installer, for the current user (no
; administrator). Built by scripts/package.py windows ARCH, which passes
; VERSION, ARCH (x64 or arm64), STAGE (the files), OUT and ICON.
Unicode true
!include "MUI2.nsh"

Name "Pixtorium"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Pixtorium"
InstallDirRegKey HKCU "Software\Pixtorium" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Pixtorium ${VERSION} (${ARCH}), open beta"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Pixtorium"
VIAddVersionKey "FileDescription" "Pixtorium installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "© 2026 Igor Plotnikov"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\pixtorium.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start Pixtorium"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${STAGE}\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\Pixtorium"

Section "Pixtorium" SecMain
  SectionIn RO
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File /r "${STAGE}\*.*"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Pixtorium" "InstallDir" "$INSTDIR"
  CreateShortCut "$SMPROGRAMS\Pixtorium.lnk" "$INSTDIR\pixtorium.exe"
  ; Settings › Apps lists it, with its uninstaller.
  WriteRegStr HKCU "${UNINST}" "DisplayName" "Pixtorium"
  WriteRegStr HKCU "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST}" "Publisher" "Igor Plotnikov"
  WriteRegStr HKCU "${UNINST}" "URLInfoAbout" "https://pixtorium.com"
  WriteRegStr HKCU "${UNINST}" "DisplayIcon" "$INSTDIR\pixtorium.exe"
  WriteRegStr HKCU "${UNINST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNINST}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST}" "NoRepair" 1
SectionEnd

Section /o "Desktop shortcut" SecDesktop
  SetShellVarContext current
  CreateShortCut "$DESKTOP\Pixtorium.lnk" "$INSTDIR\pixtorium.exe"
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  Delete "$SMPROGRAMS\Pixtorium.lnk"
  Delete "$DESKTOP\Pixtorium.lnk"
  ; Only what was installed; settings and downloaded models are kept.
  RMDir /r "$INSTDIR\llama"
  RMDir /r "$INSTDIR\licenses"
  Delete "$INSTDIR\pixtorium.exe"
  Delete "$INSTDIR\pixtorium-mcp.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINST}"
  DeleteRegKey HKCU "Software\Pixtorium"
SectionEnd
