; Instalador Windows x64 do LiteGif (Inno Setup 6)
; Instalacao por usuario (sem exigir administrador), multiligue PT-BR/EN e desinstalacao limpa.

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

#ifndef SourceDir
  #define SourceDir "..\..\dist\LiteGif"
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
DefaultDirName={autopf}\LiteGif
DefaultGroupName=LiteGif
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\LiteGif.exe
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
Name: "{autoprograms}\LiteGif"; Filename: "{app}\LiteGif.exe"; IconFilename: "{app}\LiteGif.exe"
Name: "{autodesktop}\LiteGif"; Filename: "{app}\LiteGif.exe"; IconFilename: "{app}\LiteGif.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\LiteGif.exe"; Description: "{cm:LaunchProgram,LiteGif}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: dirifempty; Name: "{app}"
