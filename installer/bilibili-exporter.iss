; Inno Setup script for Bilibili Exporter.
; Build via installer\build.ps1, which passes the version from Cargo.toml:
;   iscc /DMyAppVersion=0.1.0 installer\bilibili-exporter.iss
#ifndef MyAppVersion
  #error MyAppVersion must be defined on the command line (use installer\build.ps1)
#endif

#define MyAppName "Bilibili Exporter"
#define MyAppExeName "bilibili-exporter.exe"

[Setup]
AppId={{CD564EF2-380C-43F8-91BA-C41F59A01C37}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
; Install for the current user without admin rights by default; admins may pick "all users".
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DefaultDirName={autopf}\{#MyAppName}
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\{#MyAppExeName}
; Offer to close a running instance instead of asking for a reboot.
CloseApplications=yes
RestartApplications=no
OutputDir=..\target\installer
OutputBaseFilename=Bilibili-Exporter-{#MyAppVersion}-x64-Setup
SetupIconFile=..\assets\icon.ico
Compression=lzma2
SolidCompression=yes
VersionInfoVersion={#MyAppVersion}
VersionInfoProductVersion={#MyAppVersion}
VersionInfoProductName={#MyAppName}
VersionInfoDescription={#MyAppName} Setup

[Languages]
; The first entry is the fallback when the system language matches none of them.
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent
