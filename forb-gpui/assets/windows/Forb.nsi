; Installs Forb for one player, without asking for an admin.
; scripts/make-windows.ps1 calls this with VERSION, NUMBERS, PROGRAM and OUT.

Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!define LISTED "Software\Microsoft\Windows\CurrentVersion\Uninstall\Forb"
!define CLASSES "Software\Classes"

Name "Forb"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Forb"
InstallDirRegKey HKCU "${LISTED}" "InstallLocation"
VIProductVersion "${NUMBERS}.0"
VIAddVersionKey "ProductName" "Forb"
VIAddVersionKey "FileDescription" "Forb"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Forbidden-A"

!define MUI_ICON "Forb.ico"
!define MUI_UNICON "Forb.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\forb.exe"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "German"
!insertmacro MUI_LANGUAGE "Arabic"

LangString RUNS ${LANG_ENGLISH} "Quit Forb to continue"
LangString RUNS ${LANG_GERMAN} "Zum Fortfahren Forb beenden"
LangString RUNS ${LANG_ARABIC} "يجب إنهاء Forb للمتابعة"
LangString MODPACK ${LANG_ENGLISH} "Modrinth modpack"
LangString MODPACK ${LANG_GERMAN} "Modrinth-Modpack"
LangString MODPACK ${LANG_ARABIC} "مودباك Modrinth"
LangString SHORTCUT ${LANG_ENGLISH} "Forb instance"
LangString SHORTCUT ${LANG_GERMAN} "Forb-Instanz"
LangString SHORTCUT ${LANG_ARABIC} "نسخة Forb"

; Windows doesn't let anyone write to a program that runs.
!macro WaitForForb
    ${While} ${FileExists} "$INSTDIR\forb.exe"
        ClearErrors
        FileOpen $0 "$INSTDIR\forb.exe" a
        ${IfNot} ${Errors}
            FileClose $0
            ${ExitWhile}
        ${EndIf}
        ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "$(RUNS)" /SD IDCANCEL IDCANCEL`
            Abort
        ${EndIf}
    ${EndWhile}
!macroend

; Offers Forb for files that end in EXTENSION, and takes them if no other app has them.
!macro Open EXTENSION TYPE NAME ICON
    WriteRegStr HKCU "${CLASSES}\${TYPE}" "" "${NAME}"
    WriteRegStr HKCU "${CLASSES}\${TYPE}\DefaultIcon" "" "$INSTDIR\forb.exe,${ICON}"
    WriteRegStr HKCU "${CLASSES}\${TYPE}\shell\open\command" "" '"$INSTDIR\forb.exe" "%1"'
    WriteRegStr HKCU "${CLASSES}\${EXTENSION}\OpenWithProgids" "${TYPE}" ""
    ReadRegStr $0 HKCU "${CLASSES}\${EXTENSION}" ""
    ${If} $0 == ""
        WriteRegStr HKCU "${CLASSES}\${EXTENSION}" "" "${TYPE}"
    ${EndIf}
!macroend

!macro DontOpen EXTENSION TYPE
    DeleteRegKey HKCU "${CLASSES}\${TYPE}"
    DeleteRegValue HKCU "${CLASSES}\${EXTENSION}\OpenWithProgids" "${TYPE}"
    ReadRegStr $0 HKCU "${CLASSES}\${EXTENSION}" ""
    ${If} $0 == "${TYPE}"
        DeleteRegValue HKCU "${CLASSES}\${EXTENSION}" ""
    ${EndIf}
!macroend

; Explorer shows the new icons right away.
!macro FilesChanged
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

Section
    !insertmacro WaitForForb
    SetOutPath "$INSTDIR"
    File "/oname=forb.exe" "${PROGRAM}"
    WriteUninstaller "$INSTDIR\uninstall.exe"
    CreateShortcut "$SMPROGRAMS\Forb.lnk" "$INSTDIR\forb.exe"

    !insertmacro Open ".forbplay" "Forb.Play" "$(SHORTCUT)" 0
    !insertmacro Open ".mrpack" "Forb.Modpack" "$(MODPACK)" 1
    !insertmacro FilesChanged

    ; Forb changes DisplayVersion when it updates itself.
    WriteRegStr HKCU "${LISTED}" "DisplayName" "Forb"
    WriteRegStr HKCU "${LISTED}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${LISTED}" "DisplayIcon" "$INSTDIR\forb.exe"
    WriteRegStr HKCU "${LISTED}" "Publisher" "Forbidden-A"
    WriteRegStr HKCU "${LISTED}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${LISTED}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "${LISTED}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
    WriteRegDWORD HKCU "${LISTED}" "NoModify" 1
    WriteRegDWORD HKCU "${LISTED}" "NoRepair" 1
    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    IntFmt $0 "0x%08X" $0
    WriteRegDWORD HKCU "${LISTED}" "EstimatedSize" "$0"
SectionEnd

; Instances, worlds and settings stay where they are.
Section "Uninstall"
    !insertmacro WaitForForb
    Delete "$INSTDIR\forb.exe"
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
    Delete "$SMPROGRAMS\Forb.lnk"
    !insertmacro DontOpen ".forbplay" "Forb.Play"
    !insertmacro DontOpen ".mrpack" "Forb.Modpack"
    !insertmacro FilesChanged
    DeleteRegKey HKCU "${LISTED}"
SectionEnd
