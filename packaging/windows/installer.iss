; EasyRemote for Windows: one installer, no administrator rights needed.
; Build (CI does this):  iscc /DAppVersion=0.1.0.123 /DSourceDir=<folder with the two .exe files> installer.iss
; Result: EasyRemote-Setup.exe

#ifndef AppVersion
  #define AppVersion "0.0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\agent\target\release"
#endif
#ifndef RepoDir
  #define RepoDir "..\.."
#endif

[Setup]
AppId={{FAB2E743-4FE4-4DA6-AE59-C040A5B2C351}
AppName=EasyRemote
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}
VersionInfoProductName=EasyRemote
VersionInfoDescription=EasyRemote PC agent installer
AppPublisher=EasyRemote
AppPublisherURL=https://github.com/BuTema/EasyRemote
AppSupportURL=https://github.com/BuTema/EasyRemote/issues
DefaultDirName={localappdata}\Programs\EasyRemote
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=output
OutputBaseFilename=EasyRemote-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName=EasyRemote
UninstallDisplayIcon={app}\easyremoted.exe
CloseApplications=yes
RestartApplications=no

[Files]
Source: "{#SourceDir}\easyremote.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\easyremoted.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Tasks]
Name: "autostart"; Description: "Start EasyRemote when I sign in to Windows"
Name: "network"; Description: "Let phones connect and wake this PC (asks for administrator permission once)"
Name: "secure"; Description: "Also control the Windows sign-in / lock screen from the phone (advanced; asks for administrator permission, runs a small system helper)"; Flags: unchecked

[Run]
; asks for administrator permission (UAC) by itself; skipped on silent updates (/MERGETASKS=!network,!secure)
Filename: "{app}\easyremote.exe"; Parameters: "network-setup"; Tasks: network; Flags: runhidden waituntilterminated; StatusMsg: "Setting up the firewall and wake-up ..."
Filename: "{app}\easyremote.exe"; Parameters: "secure-setup on"; Tasks: secure; Flags: runhidden waituntilterminated; StatusMsg: "Installing the lock screen helper ..."
; autostart on = register for sign-in AND start the agent right now
Filename: "{app}\easyremote.exe"; Parameters: "autostart on"; Tasks: autostart; Flags: runhidden waituntilterminated; StatusMsg: "Starting EasyRemote ..."
Filename: "{app}\easyremoted.exe"; Tasks: not autostart; Flags: nowait runhidden; Check: WizardSilent
; last page: show the pairing window of the agent that is running now
Filename: "{app}\easyremoted.exe"; Parameters: "--pair"; Flags: nowait postinstall skipifsilent; Description: "Show the pairing code for my phone"

[UninstallRun]
Filename: "{app}\easyremote.exe"; Parameters: "autostart off"; Flags: runhidden waituntilterminated; RunOnceId: "AutostartOff"

[Code]
procedure KillAgent();
var
  code: Integer;
begin
  // the old agent (any version, also one installed from the previous zip) must not keep running
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM easyremoted.exe /F', '', SW_HIDE, ewWaitUntilTerminated, code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  KillAgent();
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    // the previous zip + install.ps1 put the programs here: not needed any more
    DelTree(ExpandConstant('{localappdata}\EasyRemote\bin'), True, True, True);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  code: Integer;
begin
  if CurUninstallStep = usUninstall then
    Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM easyremoted.exe /F', '', SW_HIDE, ewWaitUntilTerminated, code);
end;
