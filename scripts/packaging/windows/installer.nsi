; Installs Pitaya for one user, without a question. `windows.sh` calls it, and `bundle-windows.sh` for
; an app to try, with other names.
;   /S       shows nothing
;   /REOPEN  starts the app at the end, the old one when the new one could not take its place
Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include LogicLib.nsh
!include FileFunc.nsh
!include MUI2.nsh
!include Win\COM.nsh
!include Win\Propkey.nsh

!ifndef NAME
	!define NAME "Pitaya"
	!define ID app.pitaya.desktop
	!define SCHEME pitaya
!endif
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${ID}"
!define PROTOCOL "Software\Classes\${SCHEME}"
!define MARKDOWN "${ID}.markdown"
!define CAPABILITIES "Software\${ID}\Capabilities"
!define PROGRAM "$INSTDIR\pitaya.exe"
!define SHORTCUT "$SMPROGRAMS\${NAME}.lnk"

Name "${NAME}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${NAME}"
InstallDirRegKey HKCU "${UNINSTALL}" InstallLocation
VIProductVersion "${NUMBERS}.0"
VIAddVersionKey ProductName "${NAME}"
VIAddVersionKey FileDescription "${NAME} Setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "Pitaya contributors"
!ifdef SIGN
	!finalize '${SIGN} "%1"' = 0
	!uninstfinalize '${SIGN} "%1"' = 0
!endif

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_FINISHPAGE_RUN "${PROGRAM}"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE English

; Windows lets no one write into a program that runs. An app that is ending can still be saving.
!macro WaitForTheApp
	StrCpy $1 0
	${DoWhile} ${FileExists} "${PROGRAM}"
		ClearErrors
		FileOpen $0 "${PROGRAM}" a
		${IfNot} ${Errors}
			FileClose $0
			${ExitDo}
		${EndIf}
		IntOp $1 $1 + 1
		${If} ${Silent}
			${If} $1 > 300
				SetErrorLevel 1
				Abort
			${EndIf}
		${ElseIf} $1 > 10
			MessageBox MB_RETRYCANCEL "${NAME} is open. Quit it to go on." IDRETRY +2
			Abort
		${EndIf}
		Sleep 200
	${Loop}
!macroend

; Explorer keeps what it knows about file types until it is told.
!macro TellAboutFiles
	System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

Function Reopen
	${GetParameters} $0
	ClearErrors
	${GetOptions} $0 "/REOPEN" $1
	${IfNot} ${Errors}
		Exec '"${PROGRAM}"'
	${EndIf}
FunctionEnd

Function .onInstSuccess
	Call Reopen
FunctionEnd

Function .onInstFailed
	Call Reopen
FunctionEnd

; Notifications and the taskbar know the app by the same name that it gives itself.
Function NameShortcut
	!insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
	${If} $0 P<> 0
		${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
		${If} $1 P<> 0
			${IPersistFile::Load} $1 '("${SHORTCUT}",${STGM_READWRITE})'
			${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r2)'
			${If} $2 P<> 0
				System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r3'
				System::Call '*(&i2 ${VT_LPWSTR},&i6 0,w "${ID}",p 0,p 0)p.r4'
				${IPropertyStore::SetValue} $2 '($3,$4)'
				${IPropertyStore::Commit} $2 ""
				System::Free $3
				System::Free $4
				${IUnknown::Release} $2 ""
			${EndIf}
			${IPersistFile::Save} $1 '("${SHORTCUT}",1)'
			${IUnknown::Release} $1 ""
		${EndIf}
		${IUnknown::Release} $0 ""
	${EndIf}
FunctionEnd

Section
	!insertmacro WaitForTheApp
	SetOutPath $INSTDIR
	ClearErrors
	File "${CONTENT}\msvcp140.dll"
	File "${CONTENT}\vcruntime140.dll"
	File "${CONTENT}\vcruntime140_1.dll"
	!if /FileExists "${CONTENT}\Licenses.txt"
		File "${CONTENT}\Licenses.txt"
	!endif
	; The old app stays complete until the new one is.
	File "/oname=pitaya.exe.new" "${CONTENT}\pitaya.exe"
	${If} ${Errors}
		SetErrorLevel 1
		Abort
	${EndIf}
	Delete "${PROGRAM}"
	Rename "${PROGRAM}.new" "${PROGRAM}"
	${If} ${Errors}
		SetErrorLevel 1
		Abort
	${EndIf}
	WriteUninstaller "$INSTDIR\Uninstall.exe"

	CreateShortcut "${SHORTCUT}" "${PROGRAM}"
	Call NameShortcut
	WriteRegStr HKCU "${PROTOCOL}" "" "URL:${NAME}"
	WriteRegStr HKCU "${PROTOCOL}" "URL Protocol" ""
	WriteRegStr HKCU "${PROTOCOL}\DefaultIcon" "" '"${PROGRAM}",0'
	WriteRegStr HKCU "${PROTOCOL}\shell\open\command" "" '"${PROGRAM}" --link "%1"'

	; The app stands among those that open Markdown, and the user chooses the default.
	WriteRegStr HKCU "Software\Classes\${MARKDOWN}" "" "Markdown"
	WriteRegStr HKCU "Software\Classes\${MARKDOWN}\DefaultIcon" "" '"${PROGRAM}",0'
	WriteRegStr HKCU "Software\Classes\${MARKDOWN}\shell\open\command" "" '"${PROGRAM}" "%1"'
	WriteRegStr HKCU "Software\Classes\.md\OpenWithProgids" "${MARKDOWN}" ""
	WriteRegStr HKCU "Software\Classes\.markdown\OpenWithProgids" "${MARKDOWN}" ""
	WriteRegStr HKCU "${CAPABILITIES}" ApplicationName "${NAME}"
	WriteRegStr HKCU "${CAPABILITIES}" ApplicationDescription "Local-first Markdown notes"
	WriteRegStr HKCU "${CAPABILITIES}\FileAssociations" ".md" "${MARKDOWN}"
	WriteRegStr HKCU "${CAPABILITIES}\FileAssociations" ".markdown" "${MARKDOWN}"
	WriteRegStr HKCU "Software\RegisteredApplications" "${ID}" "${CAPABILITIES}"
	!insertmacro TellAboutFiles

	WriteRegStr HKCU "${UNINSTALL}" DisplayName "${NAME}"
	WriteRegStr HKCU "${UNINSTALL}" DisplayVersion "${VERSION}"
	WriteRegStr HKCU "${UNINSTALL}" DisplayIcon '"${PROGRAM}",0'
	WriteRegStr HKCU "${UNINSTALL}" Publisher "Pitaya contributors"
	WriteRegStr HKCU "${UNINSTALL}" InstallLocation $INSTDIR
	WriteRegStr HKCU "${UNINSTALL}" UninstallString '"$INSTDIR\Uninstall.exe"'
	WriteRegStr HKCU "${UNINSTALL}" QuietUninstallString '"$INSTDIR\Uninstall.exe" /S'
	WriteRegDWORD HKCU "${UNINSTALL}" NoModify 1
	WriteRegDWORD HKCU "${UNINSTALL}" NoRepair 1
	${GetSize} $INSTDIR "/S=0K" $0 $1 $2
	WriteRegDWORD HKCU "${UNINSTALL}" EstimatedSize $0
SectionEnd

; Vaults and the settings of the app stay.
Section Uninstall
	!insertmacro WaitForTheApp
	Delete "${PROGRAM}"
	Delete "${PROGRAM}.new"
	Delete "$INSTDIR\.pitaya.exe.*.update"
	Delete "$INSTDIR\msvcp140.dll"
	Delete "$INSTDIR\vcruntime140.dll"
	Delete "$INSTDIR\vcruntime140_1.dll"
	Delete "$INSTDIR\Licenses.txt"
	Delete "$INSTDIR\Uninstall.exe"
	RMDir $INSTDIR
	Delete "${SHORTCUT}"
	DeleteRegKey HKCU "${PROTOCOL}"
	DeleteRegKey HKCU "Software\Classes\${MARKDOWN}"
	DeleteRegValue HKCU "Software\Classes\.md\OpenWithProgids" "${MARKDOWN}"
	DeleteRegValue HKCU "Software\Classes\.markdown\OpenWithProgids" "${MARKDOWN}"
	DeleteRegValue HKCU "Software\RegisteredApplications" "${ID}"
	DeleteRegKey HKCU "Software\${ID}"
	!insertmacro TellAboutFiles
	DeleteRegKey HKCU "${UNINSTALL}"
SectionEnd
