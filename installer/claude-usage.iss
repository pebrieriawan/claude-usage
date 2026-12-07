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
;
; Pages and texts: Ready to install, Installing, Finish ("You're all set", the
; Finish button where Cancel was), and a Cancel dialog of our own whose
; default is "Keep installing" (TaskDialogMsgBox cannot pick its default
; button in Inno Setup 6.7). Inno's own wizard pictures stay.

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
SetupIconFile=..\assets\app.ico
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

[Messages]
WizardReady=Ready to install
ReadyLabel1=[name] will be installed with these settings.
ReadyLabel2a=Click Install to continue.
ReadyLabel2b=Click Install to continue.
InstallingLabel=Please wait while [name] is installed.
FinishedHeadingLabel=You're all set
FinishedLabelNoIcons=[name] is ready and lives in the system tray, next to the clock.%n%nClick the tray icon to show or hide the widget. Don't see it? Check the hidden icons (^) on the taskbar.
FinishedLabel=[name] is ready and lives in the system tray, next to the clock.%n%nClick the tray icon to show or hide the widget. Don't see it? Check the hidden icons (^) on the taskbar.

[Files]
Source: "{#BuildDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\{#BridgeExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"

[Run]
Filename: "{app}\{#AppExe}"; Description: "Launch {#AppName}"; Flags: postinstall nowait skipifsilent

[Code]
var
  // Where the Ready page's label was: the summary goes there, the label
  // below it.
  ReadyTop: Integer;

// The text below each page's title starts where the title does, and so does
// the page itself (not indented).
procedure AlignWithTitle();
var
  Indent: Integer;
begin
  Indent := WizardForm.PageDescriptionLabel.Left - WizardForm.PageNameLabel.Left;
  WizardForm.PageDescriptionLabel.Left := WizardForm.PageNameLabel.Left;
  WizardForm.PageDescriptionLabel.Width := WizardForm.PageDescriptionLabel.Width + Indent;
  Indent := WizardForm.InnerNotebook.Left - WizardForm.PageNameLabel.Left;
  WizardForm.InnerNotebook.Left := WizardForm.PageNameLabel.Left;
  WizardForm.InnerNotebook.Width := WizardForm.InnerNotebook.Width + Indent;
end;

procedure InitializeWizard();
begin
  AlignWithTitle();
  // A long folder wraps to the next line instead of being cut.
  WizardForm.ReadyMemo.WordWrap := True;
  WizardForm.ReadyMemo.ScrollBars := ssNone;
  ReadyTop := WizardForm.ReadyLabel.Top;
  // Installing: the status and the bar, not each file's path.
  WizardForm.FilenameLabel.Visible := False;
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo,
  MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
begin
  Result := 'Install location:' + NewLine +
    '    ' + ExpandConstant('{app}') + NewLine + NewLine +
    'Start Menu shortcut:' + NewLine +
    '    {#AppName}' + NewLine + NewLine +
    'Your settings and usage history are kept.';
end;

// Ready: the summary as high as its lines, "Click Install to continue."
// below it.
procedure LayOutReadyPage();
var
  Memo: TNewMemo;
  Room, Want: Integer;
begin
  Memo := WizardForm.ReadyMemo;
  Room := WizardForm.InnerNotebook.Height - WizardForm.ReadyLabel.Height - ScaleY(12);
  Want := (Memo.Lines.Count + 1) * ScaleY(16);
  Memo.Top := ReadyTop;
  if Want > Room then
  begin
    Memo.Height := Room;
    Memo.ScrollBars := ssVertical;
  end
  else
    Memo.Height := Want;
  WizardForm.ReadyLabel.Top := Memo.Top + Memo.Height + ScaleY(12);
end;

// Finish: the two paragraphs alone, "Launch Claude Usage" below them, and
// the Finish button at the far right, where Cancel was.
procedure LayOutFinishedPage();
var
  Grown: Integer;
begin
  WizardForm.FinishedLabel.Caption :=
    '{#AppName} is ready and lives in the system tray, next to the clock.' + #13#10#13#10 +
    'Click the tray icon to show or hide the widget. Don''t see it? Check the hidden icons (^) on the taskbar.';
  Grown := WizardForm.AdjustLabelHeight(WizardForm.FinishedLabel);
  WizardForm.RunList.Top := WizardForm.RunList.Top + Grown;
  WizardForm.NextButton.Left := WizardForm.CancelButton.Left + WizardForm.CancelButton.Width -
    WizardForm.NextButton.Width;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpReady then
    LayOutReadyPage()
  else if CurPageID = wpInstalling then
    WizardForm.FilenameLabel.Visible := False
  else if CurPageID = wpFinished then
    LayOutFinishedPage();
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
begin
  WizardForm.FilenameLabel.Visible := False;
end;

// The height `Caption` takes at `Width` in `Font`, wrapped: measured on a
// hidden label of the wizard, as the dialog's size is fixed once it exists.
function TextHeight(const Caption: String; Width: Integer; Font: TFont): Integer;
var
  Text: TNewStaticText;
begin
  Text := TNewStaticText.Create(WizardForm);
  try
    Text.Visible := False;
    Text.Parent := WizardForm;
    Text.Font.Assign(Font);
    Text.AutoSize := False;
    Text.WordWrap := True;
    Text.Width := Width;
    Text.Caption := Caption;
    Text.AdjustHeight();
    Result := Text.Height;
  finally
    Text.Free();
  end;
end;

function NewText(Form: TSetupForm; const Caption: String; Left, Top, Width, Height: Integer): TNewStaticText;
begin
  Result := TNewStaticText.Create(Form);
  Result.Parent := Form;
  Result.AutoSize := False;
  Result.WordWrap := True;
  Result.SetBounds(Left, Top, Width, Height);
  Result.Caption := Caption;
end;

// "Cancel the installation?": in place of
// Inno's "Exit Setup?" box. True: leave Setup. Enter, Esc and the window's
// close button keep installing; only "Cancel setup" leaves.
function AskCancel(): Boolean;
var
  Form: TSetupForm;
  Big: TFont;
  Instruction, Text: TNewStaticText;
  Footer: TPanel;
  Line: TBevel;
  CancelSetup, KeepInstalling: TNewButton;
  Pad, Width, InstructionHeight, TextTop, TextH, FooterHeight, ButtonWidth: Integer;
begin
  Pad := ScaleX(22);
  Width := ScaleX(500);
  // As the main instruction of a Windows task dialog: Segoe UI 12 pt, blue.
  Big := TFont.Create();
  try
    Big.Assign(WizardForm.Font);
    Big.Name := 'Segoe UI';
    Big.Size := 12;
    Big.Color := $993300;
    InstructionHeight := TextHeight('Cancel the installation?', Width - 2 * Pad, Big);
    TextTop := ScaleY(18) + InstructionHeight + ScaleY(8);
    TextH := TextHeight('{#AppName} hasn''t been installed yet. You can run Setup again anytime.',
      Width - 2 * Pad, WizardForm.Font);
    FooterHeight := WizardForm.CancelButton.Height + ScaleY(24);

    Form := CreateCustomForm(Width, TextTop + TextH + ScaleY(20) + FooterHeight, True, True);
    try
      Form.Caption := 'Setup - {#AppName}';
      Form.Color := clWindow;

      Instruction := NewText(Form, 'Cancel the installation?', Pad, ScaleY(18), Width - 2 * Pad, InstructionHeight);
      Instruction.Font.Assign(Big);
      Text := NewText(Form, '{#AppName} hasn''t been installed yet. You can run Setup again anytime.',
        Pad, TextTop, Width - 2 * Pad, TextH);

      Footer := TPanel.Create(Form);
      Footer.Parent := Form;
      Footer.BevelOuter := bvNone;
      Footer.ParentBackground := False;
      Footer.Color := clBtnFace;
      Footer.SetBounds(0, Form.ClientHeight - FooterHeight, Form.ClientWidth, FooterHeight);
      Line := TBevel.Create(Form);
      Line.Parent := Footer;
      Line.Shape := bsTopLine;
      Line.SetBounds(0, 0, Form.ClientWidth, 2);

      CancelSetup := TNewButton.Create(Form);
      CancelSetup.Parent := Footer;
      CancelSetup.Caption := 'Cancel setup';
      CancelSetup.ModalResult := mrAbort;
      KeepInstalling := TNewButton.Create(Form);
      KeepInstalling.Parent := Footer;
      KeepInstalling.Caption := 'Keep installing';
      KeepInstalling.ModalResult := mrCancel;
      // Enter and Esc.
      KeepInstalling.Default := True;
      KeepInstalling.Cancel := True;

      ButtonWidth := Form.CalculateButtonWidth([CancelSetup.Caption, KeepInstalling.Caption]);
      KeepInstalling.SetBounds(Form.ClientWidth - ScaleX(14) - ButtonWidth,
        (FooterHeight - WizardForm.CancelButton.Height) div 2, ButtonWidth, WizardForm.CancelButton.Height);
      CancelSetup.SetBounds(KeepInstalling.Left - ScaleX(10) - ButtonWidth, KeepInstalling.Top,
        ButtonWidth, WizardForm.CancelButton.Height);
      Form.ActiveControl := KeepInstalling;

      Form.FlipAndCenterIfNeeded(True, WizardForm, False);
      // The close button gives mrCancel too.
      Result := Form.ShowModal() = mrAbort;
    finally
      Form.Free();
    end;
  finally
    Big.Free();
  end;
end;

procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  Confirm := False;
  Cancel := AskCancel();
end;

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
