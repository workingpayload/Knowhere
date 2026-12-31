; Built by release.ps1, which defines Version, Stage, Output, AppTitle and AppGuid.
#define Program "Knowhere"

[Setup]
AppId={{{#AppGuid}}
AppName={#AppTitle}
AppVersion={#Version}
AppVerName={#AppTitle} {#Version}
VersionInfoVersion={#Version}
; For this user only, so no administrator is needed, also not for updates.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#Program}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0
; Windows would end the browser without saving. The code below waits instead.
CloseApplications=no
SetupIconFile=app.ico
UninstallDisplayIcon={app}\{#Program}.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; Otherwise the time zone of the computer would change the installer.
TimeStampsInUTC=yes
OutputDir={#Output}
OutputBaseFilename={#Program}-{#Version}-x64-setup
#ifdef Sign
SignTool=release
#endif

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\{#AppTitle}"; Filename: "{app}\{#Program}.exe"

[Run]
Filename: "{app}\{#Program}.exe"; Description: "{cm:LaunchProgram,{#AppTitle}}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\{#Program}.exe"; Parameters: "{code:Profile}"; Flags: nowait; Check: IsUpdate

[Code]
const
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#AppGuid}}_is1';

function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

function Profile(Param: String): String;
begin
  Result := ExpandConstant('{param:PROFILE|}');
  StringChangeEx(Result, '"', '', True);
  if Result <> '' then
    Result := '"--profile=' + Result + '"';
end;

{ An older version has known holes and cannot read newer settings. }
function InitializeSetup: Boolean;
var
  Text: String;
  Installed, Mine: Int64;
begin
  Result := True;
  if RegQueryStringValue(HKCU, UninstallKey, 'DisplayVersion', Text)
    and StrToVersion(Text, Installed) and StrToVersion('{#Version}', Mine)
    and (ComparePackedVersion(Installed, Mine) > 0) then
  begin
    SuppressibleMsgBox('The newer version ' + Text + ' is already installed.', mbError, MB_OK, IDOK);
    Result := False;
  end;
end;

{ Windows allows no changes to the file while a window of any profile is open. }
function InUse: Boolean;
var
  Name: String;
  Stream: TFileStream;
begin
  Result := False;
  Name := ExpandConstant('{app}\{#Program}.dll');
  if FileExists(Name) then
  try
    Stream := TFileStream.Create(Name, fmOpenReadWrite or fmShareExclusive);
    Stream.Free;
  except
    Result := True;
  end;
end;

{ After an update was chosen the browser needs a moment to save and to end. }
function WaitForEnd(Seconds: Integer): Boolean;
var
  Left: Integer;
begin
  repeat
    Left := Seconds * 4;
    while InUse and (Left > 0) do
    begin
      Sleep(250);
      Left := Left - 1;
    end;
    Result := not InUse;
  until Result or (SuppressibleMsgBox(
    'Close all windows of {#AppTitle}, also those of other profiles, and try again.',
    mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Seconds: Integer;
begin
  Seconds := 2;
  if IsUpdate then
    Seconds := 60;
  if not WaitForEnd(Seconds) then
    Result := '{#AppTitle} is still running. Nothing was changed.';
end;

function InitializeUninstall: Boolean;
begin
  Result := WaitForEnd(2);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Base, Data: String;
  Delete: Boolean;
begin
  Base := GetEnv('LOCALAPPDATA');
  if (Step <> usPostUninstall) or (Base = '') then
    Exit;
  Data := Base + '\{#Program}';
  DelTree(Data + '\Updates', True, True, True);
  { Without a user to ask, the data stays unless it was named explicitly. }
  Delete := ExpandConstant('{param:DELETEDATA|0}') = '1';
  if not Delete and not UninstallSilent and DirExists(Data) then
    Delete := MsgBox(
      'Also delete bookmarks, history, open tabs, settings and website data of all profiles?' + #13#10 + #13#10 +
      'This cannot be undone. Downloaded files stay.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
  if Delete then
    DelTree(Data, True, True, True);
end;
