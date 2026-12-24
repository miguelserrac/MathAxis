; Instalador de MathAxis (Inno Setup 6)
; ISCC.exe /DAppVersion=0.2.0 installer\MathAxis.iss

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif
#define AppName "MathAxis"
#define AppPublisher "Miguel Serra Cortés"
#define AppURL "https://github.com/miguelserrac/MathAxis"

[Setup]
AppId={{717A9173-27AF-4586-90D3-8A72FC2003B8}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
AppCopyright=Copyright (c) 2026 Miguel Serra Cortés
VersionInfoCompany={#AppPublisher}
VersionInfoCopyright=Copyright (c) 2026 Miguel Serra Cortés
VersionInfoDescription=MathAxis Setup
VersionInfoProductName={#AppName}
VersionInfoProductTextVersion={#AppVersion}
DefaultDirName={autopf}\MathAxis
DefaultGroupName=MathAxis
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\MathAxis.exe
UninstallDisplayName={#AppName}
OutputDir=..\dist
OutputBaseFilename=MathAxis-Setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog commandline
ChangesAssociations=yes
CloseApplications=yes

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
spanish.ProjectFile=Proyecto de MathAxis
english.ProjectFile=MathAxis project

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\dist\MathAxis.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\mathaxis-mcp.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\MathAxis"; Filename: "{app}\MathAxis.exe"
Name: "{autodesktop}\MathAxis"; Filename: "{app}\MathAxis.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\.mathaxis"; ValueType: string; ValueData: "MathAxis.Project"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mathaxis\OpenWithProgids"; ValueType: string; ValueName: "MathAxis.Project"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\MathAxis.Project"; ValueType: string; ValueData: "{cm:ProjectFile}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\MathAxis.Project\DefaultIcon"; ValueType: string; ValueData: "{app}\MathAxis.exe,0"
Root: HKA; Subkey: "Software\Classes\MathAxis.Project\shell\open\command"; ValueType: string; ValueData: """{app}\MathAxis.exe"" ""%1"""

[Run]
Filename: "{app}\MathAxis.exe"; Description: "{cm:LaunchProgram,MathAxis}"; Flags: nowait postinstall skipifsilent
