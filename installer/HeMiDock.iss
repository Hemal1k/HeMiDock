; HeMiDock installer (Inno Setup 6), built by release.ps1:
;   ISCC /DAppVersion=2.0.0 /DAppExe=<HeMiDock.exe> [/DAppExeArm=<HeMiDock.exe for ARM64>] /DOutputDir=<folder>
; The same AppId, folders, registry values and switches as the earlier .NET versions, so it installs over them (an
; update) and their updater finds it. The files of the .NET version are deleted before the new ones come.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef AppExe
  #define AppExe "..\build\release\HeMiDock.exe"
#endif
#ifndef AppExeArm
  #define AppExeArm ""
#endif
#ifndef OutputDir
  #define OutputDir "..\build\dist"
#endif
#ifndef OutputName
  #define OutputName "HeMiDock-Setup"
#endif

[Setup]
AppId=HeMiDock
AppName=HeMiDock
AppVersion={#AppVersion}
AppVerName=HeMiDock {#AppVersion}
AppPublisher=Richard Hemala
AppPublisherURL=https://github.com/Hemal1k/HeMiDock
AppSupportURL=https://github.com/Hemal1k/HeMiDock/issues
AppUpdatesURL=https://github.com/Hemal1k/HeMiDock/releases
DefaultDirName={code:DefaultDir}
UsePreviousAppDir=no
DisableDirPage=yes
DisableProgramGroupPage=yes
DefaultGroupName=HeMiDock
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
UsePreviousPrivileges=no
ArchitecturesAllowed=x64compatible or arm64
ArchitecturesInstallIn64BitMode=x64compatible or arm64
MinVersion=10.0.19041
OutputDir={#OutputDir}
OutputBaseFilename={#OutputName}
SetupIconFile=..\assets\HeMiDock.ico
UninstallDisplayIcon={app}\HeMiDock.exe
UninstallDisplayName=HeMiDock
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic windows11
WizardSizePercent=120
CloseApplications=force
RestartApplications=no
LicenseFile=..\LICENSE
ShowLanguageDialog=auto

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "cs"; MessagesFile: "compiler:Languages\Czech.isl"

[CustomMessages]
en.LaunchAfter=Start HeMiDock
en.Updates=Updates:
en.UpdateCheck=Look for new versions automatically
en.UpdateInstall=Install them automatically (the dock restarts)
cs.LaunchAfter=Spustit HeMiDock
cs.Updates=Aktualizace:
cs.UpdateCheck=Automaticky hledat nové verze
cs.UpdateInstall=Automaticky je instalovat (dok se restartuje)
en.Startup=Start:
en.StartAtSignIn=Start HeMiDock when I sign in to Windows
cs.Startup=Spouštění:
cs.StartAtSignIn=Spustit HeMiDock při přihlášení do Windows

[InstallDelete]
; the .NET / WinUI version over which this one installs: its libraries and runtime files (the settings in Config and the
; logs in Logs beside them stay)
Type: files; Name: "{app}\*.dll"
Type: files; Name: "{app}\*.pri"
Type: files; Name: "{app}\*.winmd"
Type: files; Name: "{app}\*.pdb"
Type: files; Name: "{app}\HeMiDock.deps.json"
Type: files; Name: "{app}\HeMiDock.runtimeconfig.json"
Type: filesandordirs; Name: "{app}\runtimes"
Type: filesandordirs; Name: "{app}\Microsoft.UI.Xaml"

[Files]
#if AppExeArm != ""
Source: "{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion; Check: not IsArm64
Source: "{#AppExeArm}"; DestDir: "{app}"; DestName: "HeMiDock.exe"; Flags: ignoreversion; Check: IsArm64
#else
Source: "{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
#endif
Source: "..\assets\ThirdPartyNotices.txt"; DestDir: "{app}\Assets"; Flags: ignoreversion

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
; ticked for a new installation; over an earlier one it shows how it is now (AutostartPage)
Name: "autostart"; Description: "{cm:StartAtSignIn}"; GroupDescription: "{cm:Startup}"
Name: "updates"; Description: "{cm:UpdateCheck}"; GroupDescription: "{cm:Updates}"; Check: NotFromLauncher
Name: "updatesinstall"; Description: "{cm:UpdateInstall}"; GroupDescription: "{cm:Updates}"; Flags: unchecked; Check: NotFromLauncher

[Icons]
Name: "{autoprograms}\HeMiDock"; Filename: "{app}\HeMiDock.exe"; AppUserModelID: "HeMi.HeMiDock"
Name: "{autodesktop}\HeMiDock"; Filename: "{app}\HeMiDock.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\HeMiDock.exe"; Parameters: "--repair"; Flags: runasoriginaluser nowait runhidden; Check: WasInstalled
; the start at sign-in as ticked (a shortcut in the folder Startup - as the switch in the settings), for the
; user who started the installer; a quiet installation (an update, HeMi Launcher) leaves it as it is
Filename: "{app}\HeMiDock.exe"; Parameters: "--autostart on"; Flags: runasoriginaluser runhidden waituntilterminated; Tasks: autostart; Check: not WizardSilent
Filename: "{app}\HeMiDock.exe"; Parameters: "--autostart off"; Flags: runasoriginaluser runhidden waituntilterminated; Tasks: not autostart; Check: not WizardSilent
Filename: "{app}\HeMiDock.exe"; Description: "{cm:LaunchAfter}"; Flags: nowait postinstall skipifsilent runasoriginaluser
Filename: "{app}\HeMiDock.exe"; Parameters: "--after-update"; Flags: nowait runasoriginaluser; Check: DockWasRunning

[UninstallRun]
Filename: "{app}\HeMiDock.exe"; Parameters: "--uninstall"; Flags: waituntilterminated; RunOnceId: "HeMiDockUninstall"
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""HeMiDock ({username})"" /F"; Flags: runhidden; RunOnceId: "HeMiDockTask"

[UninstallDelete]
Type: files; Name: "{userstartup}\HeMiDock.lnk"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "HeMiDock"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "HeMiDock.WinUI"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"; ValueType: none; ValueName: "HeMiDock"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache"; ValueType: none; ValueName: "{app}\HeMiDock.exe.FriendlyAppName"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache"; ValueType: none; ValueName: "{app}\HeMiDock.exe.ApplicationCompany"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\Classes\Applications\HeMiDock.exe"; Flags: uninsdeletekey dontcreatekey
Root: HKCU; Subkey: "Software\Classes\*\shell\HeMiDock.PinToStart"; Flags: uninsdeletekey dontcreatekey
Root: HKCU; Subkey: "Software\Classes\Directory\shell\HeMiDock.PinToStart"; Flags: uninsdeletekey dontcreatekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked"; ValueType: none; ValueName: "{{470C0EBD-5D73-4d58-9CED-E91E22E23282}"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\HeMi\HeMiDock"; ValueType: none; ValueName: "SetupCheckUpdates"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\HeMi\HeMiDock"; ValueType: none; ValueName: "SetupInstallUpdates"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\HeMi\HeMiDock"; ValueType: none; ValueName: "PrevStartupDelay"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\HeMi\HeMiDock"; Flags: uninsdeletekeyifempty dontcreatekey
Root: HKCU; Subkey: "Software\HeMi"; Flags: uninsdeletekeyifempty dontcreatekey

; one window for the whole setup and uninstall, as in all HeMi installers (OneWindow.iss)
#define SettingsDir "{userappdata}\HeMi\HeMiDock"
#include "OneWindow.iss"

[Code]
var
  OldFolder: String;
  WasRunning: Boolean;
  Upgrade: Boolean;
  AutostartShown: Boolean;

function NotFromLauncher: Boolean;
begin
  Result := Pos('/LAUNCHER', Uppercase(GetCmdTail)) = 0;
end;

function WasInstalled: Boolean;
begin
  Result := Upgrade;
end;

function DockWasRunning: Boolean;
begin
  Result := WizardSilent and (WasRunning or (Pos('/UPDATE', Uppercase(GetCmdTail)) > 0));
end;

{ the start at sign-in is on now: its shortcut in the folder Startup (since 2.2.0; older versions: the Run value) is
  there and not switched off in Task Manager (the first byte odd) }
function StartupOn(Approved, Name: String): Boolean;
var
  Mark: AnsiString;
begin
  Result := True;
  if RegQueryBinaryValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\' + Approved, Name, Mark)
    and (Length(Mark) > 0) then
    Result := (Ord(Mark[1]) and 1) = 0;
end;

function AutostartIsOn: Boolean;
begin
  if FileExists(ExpandConstant('{userstartup}\HeMiDock.lnk')) then
    Result := StartupOn('StartupFolder', 'HeMiDock.lnk')
  else
    Result := RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'HeMiDock') and StartupOn('Run', 'HeMiDock');
end;

{ over an earlier installation the box shows the start at sign-in as it is now (a new one: ticked) }
<event('CurPageChanged')>
procedure AutostartPage(CurPageID: Integer);
begin
  if (CurPageID <> wpSelectTasks) or AutostartShown then Exit;
  AutostartShown := True;
  if (RegKeyExists(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\HeMiDock_is1')
    or RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\HeMiDock_is1')) and not AutostartIsOn then
    WizardSelectTasks('!autostart');
end;

function DefaultDir(Param: String): String;
begin
  if IsAdminInstallMode then
    Result := ExpandConstant('{commonpf}\HeMi\HeMiDock')
  else
    Result := ExpandConstant('{userappdata}\HeMi\HeMiDock');
end;

// an installation in the old folder {autopf}\HeMiDock (before 2026-11) moves into the new one
function FindOldFolder: String;
begin
  if RegQueryStringValue(HKA, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\HeMiDock_is1', 'InstallLocation', Result) then
  begin
    Result := RemoveBackslashUnlessRoot(Result);
    if (CompareText(Result, ExpandConstant('{app}')) = 0) or (CompareText(ExtractFileName(Result), 'HeMiDock') <> 0)
      or not FileExists(Result + '\HeMiDock.exe') then
      Result := '';
  end
  else
    Result := '';
end;

procedure StopOld;
var
  Code: Integer;
  Quoted: String;
begin
  OldFolder := FindOldFolder;
  if OldFolder = '' then Exit;
  Exec(OldFolder + '\HeMiDock.exe', '--exit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(1500);
  Quoted := OldFolder + '\';
  StringChangeEx(Quoted, '''', '''''', True);
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -Command "$d = ''' + Quoted + '''; Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($d, [StringComparison]::OrdinalIgnoreCase) } | Stop-Process -Force"',
    '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure DeleteOld;
begin
  if OldFolder <> '' then DelTree(OldFolder, True, True, True);
end;

{ the choice of the updates for the dock to take at its next start (autostart::take_setup_choice) }
procedure SaveUpdateChoice;
var
  Check, Install: Cardinal;
begin
  if WizardSilent and Upgrade then Exit;
  Check := 0; Install := 0;
  if NotFromLauncher and WizardIsTaskSelected('updates') then Check := 1;
  if NotFromLauncher and WizardIsTaskSelected('updates') and WizardIsTaskSelected('updatesinstall') then Install := 1;
  RegWriteDWordValue(HKCU, 'Software\HeMi\HeMiDock', 'SetupCheckUpdates', Check);
  RegWriteDWordValue(HKCU, 'Software\HeMi\HeMiDock', 'SetupInstallUpdates', Install);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then SaveUpdateChoice;
  if CurStep = ssPostInstall then DeleteOld;
end;

{ the running dock ends before its files are replaced (it gives the taskbar of Windows back) }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  WasRunning := CheckForMutexes('HeMiDock_SingleInstance');
  Upgrade := RegKeyExists(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\HeMiDock_is1')
    or RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\HeMiDock_is1') or (OldFolder <> '');
  StopOld;
  if FileExists(ExpandConstant('{app}\HeMiDock.exe')) then
  begin
    Exec(ExpandConstant('{app}\HeMiDock.exe'), '--exit', '', SW_HIDE, ewWaitUntilTerminated, Code);
    Sleep(1500);
  end;
end;

{ the settings (%AppData%\HeMi\HeMiDock\Config) are deleted or kept, as the user chooses; a quiet uninstall keeps them }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Dir: String;
begin
  if CurUninstallStep <> usPostUninstall then Exit;
  Dir := ExpandConstant('{userappdata}\HeMi\HeMiDock');
  if not DirExists(Dir) then Exit;
  // the check box on the first page of the uninstall window (a quiet uninstall keeps them)
  if DeleteWanted then
  begin
    DelTree(Dir, True, True, True);
    RemoveDir(ExpandConstant('{userappdata}\HeMi'));
  end;
end;
