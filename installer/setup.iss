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
SetupIconFile=..\assets\icon.ico
OutputBaseFilename=EntityMouseMapper-{#Version}-{#Arch}-setup
UninstallDisplayIcon={app}\emm-ui.exe

[Tasks]
Name: "startup"; Description: "Start with Windows"; Flags: unchecked

[Files]
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\emm-engine.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\emm-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
#ifdef Seed
; A local build for one PC: carries that user's mappings over from a portable copy. Never for a release.
Source: "{#Seed}"; DestDir: "{userappdata}\Entity Mouse Mapper"; DestName: "config.json"; Flags: onlyifdoesntexist uninsneveruninstall
#endif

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
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "EntityMouseMapper"; ValueData: """{app}\emm-engine.exe"""; Tasks: startup

[Code]
// An engine already running, from any folder, would keep the new one from starting.
procedure CloseEngine();
var
  Window: HWND;
  I: Integer;
begin
  Window := FindWindowByClassName('EntityMouseMapper.Engine');
  if Window = 0 then
    exit;
  PostMessage(Window, 16 { WM_CLOSE }, 0, 0);
  for I := 1 to 50 do
  begin
    if not CheckForMutexes('Local\EntityMouseMapper.Engine') then
      break;
    Sleep(100);
  end;
end;

function InitializeSetup(): Boolean;
begin
  CloseEngine();
  Result := True;
end;

function InitializeUninstall(): Boolean;
begin
  CloseEngine();
  Result := True;
end;
