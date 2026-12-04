Unicode true
; TsuruPDF — instalador CurrentUser (sem admin).
; Flags: /S silencioso. Destino: %LOCALAPPDATA%\Programs\TsuruPDF
; Pdfium vai ao lado do exe (o motor procura pdfium.dll no mesmo diretório).
; Compilar: makensis /DVERSION=0.1.0 /DSRC=dist\windows /DOUT=dist\TsuruPDF-0.1.0-x86_64-pc-windows-msvc-setup.exe scripts\windows\tsuro.nsi

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef SRC
  !define SRC "..\..\dist\windows"
!endif
!ifndef OUT
  !define OUT "..\..\dist\TsuruPDF-${VERSION}-x86_64-pc-windows-msvc-setup.exe"
!endif

Name "TsuruPDF ${VERSION}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\TsuruPDF"
Icon "${SRC}\TsuruPDF.ico"
!define MUI_ICON "${SRC}\TsuruPDF.ico"
!define MUI_UNICON "${SRC}\TsuruPDF.ico"
RequestExecutionLevel user
SetCompressor /SOLID lzma
AllowRootDirInstall false

!include "MUI2.nsh"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "PortugueseBR"

Section "TsuruPDF" SecApp
  SetOutPath "$INSTDIR"
  File "${SRC}\TsuruPDF.exe"
  File "${SRC}\pdfium.dll"
  File "${SRC}\TsuruPDF.ico"
  File /oname=LICENSE.txt "${SRC}\LICENSE"
  CreateDirectory "$SMPROGRAMS"
  CreateShortCut "$SMPROGRAMS\TsuruPDF.lnk" "$INSTDIR\TsuruPDF.exe" "" "$INSTDIR\TsuruPDF.ico"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TsuruPDF" "DisplayName" "TsuruPDF"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TsuruPDF" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TsuruPDF" "Publisher" "TsuruPDF"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TsuruPDF" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TsuruPDF" "UninstallString" "$INSTDIR\Uninstall.exe"
  ; Associação .pdf (CurrentUser, sem admin): registra a capacidade + Open With.
  ; O padrão efetivo o usuário escolhe em Abrir com / Configurações (hash do
  ; UserChoice impede troca silenciosa; o app abre essa tela pelo menu Ajuda).
  WriteRegStr HKCU "Software\Classes\TsuruPDF.pdf" "" "Documento PDF"
  WriteRegStr HKCU "Software\Classes\TsuruPDF.pdf\DefaultIcon" "" "$INSTDIR\TsuruPDF.ico"
  WriteRegStr HKCU "Software\Classes\TsuruPDF.pdf\shell\open\command" "" '"$INSTDIR\TsuruPDF.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.pdf\OpenWithProgids" "TsuruPDF.pdf" ""
  WriteRegStr HKCU "Software\Classes\Applications\TsuruPDF.exe" "FriendlyAppName" "TsuruPDF"
  WriteRegStr HKCU "Software\Classes\Applications\TsuruPDF.exe\shell\open\command" "" '"$INSTDIR\TsuruPDF.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\TsuruPDF.exe\SupportedTypes" ".pdf" ""
  ; Capabilities + RegisteredApplications: sem isso o TsuruPDF não aparece em
  ; Configurações › Apps padrão (ms-settings:defaultapps).
  WriteRegStr HKCU "Software\TsuruPDF\Capabilities" "ApplicationName" "TsuruPDF"
  WriteRegStr HKCU "Software\TsuruPDF\Capabilities" "ApplicationDescription" "Leitor de PDF leve e rápido."
  WriteRegStr HKCU "Software\TsuruPDF\Capabilities\FileAssociations" ".pdf" "TsuruPDF.pdf"
  WriteRegStr HKCU "Software\RegisteredApplications" "TsuruPDF" "Software\TsuruPDF\Capabilities"
  ; SHCNE_ASSOCCHANGED: o Explorer relê as associações sem logoff.
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

; Instalação anterior, do tempo em que o app se chamava TsuroPDF: sai junto,
; senão a pessoa fica com dois leitores instalados (e duas entradas em Apps).
Section "Limpeza do nome antigo" SecLegacy
  Delete "$LOCALAPPDATA\Programs\TsuroPDF\TsuroPDF.exe"
  Delete "$LOCALAPPDATA\Programs\TsuroPDF\pdfium.dll"
  Delete "$LOCALAPPDATA\Programs\TsuroPDF\TsuroPDF.ico"
  Delete "$LOCALAPPDATA\Programs\TsuroPDF\LICENSE.txt"
  Delete "$LOCALAPPDATA\Programs\TsuroPDF\Uninstall.exe"
  RMDir "$LOCALAPPDATA\Programs\TsuroPDF"
  Delete "$SMPROGRAMS\TsuroPDF.lnk"
  DeleteRegKey HKCU "Software\Classes\TsuroPDF.pdf"
  DeleteRegValue HKCU "Software\Classes\.pdf\OpenWithProgids" "TsuroPDF.pdf"
  DeleteRegKey HKCU "Software\Classes\Applications\TsuroPDF.exe"
  DeleteRegValue HKCU "Software\RegisteredApplications" "TsuroPDF"
  DeleteRegKey HKCU "Software\TsuroPDF"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TsuroPDF"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

; Reabre o app no fim, inclusive em /S: é assim que o updater roda o
; instalador (o helper do 0.8.x só relança o caminho antigo, que a seção
; acima apaga). Seção separada e por último para o app já abrir na versão
; nova, com o nome antigo fora do disco.
Section "Abrir o TsuruPDF" SecOpen
  Exec '"$INSTDIR\TsuruPDF.exe"'
SectionEnd

Section "Uninstall"
  DeleteRegKey HKCU "Software\Classes\TsuruPDF.pdf"
  DeleteRegValue HKCU "Software\Classes\.pdf\OpenWithProgids" "TsuruPDF.pdf"
  DeleteRegKey HKCU "Software\Classes\Applications\TsuruPDF.exe"
  DeleteRegValue HKCU "Software\RegisteredApplications" "TsuruPDF"
  DeleteRegKey HKCU "Software\TsuruPDF"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  Delete "$INSTDIR\TsuruPDF.exe"
  Delete "$INSTDIR\pdfium.dll"
  Delete "$INSTDIR\TsuruPDF.ico"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$SMPROGRAMS\TsuruPDF.lnk"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\TsuruPDF"
SectionEnd
