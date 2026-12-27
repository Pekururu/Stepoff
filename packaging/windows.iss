; Build with: cargo build --release --locked, then ISCC packaging\windows.iss
;
; Stepoff draws the installer window itself (src/ui/setup.rs). This script
; unpacks stepoff.exe to a temporary folder and runs it with --setup; that
; window then runs this installer again with /VERYSILENT to do the work. The
; wizard below only appears when that window cannot open.
#define AppBinary "..\target\release\stepoff.exe"
#define AppVersion GetStringFileInfo(AppBinary, "ProductVersion")

[Setup]
AppId=Stepoff
AppName=Stepoff
AppVersion={#AppVersion}
AppPublisher=Stepoff contributors
DefaultDirName={localappdata}\Programs\Stepoff
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=stepoff-windows-x86_64-setup
SetupIconFile=..\assets\logo\stepoff.ico
UninstallDisplayIcon={app}\stepoff.exe
; Colors and font follow src/ui/kit.rs. wizard.png is wizard.svg at 534 px wide,
; wizard-small.png is assets/logo/stepoff-mark.svg at 159 px.
WizardStyle=modern dark hidebevels includetitlebar
WizardBackColor=#141718
WizardImageFile=wizard.png
WizardSmallImageFile=wizard-small.png
WizardSmallImageBackColor=none
DisableWelcomePage=no
DisableReadyPage=yes

[LangOptions]
DialogFontName=Inter
WelcomeFontName=Inter SemiBold

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

[Files]
Source: "..\assets\fonts\Inter-Regular.ttf"; Flags: dontcopy
Source: "..\assets\fonts\Inter-SemiBold.ttf"; Flags: dontcopy
Source: "{#AppBinary}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\fonts\*-OFL.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Stepoff"; Filename: "{app}\stepoff.exe"
Name: "{autodesktop}\Stepoff"; Filename: "{app}\stepoff.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\stepoff.exe"; Description: "{cm:LaunchProgram,Stepoff}"; Flags: nowait postinstall skipifsilent

[Code]
const
  FR_PRIVATE = $10;
  UNINSTALL_KEY = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Stepoff_is1';
  ACCENT = $47B5FF; // Colors here are $bbggrr.
  CANVAS = $181714;
  INPUT = $35332D;

var
  NextFace, ProgressTrack, ProgressFill: TPanel;

function AddFontResourceEx(FileName: String; Flags: DWORD; Reserved: Integer): Integer;
  external 'AddFontResourceExW@gdi32.dll stdcall';

procedure LoadFont(const Name: String);
begin
  ExtractTemporaryFile(Name);
  AddFontResourceEx(ExpandConstant('{tmp}\') + Name, FR_PRIVATE, 0);
end;

// Shows Stepoff's own installer window. False when it could not open.
function ShowOwnWindow: Boolean;
var
  Folder, Version: String;
  Code: Integer;
begin
  Folder := '';
  Version := '';
  RegQueryStringValue(HKCU, UNINSTALL_KEY, 'InstallLocation', Folder);
  RegQueryStringValue(HKCU, UNINSTALL_KEY, 'DisplayVersion', Version);
  ExtractTemporaryFile('stepoff.exe');
  Result := Exec(ExpandConstant('{tmp}\stepoff.exe'),
    Format('--setup "%s" "%s" "%s"', [ExpandConstant('{srcexe}'), RemoveBackslash(Folder), Version]),
    '', SW_SHOWNORMAL, ewWaitUntilTerminated, Code) and (Code = 0);
end;

// Runs before the wizard is created. Without the fonts it uses Segoe UI.
function InitializeSetup: Boolean;
begin
  Result := True;
  if WizardSilent then
    Exit;
  if ShowOwnWindow then
    Result := False
  else begin
    LoadFont('Inter-Regular.ttf');
    LoadFont('Inter-SemiBold.ttf');
  end;
end;

// Windows' list of apps opens Stepoff's own uninstaller window. The quiet
// uninstall command stays Inno Setup's.
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    RegWriteStringValue(HKCU, UNINSTALL_KEY, 'UninstallString',
      ExpandConstant('"{app}\stepoff.exe" --uninstall'));
end;

// The dark style's accent is blue and cannot be changed, so panels that ignore
// the style cover the Next button and replace the progress bar.
function ColorPanel(Parent: TWinControl; Color: TColor): TPanel;
begin
  Result := TPanel.Create(WizardForm);
  Result.Parent := Parent;
  Result.StyleElements := [];
  Result.ParentBackground := False;
  Result.BevelOuter := bvNone;
  Result.Color := Color;
end;

procedure NextFaceClick(Sender: TObject);
begin
  if WizardForm.NextButton.Enabled then
    WizardForm.NextButton.OnClick(WizardForm.NextButton);
end;

procedure InitializeWizard;
begin
  NextFace := ColorPanel(WizardForm.NextButton.Parent, ACCENT);
  NextFace.Font.Name := 'Inter SemiBold';
  NextFace.Font.Color := CANVAS;
  NextFace.OnClick := @NextFaceClick;

  WizardForm.ProgressGauge.Visible := False;
  ProgressTrack := ColorPanel(WizardForm.ProgressGauge.Parent, INPUT);
  with WizardForm.ProgressGauge do
    ProgressTrack.SetBounds(Left, Top, Width, ScaleY(6));
  ProgressTrack.Anchors := [akLeft, akTop, akRight];
  ProgressFill := ColorPanel(ProgressTrack, ACCENT);
  ProgressFill.SetBounds(0, 0, 0, ProgressTrack.Height);
end;

procedure CurPageChanged(CurPageID: Integer);
var
  Caption: String;
begin
  Caption := WizardForm.NextButton.Caption;
  StringChangeEx(Caption, '&', '', True);
  NextFace.Caption := Caption;
  with WizardForm.NextButton do
    NextFace.SetBounds(Left, Top, Width, Height);
  NextFace.Visible := WizardForm.NextButton.Visible;
  NextFace.BringToFront;
  // The real button keeps the focus, so Enter and Alt+N still work.
  if WizardForm.NextButton.CanFocus then
    WizardForm.ActiveControl := WizardForm.NextButton;
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
var
  Done: Extended;
  ProgressFile: String;
begin
  if MaxProgress <= 0 then
    Exit;
  Done := 1.0 * CurProgress / MaxProgress;
  ProgressFill.Width := Round(ProgressTrack.Width * Done);
  // Stepoff's own window reads the percentage from here.
  ProgressFile := ExpandConstant('{param:PROGRESSFILE}');
  if ProgressFile <> '' then
    SaveStringToFile(ProgressFile, IntToStr(Round(100 * Done)), False);
end;
