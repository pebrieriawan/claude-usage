; Claude Usage installer.
;
; Per user, no admin rights: %LOCALAPPDATA%\Programs\ClaudeUsage, the same
; folder the Run entry already starts. Build it with
; scripts\build-installer.ps1, which builds the release exes first and
; passes the version from Cargo.toml.
;
; - Install or update in place: a running widget is asked to save and exit
;   first (claude-usage.exe --quit, from the new version); one older than
;   1.0 does not know --quit and is closed by Windows' Restart Manager
;   (CloseApplications), after it saved on WM_QUERYENDSESSION.
; - Uninstall: the widget exits (--quit); "Disconnect from Claude Code?"
;   (Yes: --disconnect, the menu's Disconnect, backup included); the Run
;   entry goes only if it starts this folder (--forget-startup). The app
;   folder %LOCALAPPDATA%\ClaudeUsage (settings, cache, backups) stays.

#define AppName "Claude Usage"
#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#ifndef BuildDir
  #define BuildDir "..\target\release"
#endif
#define AppExe "claude-usage.exe"
#define BridgeExe "claude-usage-bridge.exe"

[Setup]
; Never change: Windows finds the installed app by it (updates, uninstall).
AppId={{921209B8-73F6-4547-B910-8F58D44E3DF0}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} Setup
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\ClaudeUsage
UsePreviousAppDir=no
DisableDirPage=yes
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\assets\logo.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
CloseApplications=force
RestartApplications=no
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\target\installer
OutputBaseFilename=ClaudeUsage-Setup-{#AppVersion}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "{#BuildDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\{#BridgeExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"

[Run]
Filename: "{app}\{#AppExe}"; Description: "Launch {#AppName}"; Flags: postinstall nowait skipifsilent

[Code]
// Runs an exe hidden and waits for it. -1: it could not start.
function RunHidden(const Exe, Params: String): Integer;
var
  Code: Integer;
begin
  if Exec(Exe, Params, '', SW_HIDE, ewWaitUntilTerminated, Code) then
    Result := Code
  else
    Result := -1;
end;

// Before files are copied: the running widget saves and exits. Exit codes
// of --quit: 0 ended or not running, 3 older than 1.0 (left to the Restart
// Manager), 4 still running after 10 s.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  ExtractTemporaryFile('{#AppExe}');
  Code := RunHidden(ExpandConstant('{tmp}\{#AppExe}'), '--quit');
  Log(Format('claude-usage.exe --quit: exit code %d', [Code]));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Exe: String;
  Code: Integer;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  Exe := ExpandConstant('{app}\{#AppExe}');
  if not FileExists(Exe) then
    Exit;
  Code := RunHidden(Exe, '--quit');
  Log(Format('claude-usage.exe --quit: exit code %d', [Code]));
  if SuppressibleMsgBox('Disconnect from Claude Code?' + #13#10#13#10 +
      'Claude Code''s status line runs claude-usage-bridge.exe from this folder, which is about to be removed.' + #13#10#13#10 +
      'Yes puts back the status line you had before Connect (a backup of Claude Code''s settings.json is made first). ' +
      'No leaves Claude Code''s settings as they are.',
      mbConfirmation, MB_YESNO, IDYES) = IDYES then
  begin
    Code := RunHidden(Exe, '--disconnect');
    Log(Format('claude-usage.exe --disconnect: exit code %d', [Code]));
    if Code <> 0 then
      SuppressibleMsgBox('Claude Usage could not disconnect from Claude Code (exit code ' + IntToStr(Code) + ').' + #13#10#13#10 +
        'Remove "statusLine" from Claude Code''s settings.json yourself, or install Claude Usage again and use Disconnect Claude Code in its menu.',
        mbError, MB_OK, IDOK);
  end;
  Code := RunHidden(Exe, '--forget-startup');
  Log(Format('claude-usage.exe --forget-startup: exit code %d', [Code]));
end;
