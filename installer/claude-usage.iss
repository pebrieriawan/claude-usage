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
; Pages and texts: a 1 px #D9D9D9 line the window's width below the header of
; the pages that have one, each page starting 16 px below it; Ready to install
; (a white two-column table in place of the grey ReadyMemo), Installing
; (status, bar and a grey note), Finish ("You're all set", three paragraphs, the Finish button
; where Cancel was), and a Cancel dialog of our own whose default is "Keep
; installing" (TaskDialogMsgBox cannot pick its default button in Inno
; Setup 6.7). Inno's own wizard pictures stay. Every size goes through
; ScaleX / ScaleY, and text heights are measured, not fixed, so the spacing
; is the same at every DPI. Setup's /LOG says whether the Ready page fits
; and where the Finish page's lines are.

#define AppName "Claude Usage"
#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#ifndef BuildDir
  #define BuildDir "..\target\release"
#endif
#define AppExe "claude-usage.exe"
#define BridgeExe "claude-usage-bridge.exe"

; Ready page, "Disk space": what lands in {app} (the two exes and the
; uninstaller, which is Inno's Setup.e32), in MB with one decimal ("16.8"),
; taken when the installer is built.
#define BuiltSize(str Name) FileSize(AddBackslash(SourcePath) + BuildDir + "\" + Name)
#if BuiltSize(AppExe) < 0 || BuiltSize(BridgeExe) < 0
  #error The release exes are missing: build them first (scripts\build-installer.ps1).
#endif
#define InstalledBytes BuiltSize(AppExe) + BuiltSize(BridgeExe) + FileSize(CompilerPath + "Setup.e32")
#define DiskTenths (InstalledBytes * 10 + 524288) / 1048576
#define DiskMB Str(DiskTenths / 10) + "." + Str(DiskTenths % 10)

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
; Window titles: "Claude Usage Setup", no version, for Setup and
; its message boxes; "Uninstall Claude Usage" for the uninstaller's window
; and its message boxes (the confirmation, Disconnect).
SetupAppTitle={#AppName} Setup
SetupWindowTitle={#AppName} Setup
UninstallAppTitle=Uninstall {#AppName}
UninstallAppFullTitle=Uninstall {#AppName}
WizardReady=Ready to install
ReadyLabel1=[name] will be installed with these settings.
ReadyLabel2a=Click Install to continue.
ReadyLabel2b=Click Install to continue.
InstallingLabel=Please wait while [name] is installed.
FinishedHeadingLabel=You're all set
FinishedLabelNoIcons=[name] is ready and lives in the system tray, next to the clock.%n%nClick the tray icon to show or hide the widget. Don't see it? Check the hidden icons (^) on the taskbar.%n%nYou can open [name] anytime from the Start menu.
FinishedLabel=[name] is ready and lives in the system tray, next to the clock.%n%nClick the tray icon to show or hide the widget. Don't see it? Check the hidden icons (^) on the taskbar.%n%nYou can open [name] anytime from the Start menu.

[Files]
Source: "{#BuildDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\{#BridgeExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"

[Run]
Filename: "{app}\{#AppExe}"; Description: "Launch {#AppName}"; Flags: postinstall nowait skipifsilent

[Code]
var
  // Ready: a 1 px #D0D0D0 frame (the outer panel) around a white panel
  // holding the table, a 1 px #E5E5E5 rule (a panel too) and a last line.
  ReadyFrame, ReadyBox, ReadyRule: TPanel;
  LocationLabel, LocationText, ShortcutLabel, ShortcutText, VersionLabel, VersionText,
    DiskLabel, DiskText, KeptText: TNewStaticText;
  // The 1 px line below the header (Bevel1 does not show).
  HeaderLine: TPanel;
  // Installing: the grey note below the bar.
  InstallingNote: TNewStaticText;
  // Finish: the three paragraphs, in place of FinishedLabel.
  FinishedTexts: array[0..2] of TNewStaticText;
  // The Cancel dialog's client size, kept when it is shown.
  CancelWidth, CancelHeight: Integer;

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

// The header's line: 1 px #D9D9D9, the window's width, right
// below the header (title, text and the small picture on the right). It is on
// the inner pages, the ones with a header, so not on Finish. The pages start
// 16 px below it: the inner notebook is moved there, its bottom kept.
procedure CreateHeaderLine();
var
  Header: TControl;
  Top, Bottom: Integer;
begin
  Header := WizardForm.MainPanel;
  WizardForm.Bevel1.Visible := False;
  HeaderLine := TPanel.Create(WizardForm);
  HeaderLine.Parent := WizardForm.InnerPage;
  HeaderLine.BevelOuter := bvNone;
  HeaderLine.ParentBackground := False;
  HeaderLine.Color := $D9D9D9;
  HeaderLine.SetBounds(0, Header.Top + Header.Height, WizardForm.InnerPage.ClientWidth, 1);
  HeaderLine.Anchors := [akLeft, akTop, akRight];
  HeaderLine.BringToFront();

  Bottom := WizardForm.InnerNotebook.Top + WizardForm.InnerNotebook.Height;
  Top := HeaderLine.Top + HeaderLine.Height + ScaleY(16);
  Log(Format('Header line at %d, the pages start at %d (Inno: %d).', [
    HeaderLine.Top, Top, WizardForm.InnerNotebook.Top]));
  WizardForm.InnerNotebook.Top := Top;
  WizardForm.InnerNotebook.Height := Bottom - Top;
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

// How high `Caption` is in `Font`, wrapped at `Width`.
function TextHeight(const Caption: String; Font: TFont; Width: Integer): Integer;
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
    Text.Caption := Caption;
    Text.SetBounds(0, 0, Width, ScaleY(8));
    Text.AdjustHeight();
    Result := Text.Height;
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

// A dark grey label of the Ready table's first column.
function NewRowLabel(const Caption: String): TNewStaticText;
begin
  Result := NewLabel(WizardForm, ReadyBox, Caption);
  Result.Font.Color := $5F5F5F;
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
  LocationLabel := NewRowLabel('Install location');
  LocationText := NewLabel(WizardForm, ReadyBox, '');
  ShortcutLabel := NewRowLabel('Start Menu shortcut');
  ShortcutText := NewLabel(WizardForm, ReadyBox, '{#AppName}');
  VersionLabel := NewRowLabel('Version');
  VersionText := NewLabel(WizardForm, ReadyBox, '{#AppVersion}');
  DiskLabel := NewRowLabel('Disk space');
  DiskText := NewLabel(WizardForm, ReadyBox, '{#DiskMB} MB');
  ReadyRule := TPanel.Create(WizardForm);
  ReadyRule.Parent := ReadyBox;
  ReadyRule.BevelOuter := bvNone;
  ReadyRule.ParentBackground := False;
  ReadyRule.Color := $E5E5E5;
  KeptText := NewLabel(WizardForm, ReadyBox, 'Your settings and usage history are kept.');
end;

procedure InitializeWizard();
var
  I: Integer;
begin
  AlignWithTitle();
  CreateHeaderLine();
  CreateReadyBox();
  InstallingNote := NewLabel(WizardForm, WizardForm.ProgressGauge.Parent,
    'This only takes a few seconds. Your settings and usage history are kept.');
  InstallingNote.Font.Color := $5F5F5F;
  FinishedTexts[0] := NewLabel(WizardForm, WizardForm.FinishedLabel.Parent,
    '{#AppName} is ready and lives in the system tray, next to the clock.');
  FinishedTexts[1] := NewLabel(WizardForm, WizardForm.FinishedLabel.Parent,
    'Click the tray icon to show or hide the widget. Don''t see it? Check the hidden icons (^) on the taskbar.');
  FinishedTexts[2] := NewLabel(WizardForm, WizardForm.FinishedLabel.Parent,
    'You can open {#AppName} anytime from the Start menu.');
  for I := 0 to 2 do
    FinishedTexts[I].Font.Assign(WizardForm.FinishedLabel.Font);
  // Installing: the status and the bar, not each file's path.
  WizardForm.FilenameLabel.Visible := False;
end;

// A row of the Ready table: the label in the first column (`Left` to
// `ValueLeft`), the value from `ValueLeft` to `Right`, both from `Top`.
// Returns the row's height, its higher cell's.
function PlaceRow(Name, Value: TNewStaticText; Left, ValueLeft, Right, Top: Integer): Integer;
begin
  PlaceText(Name, Left, Top, ValueLeft - Left);
  PlaceText(Value, ValueLeft, Top, Right - ValueLeft);
  Result := Name.Height;
  if Value.Height > Result then
    Result := Value.Height;
end;

// Ready: the box at the page's top, 16 px below the header's
// line, as high as its lines:
// white, a 1 px #D0D0D0 frame, 4 px corners, padding 12 x 14 px; a table of
// two columns, the labels dark grey in a column 132 px wide, 6 px between
// the rows; 10 px below it a 1 px #E5E5E5 rule, 10 px below that "Your
// settings and usage history are kept.". "Click Install to continue." 18 px
// below the box. All of it within the page, which the log says (it is not
// made to fit: no smaller font).
procedure LayOutReadyPage();
var
  PadX, PadY, RowGap, Left, ValueLeft, Right, Y: Integer;
begin
  WizardForm.ReadyMemo.Visible := False;
  PadX := ScaleX(14);
  PadY := ScaleY(12);
  RowGap := ScaleY(6);
  ReadyFrame.SetBounds(WizardForm.ReadyMemo.Left, 0, WizardForm.ReadyMemo.Width, ScaleY(40));
  ReadyBox.SetBounds(1, 1, ReadyFrame.Width - 2, ScaleY(38));
  Left := PadX;
  ValueLeft := PadX + ScaleX(132);
  Right := ReadyBox.Width - PadX;

  Y := PadY;
  LocationText.Caption := WrapPath(ExpandConstant('{app}'), Right - ValueLeft, LocationText.Font);
  Y := Y + PlaceRow(LocationLabel, LocationText, Left, ValueLeft, Right, Y) + RowGap;
  Y := Y + PlaceRow(ShortcutLabel, ShortcutText, Left, ValueLeft, Right, Y) + RowGap;
  Y := Y + PlaceRow(VersionLabel, VersionText, Left, ValueLeft, Right, Y) + RowGap;
  Y := Y + PlaceRow(DiskLabel, DiskText, Left, ValueLeft, Right, Y) + ScaleY(10);
  ReadyRule.SetBounds(Left, Y, Right - Left, 1);
  Y := Y + 1 + ScaleY(10);
  PlaceText(KeptText, Left, Y, Right - Left);
  Y := Y + KeptText.Height + PadY;

  ReadyBox.Height := Y;
  ReadyFrame.Height := Y + 2;
  RoundCorners(ReadyFrame, ScaleX(4));
  RoundCorners(ReadyBox, ScaleX(3));

  PlaceText(WizardForm.ReadyLabel, ReadyFrame.Left, ReadyFrame.Top + ReadyFrame.Height + ScaleY(18),
    ReadyFrame.Width);

  Y := WizardForm.ReadyLabel.Top + WizardForm.ReadyLabel.Height;
  if Y <= WizardForm.InnerNotebook.Height then
    Log(Format('Ready page fits: content ends at %d of %d px.', [Y, WizardForm.InnerNotebook.Height]))
  else
    Log(Format('Ready page does NOT fit: content ends at %d, the page is %d px high.', [
      Y, WizardForm.InnerNotebook.Height]));
end;

// Installing: the status at the page's top, 16 px below the
// header's line, the bar 8 px below the status, the grey note 12 px below
// the bar.
procedure LayOutInstallingPage();
var
  Status, Bar: TControl;
begin
  WizardForm.FilenameLabel.Visible := False;
  Status := WizardForm.StatusLabel;
  Bar := WizardForm.ProgressGauge;
  Status.Top := 0;
  Bar.Top := Status.Top + Status.Height + ScaleY(8);
  PlaceText(InstallingNote, Bar.Left, Bar.Top + Bar.Height + ScaleY(12), Bar.Width);
end;

// Finish: the title, 14 px below its text the first paragraph
// (not Inno's gap of about 45 px), 10 px between the paragraphs, 16 px below
// the third "Launch Claude Usage"; the title and each paragraph as high as
// their lines. The paragraphs are labels of our own in place of
// FinishedLabel, which is hidden. The Finish button at the far right, where
// Cancel was.
procedure LayOutFinishedPage();
var
  Heading: TNewStaticText;
  Left, Width, Y, I: Integer;
begin
  Heading := WizardForm.FinishedHeadingLabel;
  Left := WizardForm.FinishedLabel.Left;
  Width := WizardForm.FinishedLabel.Width;
  WizardForm.FinishedLabel.Visible := False;
  Heading.Height := TextHeight(Heading.Caption, Heading.Font, Heading.Width);
  Y := Heading.Top + Heading.Height + ScaleY(14);
  for I := 0 to 2 do
  begin
    if I > 0 then
      Y := Y + ScaleY(10);
    PlaceText(FinishedTexts[I], Left, Y, Width);
    Y := Y + FinishedTexts[I].Height;
  end;
  WizardForm.RunList.Top := Y + ScaleY(16);
  WizardForm.NextButton.Left := WizardForm.CancelButton.Left + WizardForm.CancelButton.Width -
    WizardForm.NextButton.Width;
  Log(Format('Finish page: title %d to %d, paragraphs at %d, %d, %d, launch box at %d.', [
    Heading.Top, Heading.Top + Heading.Height, FinishedTexts[0].Top, FinishedTexts[1].Top,
    FinishedTexts[2].Top, WizardForm.RunList.Top]));
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpReady then
    LayOutReadyPage()
  else if CurPageID = wpInstalling then
    LayOutInstallingPage()
  else if CurPageID = wpFinished then
    LayOutFinishedPage();
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
begin
  WizardForm.FilenameLabel.Visible := False;
end;

// Just before the Cancel dialog shows: if anything gave it another size
// since it was laid out, back to its own, again in the middle of the
// installer.
procedure CancelFormShow(Sender: TObject);
var
  Form: TSetupForm;
begin
  Form := TSetupForm(Sender);
  if (Form.ClientWidth <> CancelWidth) or (Form.ClientHeight <> CancelHeight) then
  begin
    Form.ClientWidth := CancelWidth;
    Form.ClientHeight := CancelHeight;
    Form.FlipAndCenterIfNeeded(True, WizardForm, False);
  end;
end;

// "Cancel the installation?": in place of
// Inno's "Exit Setup?" box. True: leave Setup. Enter, Esc and the window's
// close button keep installing; only "Cancel setup" leaves.
//
// 440 px wide, as high as what it holds: 18 px above the instruction, 6 px
// to the sentence, 20 px below it, then the grey footer with the buttons on
// the right. The labels are measured in the dialog itself, so nothing is
// left empty below the text.
//
// The client size is set after CreateCustomForm, width and height alike:
// the size passed to CreateCustomForm is not kept as it is (the dialog came
// out about 785 px wide at 125 % instead of 550, while the height, set
// afterwards, was right), and is set again on show if it changed.
function AskCancel(): Boolean;
var
  Form: TSetupForm;
  Instruction, Text: TNewStaticText;
  Footer: TPanel;
  Line: TBevel;
  CancelSetup, KeepInstalling: TNewButton;
  Pad, Width, FooterHeight, ButtonWidth, ButtonHeight: Integer;
begin
  CancelWidth := ScaleX(440);
  // Neither size may grow with WizardSizePercent.
  Form := CreateCustomForm(CancelWidth, ScaleY(140), True, True);
  try
    Form.ClientWidth := CancelWidth;
    Form.Caption := '{#AppName} Setup';
    Form.Color := clWindow;
    Pad := ScaleX(22);
    Width := CancelWidth - 2 * Pad;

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
    CancelHeight := Text.Top + Text.Height + ScaleY(20) + FooterHeight;
    Form.ClientHeight := CancelHeight;

    Footer := TPanel.Create(Form);
    Footer.Parent := Form;
    Footer.BevelOuter := bvNone;
    Footer.ParentBackground := False;
    Footer.Color := clBtnFace;
    Footer.SetBounds(0, CancelHeight - FooterHeight, CancelWidth, FooterHeight);
    Line := TBevel.Create(Form);
    Line.Parent := Footer;
    Line.Shape := bsTopLine;
    Line.SetBounds(0, 0, CancelWidth, ScaleY(2));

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
    KeepInstalling.SetBounds(CancelWidth - ScaleX(14) - ButtonWidth,
      (FooterHeight - ButtonHeight) div 2, ButtonWidth, ButtonHeight);
    CancelSetup.SetBounds(KeepInstalling.Left - ScaleX(10) - ButtonWidth, KeepInstalling.Top,
      ButtonWidth, ButtonHeight);
    Form.ActiveControl := KeepInstalling;

    // In the middle of the installer's window.
    Form.FlipAndCenterIfNeeded(True, WizardForm, False);
    Form.OnShow := @CancelFormShow;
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
