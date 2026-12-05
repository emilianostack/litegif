; Instalador Windows x64 do LiteGif (Inno Setup 6) - binario Rust unico (litegif.exe).
; Instalacao por usuario (sem exigir administrador), bilingue PT-BR/EN e desinstalacao limpa.
; Gerado por scripts/package_windows.py, que passa AppVersion/SourceDir/OutputDir via /D.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

#ifndef SourceDir
  #define SourceDir "..\..\dist\staging\windows\installer"
#endif

#ifndef OutputDir
  #define OutputDir "..\..\dist\release"
#endif

#ifndef OutputBaseFilename
  #define OutputBaseFilename "LiteGif-" + AppVersion + "-windows-x64-setup"
#endif

#ifndef IconFile
  #define IconFile "..\assets\litegif.ico"
#endif

[Setup]
AppId={{9F2B7C6A-8E41-4A1D-9B3C-6E5F4D2A1C08}
AppName=LiteGif
AppVersion={#AppVersion}
AppVerName=LiteGif {#AppVersion}
AppPublisher=LiteGif
AppPublisherURL=https://github.com/emilianostack/litegif
VersionInfoVersion={#AppVersion}
VersionInfoProductName=LiteGif
DefaultDirName={autopf}\LiteGif
DefaultGroupName=LiteGif
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\litegif.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=auto
UsePreviousLanguage=no

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\LiteGif"; Filename: "{app}\litegif.exe"; IconFilename: "{app}\litegif.ico"
Name: "{autodesktop}\LiteGif"; Filename: "{app}\litegif.exe"; IconFilename: "{app}\litegif.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\litegif.exe"; Description: "{cm:LaunchProgram,LiteGif}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: dirifempty; Name: "{app}"
