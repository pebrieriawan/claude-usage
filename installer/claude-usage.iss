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
; Pages and texts: Ready to install (a white box of labels in place of the grey
; ReadyMemo), Installing, Finish ("You're all set", the Finish button where
; Cancel was), and a Cancel dialog of our own whose default is "Keep
; installing" (TaskDialogMsgBox cannot pick its default button in Inno
; Setup 6.7). Inno's own wizard pictures stay. Every size goes through
; ScaleX / ScaleY, and text heights are measured, not fixed, so the spacing
; is the same at every DPI.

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
  // Where the Ready page's label was: the box goes there, the label below
  // it.
  ReadyTop: Integer;
  // Ready: a 1 px #D0D0D0 frame (the outer panel) around a white panel of
  // labels.
  ReadyFrame, ReadyBox: TPanel;
  LocationLabel, LocationText, ShortcutLabel, ShortcutText, KeptText: TNewStaticText;
  // Finish: the second paragraph, below the first (FinishedLabel).
  FinishedLabel2: TNewStaticText;

function CreateRoundRectRgn(X1, Y1, X2, Y2, W, H: Integer): THandle;
  external 'CreateRoundRectRgn@gdi32.dll stdcall';
function SetWindowRgn(Wnd: HWND; Rgn: THandle; Redraw: Boolean): Integer;
  external 'SetWindowRgn@user32.dll stdcall';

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

// A wrapping label on `Parent`, in its font.
function NewLabel(Owner: TComponent; Parent: TWinControl; const Caption: String): TNewStaticText;
begin
  Result := TNewStaticText.Create(Owner);
  Result.Parent := Parent;
  Result.AutoSize := False;
  Result.WordWrap := True;
  Result.Caption := Caption;
end;

// Puts `Text` at `Left`, `Top`, `Width` wide and as high as its lines.
procedure PlaceText(Text: TNewStaticText; Left, Top, Width: Integer);
begin
  Text.SetBounds(Left, Top, Width, ScaleY(8));
  Text.AdjustHeight();
end;

// How wide `Caption` is on one line in `Font`.
function TextWidth(const Caption: String; Font: TFont): Integer;
var
  Text: TNewStaticText;
begin
  Text := TNewStaticText.Create(WizardForm);
  try
    Text.Visible := False;
    Text.Parent := WizardForm;
    Text.Font.Assign(Font);
    Text.WordWrap := False;
    Text.AutoSize := True;
    Text.Caption := Caption;
    Result := Text.Width;
  finally
    Text.Free();
  end;
end;

// A folder whole, on as many lines as `Width` needs: broken after a
// backslash, never cut short with "...".
function WrapPath(const Path: String; Width: Integer; Font: TFont): String;
var
  Rest, Part, Line: String;
  P: Integer;
begin
  Result := '';
  Line := '';
  Rest := Path;
  while Rest <> '' do
  begin
    P := Pos('\', Rest);
    if P = 0 then
    begin
      Part := Rest;
      Rest := '';
    end
    else
    begin
      Part := Copy(Rest, 1, P);
      Delete(Rest, 1, P);
    end;
    if (Line <> '') and (TextWidth(Line + Part, Font) > Width) then
    begin
      Result := Result + Line + #13#10;
      Line := Part;
    end
    else
      Line := Line + Part;
  end;
  Result := Result + Line;
end;

// Rounds the corners of a panel (`Radius` px), as the design's box.
procedure RoundCorners(Panel: TPanel; Radius: Integer);
begin
  SetWindowRgn(Panel.Handle,
    CreateRoundRectRgn(0, 0, Panel.Width + 1, Panel.Height + 1, 2 * Radius, 2 * Radius), True);
end;

procedure CreateReadyBox();
var
  Page: TWinControl;
begin
  Page := WizardForm.ReadyMemo.Parent;
  ReadyFrame := TPanel.Create(WizardForm);
  ReadyFrame.Parent := Page;
  ReadyFrame.BevelOuter := bvNone;
  ReadyFrame.ParentBackground := False;
  ReadyFrame.Color := $D0D0D0;
  ReadyBox := TPanel.Create(WizardForm);
  ReadyBox.Parent := ReadyFrame;
  ReadyBox.BevelOuter := bvNone;
  ReadyBox.ParentBackground := False;
  ReadyBox.Color := clWindow;
  LocationLabel := NewLabel(WizardForm, ReadyBox, 'Install location:');
  LocationLabel.Font.Color := $5F5F5F;
  LocationText := NewLabel(WizardForm, ReadyBox, '');
  ShortcutLabel := NewLabel(WizardForm, ReadyBox, 'Start Menu shortcut:');
  ShortcutLabel.Font.Color := $5F5F5F;
  ShortcutText := NewLabel(WizardForm, ReadyBox, '{#AppName}');
  KeptText := NewLabel(WizardForm, ReadyBox, 'Your settings and usage history are kept.');
end;

procedure InitializeWizard();
begin
  AlignWithTitle();
  ReadyTop := WizardForm.ReadyLabel.Top;
  CreateReadyBox();
  FinishedLabel2 := NewLabel(WizardForm, WizardForm.FinishedLabel.Parent, '');
  // Installing: the status and the bar, not each file's path.
  WizardForm.FilenameLabel.Visible := False;
end;

// Ready: the box of labels where the memo was, as high as its lines (white,
// a 1 px #D0D0D0 frame, 4 px corners, padding 10 × 12 px; labels dark grey,
// their values 16 px in; 8 px between the groups), "Click Install to
// continue." 12 px below it.
procedure LayOutReadyPage();
var
  PadX, PadY, Indent, Gap, Inner, Y: Integer;
begin
  WizardForm.ReadyMemo.Visible := False;
  PadX := ScaleX(12);
  PadY := ScaleY(10);
  Indent := ScaleX(16);
  Gap := ScaleY(8);
  ReadyFrame.SetBounds(WizardForm.ReadyMemo.Left, ReadyTop, WizardForm.ReadyMemo.Width, ScaleY(40));
  ReadyBox.SetBounds(1, 1, ReadyFrame.Width - 2, ScaleY(38));
  Inner := ReadyBox.Width - 2 * PadX;

  Y := PadY;
  PlaceText(LocationLabel, PadX, Y, Inner);
  Y := Y + LocationLabel.Height;
  LocationText.Caption := WrapPath(ExpandConstant('{app}'), Inner - Indent, LocationText.Font);
  PlaceText(LocationText, PadX + Indent, Y, Inner - Indent);
  Y := Y + LocationText.Height + Gap;
  PlaceText(ShortcutLabel, PadX, Y, Inner);
  Y := Y + ShortcutLabel.Height;
  PlaceText(ShortcutText, PadX + Indent, Y, Inner - Indent);
  Y := Y + ShortcutText.Height + Gap;
  PlaceText(KeptText, PadX, Y, Inner);
  Y := Y + KeptText.Height + PadY;

  ReadyBox.Height := Y;
  ReadyFrame.Height := Y + 2;
  RoundCorners(ReadyFrame, ScaleX(4));
  RoundCorners(ReadyBox, ScaleX(3));
  WizardForm.ReadyLabel.Top := ReadyFrame.Top + ReadyFrame.Height + ScaleY(12);
end;

// Finish: the title, 14 px below it the first paragraph, 10 px below that
// the second, 16 px below that "Launch Claude Usage"; each label as high as
// its lines. The Finish button at the far right, where Cancel was.
procedure LayOutFinishedPage();
var
  Left, Width: Integer;
begin
  Left := WizardForm.FinishedLabel.Left;
  Width := WizardForm.FinishedLabel.Width;
  PlaceText(WizardForm.FinishedHeadingLabel, WizardForm.FinishedHeadingLabel.Left,
    WizardForm.FinishedHeadingLabel.Top, WizardForm.FinishedHeadingLabel.Width);
  WizardForm.FinishedLabel.Caption :=
    '{#AppName} is ready and lives in the system tray, next to the clock.';
  PlaceText(WizardForm.FinishedLabel, Left,
    WizardForm.FinishedHeadingLabel.Top + WizardForm.FinishedHeadingLabel.Height + ScaleY(14), Width);
  FinishedLabel2.Font.Assign(WizardForm.FinishedLabel.Font);
  FinishedLabel2.Caption :=
    'Click the tray icon to show or hide the widget. Don''t see it? Check the hidden icons (^) on the taskbar.';
  PlaceText(FinishedLabel2, Left,
    WizardForm.FinishedLabel.Top + WizardForm.FinishedLabel.Height + ScaleY(10), Width);
  WizardForm.RunList.Top := FinishedLabel2.Top + FinishedLabel2.Height + ScaleY(16);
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

// "Cancel the installation?": in place of
// Inno's "Exit Setup?" box. True: leave Setup. Enter, Esc and the window's
// close button keep installing; only "Cancel setup" leaves.
//
// 440 px wide, as high as what it holds: 18 px above the instruction, 6 px
// to the sentence, 20 px below it, then the grey footer with the buttons on
// the right. The labels are measured in the dialog itself, so nothing is
// left empty below the text.
function AskCancel(): Boolean;
var
  Form: TSetupForm;
  Instruction, Text: TNewStaticText;
  Footer: TPanel;
  Line: TBevel;
  CancelSetup, KeepInstalling: TNewButton;
  Pad, Width, FooterHeight, ButtonWidth, ButtonHeight: Integer;
begin
  Form := CreateCustomForm(ScaleX(440), ScaleY(140), True, True);
  try
    Form.Caption := 'Setup - {#AppName}';
    Form.Color := clWindow;
    Pad := ScaleX(22);
    Width := Form.ClientWidth - 2 * Pad;

    // As the main instruction of a Windows task dialog: Segoe UI 12 pt,
    // blue #003E92.
    Instruction := NewLabel(Form, Form, 'Cancel the installation?');
    Instruction.Font.Name := 'Segoe UI';
    Instruction.Font.Size := 12;
    Instruction.Font.Color := $923E00;
    PlaceText(Instruction, Pad, ScaleY(18), Width);
    Text := NewLabel(Form, Form, '{#AppName} hasn''t been installed yet. You can run Setup again anytime.');
    PlaceText(Text, Pad, Instruction.Top + Instruction.Height + ScaleY(6), Width);

    ButtonHeight := WizardForm.CancelButton.Height;
    FooterHeight := ButtonHeight + ScaleY(24);
    Form.ClientHeight := Text.Top + Text.Height + ScaleY(20) + FooterHeight;

    Footer := TPanel.Create(Form);
    Footer.Parent := Form;
    Footer.BevelOuter := bvNone;
    Footer.ParentBackground := False;
    Footer.Color := clBtnFace;
    Footer.SetBounds(0, Form.ClientHeight - FooterHeight, Form.ClientWidth, FooterHeight);
    Line := TBevel.Create(Form);
    Line.Parent := Footer;
    Line.Shape := bsTopLine;
    Line.SetBounds(0, 0, Form.ClientWidth, ScaleY(2));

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
      (FooterHeight - ButtonHeight) div 2, ButtonWidth, ButtonHeight);
    CancelSetup.SetBounds(KeepInstalling.Left - ScaleX(10) - ButtonWidth, KeepInstalling.Top,
      ButtonWidth, ButtonHeight);
    Form.ActiveControl := KeepInstalling;

    // In the middle of the installer's window.
    Form.FlipAndCenterIfNeeded(True, WizardForm, False);
    // The close button gives mrCancel too.
    Result := Form.ShowModal() = mrAbort;
  finally
    Form.Free();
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
