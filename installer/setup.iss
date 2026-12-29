; Built by tools/package.sh: iscc /DVersion=... /DArch=x64|arm64 /DSource=<folder with the exes> installer\setup.iss
#ifndef Arch
  #define Arch "x64"
#endif

[Setup]
AppId={{6F0B7C1E-3C4B-4E2A-9B57-0E2D7A1C5E44}
AppName=Entity Mouse Mapper
AppVersion={#Version}
AppPublisher=Entity Corporation
DefaultDirName={autopf}\Entity Mouse Mapper
DisableProgramGroupPage=yes
PrivilegesRequired=admin
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
MinVersion=10.0.19045
AppMutex=Local\EntityMouseMapper.Engine
OutputDir=..\dist
OutputBaseFilename=EntityMouseMapper-{#Version}-{#Arch}-setup
UninstallDisplayIcon={app}\emm-ui.exe

[Files]
Source: "{#Source}\emm-engine.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\emm-ui.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Entity Mouse Mapper"; Filename: "{app}\emm-ui.exe"

[Run]
Filename: "{app}\emm-engine.exe"; Description: "Start Entity Mouse Mapper"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
; Removes the logon task and the administrator-only settings if that mode was on.
Filename: "{app}\emm-engine.exe"; Parameters: "--elevate-remove"; Flags: runhidden; RunOnceId: "elevated"
Filename: "{sys}\taskkill.exe"; Parameters: "/IM emm-engine.exe"; Flags: runhidden; RunOnceId: "stop"

[Registry]
; The "start at sign-in" value the settings window writes.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "EntityMouseMapper"; Flags: uninsdeletevalue dontcreatekey
