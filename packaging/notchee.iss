; the per-user installer of builds from GitHub; `installer.ps1` passes the defines below. The Store build is an MSIX
; package instead (`msix.ps1`). Stable and Nightly share one per-user install and replace each other in place.

#ifndef Version
  #error Pass /DVersion=X.Y.Z
#endif
#ifndef Arch
  #error Pass /DArch=x64 or /DArch=arm64
#endif
#ifndef Source
  #error Pass /DSource=<folder with notchee.exe and notchee-settings.exe>
#endif
#ifndef Output
  #define Output "dist"
#endif
#ifndef OutputName
  #define OutputName "notchee-setup"
#endif
#ifndef Channel
  #define Channel "stable"
#endif

; both channels share the same install folder, settings folder and start-with-Windows entry; only the icon differs.
#define AppName "Notchee"
#define AppId "{{E7537A5A-82E1-4C32-957D-83DAF91EA6AC}"
#if Channel == "nightly"
  #define Icon "icon-nightly.ico"
#else
  #define Icon "icon.ico"
#endif

[Setup]
AppId={#AppId}
AppName={#AppName}
AppVersion={#Version}
AppVerName={#AppName} {#Version}
AppPublisher=The Notchee Authors
AppPublisherURL=https://github.com/dogukanozen/notchee
AppSupportURL=https://github.com/dogukanozen/notchee/issues
AppUpdatesURL=https://github.com/dogukanozen/notchee/releases
VersionInfoVersion={#Version}
; per user, so no administrator prompt.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#AppName}
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
MinVersion=10.0.17763
OutputDir={#Output}
OutputBaseFilename={#OutputName}
SetupIconFile=..\crates\settings\icons\{#Icon}
UninstallDisplayIcon={app}\notchee.exe
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; closes a running island before files are replaced; it starts again from the last page.
CloseApplications=force
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"

[Files]
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\notchee-settings.exe"; DestDir: "{app}"; Flags: ignoreversion
; last, because its version decides whether the update is offered again after an install that broke off.
Source: "{#Source}\notchee.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\notchee.exe"
Name: "{autoprograms}\{#AppName} Settings"; Filename: "{app}\notchee-settings.exe"

[Registry]
; the app writes this entry itself when start with Windows is on; uninstalling takes it out without creating it.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "{#AppName}"; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\notchee.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\notchee.exe"; Flags: nowait; Check: LaunchAfterSilent

[UninstallRun]
; only this install's processes, leaving a Store or dev build alone.
Filename: "powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-Process notchee, notchee-settings -ErrorAction SilentlyContinue | Where-Object Path -like '{app}\*' | Stop-Process -Force"""; Flags: runhidden waituntilterminated; RunOnceId: "StopNotchee"
; takes this install's Claude Code hooks out while the exe they call is still there.
Filename: "{app}\notchee.exe"; Parameters: "--uninstall"; Flags: runhidden waituntilterminated; RunOnceId: "RemoveClaudeHooks"

[Code]
var
  Installed: Boolean;
  Island: String;

function LaunchAfterSilent: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:LAUNCH|0}') = '1');
end;

procedure InitializeWizard;
begin
  Island := AddBackslash(WizardDirValue) + 'notchee.exe';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Installed := True;
end;

{ [Run] is skipped when an update fails, and the island has already closed itself for it. }
procedure DeinitializeSetup;
var
  ResultCode: Integer;
begin
  if LaunchAfterSilent and not Installed and FileExists(Island) and (FindWindowByClassName('NotcheeIsland') = 0) then
    Exec(Island, '', '', SW_SHOWNORMAL, ewNoWait, ResultCode);
end;
