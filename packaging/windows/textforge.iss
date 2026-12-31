; Installer for the current user, no administrator rights needed.
; ISCC /DVersion=1.0.0 /DArch=x64compatible /DSource=..\..\target\release /DOutput=name packaging\windows\textforge.iss

[Setup]
AppId={{6B0C7B0E-3B3E-4C1C-9C58-6E3E0C7C4F2A}
AppName=TextForge
AppVersion={#Version}
AppPublisher=ZTXk
AppPublisherURL=https://github.com/Ztxkk/TextForge
AppSupportURL=https://github.com/Ztxkk/TextForge/issues
AppCopyright=Copyright (c) 2026 ZTXk
DefaultDirName={autopf}\TextForge
DefaultGroupName=TextForge
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed={#Arch}
ArchitecturesInstallIn64BitMode={#Arch}
MinVersion=10.0
LicenseFile=..\..\LICENSE
SetupIconFile=..\..\assets\textforge.ico
UninstallDisplayIcon={app}\textforge.exe
OutputDir=..\..\dist
OutputBaseFilename={#Output}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "nl"; MessagesFile: "compiler:Languages\Dutch.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Source}\textforge.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\TextForge"; Filename: "{app}\textforge.exe"
Name: "{autodesktop}\TextForge"; Filename: "{app}\textforge.exe"; Tasks: desktopicon

[Run]
; Adds TextForge to "Open with". The default program stays what it is.
Filename: "{app}\textforge.exe"; Parameters: "--register"; Flags: runhidden
Filename: "{app}\textforge.exe"; Description: "{cm:LaunchProgram,TextForge}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\textforge.exe"; Parameters: "--unregister"; Flags: runhidden; RunOnceId: "unregister"
