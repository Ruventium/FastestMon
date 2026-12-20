#define AppName "FastestMon"
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#define AppPublisher "FastestMon contributors"
#define AppExeName "FastestMon.exe"
#define SourceRoot AddBackslash(SourcePath) + "..\"

[Setup]
AppId={{A37814B1-0CF2-4D28-A74C-B9BA4652C6C9}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\FastestMon
DefaultGroupName=FastestMon
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesInstallIn64BitMode=x64compatible
ArchitecturesAllowed=x64compatible
OutputDir={#SourceRoot}dist
OutputBaseFilename=FastestMon-{#AppVersion}-windows-x64-setup
UninstallDisplayIcon={app}\FastestMon.exe
SetupIconFile={#SourceRoot}packaging\FastestMon.ico
WizardStyle=modern
VersionInfoVersion={#AppVersion}.0
VersionInfoProductName=FastestMon
VersionInfoDescription=FastestMon Setup
WizardImageFile={#SourceRoot}target\wizard.bmp
WizardImageStretch=yes
DisableWelcomePage=no
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
CloseApplicationsFilter=FastestMon.exe
RestartApplications=no
ChangesEnvironment=no
Uninstallable=yes

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
english.CaptureTask=Enable background FPS capture without elevating the overlay (preview)
russian.CaptureTask=Фоновый захват FPS без повышения прав оверлея (предварительная версия)
english.CaptureFailed=Could not start FastestMon Capture. The regular capture fallback remains available.
russian.CaptureFailed=Не удалось запустить FastestMon Capture. Остаётся доступен обычный резервный захват.
russian.PawnTask=Установить PawnIO для температуры и мощности CPU (интернет, права администратора)
english.PawnTask=Install PawnIO for CPU temperature and power (internet and administrator rights required)
russian.PawnFailed=FastestMon установлен. Не удалось установить PawnIO. Можно установить драйвер позднее с pawnio.eu.
english.PawnFailed=FastestMon is installed. PawnIO could not be installed. You can install it later from pawnio.eu.
russian.PawnDownload=Проверка и загрузка подписанного установщика PawnIO…
english.PawnDownload=Downloading and verifying the signed PawnIO installer…
russian.StartupTask=Запускать FastestMon при входе в Windows
russian.StartupAdminTask=Запускать FastestMon для всех пользователей с правами администратора (без окна UAC)
english.StartupNone=Do not start at sign-in
russian.StartupNone=Не запускать при входе
russian.StartupStandard=Запускать в трее без повышения прав для всех пользователей
english.StartupStandard=Start in the tray for all users without elevation
russian.StartupGroup=Дополнительные параметры:
english.StartupTask=Start FastestMon when I sign in to Windows
english.StartupAdminTask=Start FastestMon for all users as administrator (no UAC prompt)
english.StartupGroup=Additional options:

[Messages]
russian.WelcomeLabel1=Добро пожаловать в FastestMon
russian.WelcomeLabel2=Следите за FPS, временем кадра и памятью процессов в игре.%n%nПосле установки нажмите F10 для настройки оверлея. Alt + F7 переключает профили.
english.WelcomeLabel1=Welcome to FastestMon
english.WelcomeLabel2=Monitor FPS, frame times and per-process memory in game.%n%nUse F10 for settings and Alt + F7 to switch profiles.

[Tasks]
Name: "capture"; Description: "{cm:CaptureTask}"; GroupDescription: "{cm:StartupGroup}"; Flags: unchecked; Check: CanInstallCapture
Name: "pawnio"; Description: "{cm:PawnTask}"; GroupDescription: "{cm:StartupGroup}"; Flags: unchecked dontinheritcheck; Check: OfferPawnIO
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startup"; Description: "{cm:StartupTask}"; GroupDescription: "{cm:StartupGroup}"; Flags: unchecked; Check: not IsAdminInstallMode
Name: "startup_none"; Description: "{cm:StartupNone}"; GroupDescription: "{cm:StartupGroup}"; Flags: exclusive; Check: IsAdminInstallMode
Name: "startup_standard"; Description: "{cm:StartupStandard}"; GroupDescription: "{cm:StartupGroup}"; Flags: unchecked exclusive; Check: IsAdminInstallMode
Name: "startup_admin"; Description: "{cm:StartupAdminTask}"; GroupDescription: "{cm:StartupGroup}"; Flags: unchecked exclusive; Check: IsAdminInstallMode

[Files]
Source: "{#SourceRoot}target\release\FastestMon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}README.ru.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}docs\GUIDE.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "{#SourceRoot}docs\TESTING.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "{#SourceRoot}docs\RESULTS.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "{#SourceRoot}docs\DEVELOPMENT.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "{#SourceRoot}docs\ROADMAP.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "{#SourceRoot}docs\FEATURE_MATRIX.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "{#SourceRoot}SECURITY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}CONTRIBUTING.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\FastestMon"; Filename: "{app}\FastestMon.exe"
Name: "{autodesktop}\FastestMon"; Filename: "{app}\FastestMon.exe"; Tasks: desktopicon
Name: "{userstartup}\FastestMon"; Filename: "{app}\FastestMon.exe"; Parameters: "--startup"; Tasks: startup

Name: "{commonstartup}\FastestMon"; Filename: "{app}\FastestMon.exe"; Parameters: "--startup"; Tasks: startup_standard

[Run]
Filename: "{app}\FastestMon.exe"; Description: "{cm:LaunchProgram,FastestMon}"; Flags: postinstall nowait skipifsilent

[UninstallRun]
Filename: "{sys}\sc.exe"; Parameters: "stop FastestMonCapture"; Flags: runhidden; RunOnceId: "StopFastestMonCapture"; Check: OwnsCapture
Filename: "{sys}\sc.exe"; Parameters: "delete FastestMonCapture"; Flags: runhidden; RunOnceId: "RemoveFastestMonCapture"; Check: OwnsCapture
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""FastestMon"" /F"; Flags: runhidden; RunOnceId: "RemoveFastestMonTask"; Check: IsAdminInstallMode

[Code]
function CanInstallCapture: Boolean;
begin
  Result := IsAdminInstallMode and
    (CompareText(ExpandConstant('{app}'), ExpandConstant('{commonpf64}\FastestMon')) = 0);
end;

function OwnsCapture: Boolean;
var
  Image: String;
begin
  Result := CanInstallCapture and
    RegQueryStringValue(HKLM64, 'SYSTEM\CurrentControlSet\Services\FastestMonCapture', 'ImagePath', Image) and
    (CompareText(Image, ExpandConstant('"{app}\FastestMon.exe" --capture-service')) = 0);
end;

function CaptureCommand(Args: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(ExpandConstant('{sys}\sc.exe'), Args, '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if OwnsCapture then
    CaptureCommand('stop FastestMonCapture');
end;

procedure ConfigureCapture;
begin
  if not CanInstallCapture then Exit;
  if not WizardIsTaskSelected('capture') then begin
    if OwnsCapture then CaptureCommand('delete FastestMonCapture');
    Exit;
  end;
  if not OwnsCapture then begin
    if not CaptureCommand(ExpandConstant('create FastestMonCapture binPath= "\"{app}\FastestMon.exe\" --capture-service" start= auto obj= "NT AUTHORITY\LocalService" DisplayName= "FastestMon Capture"')) then begin
      SuppressibleMsgBox(CustomMessage('CaptureFailed'), mbInformation, MB_OK, IDOK);
      Exit;
    end;
  end;
  if not CaptureCommand('start FastestMonCapture') then
    SuppressibleMsgBox(CustomMessage('CaptureFailed'), mbInformation, MB_OK, IDOK);
end;

function XmlEscape(const Value: String): String;
begin
  Result := Value;
  StringChangeEx(Result, '&', '&amp;', True);
  StringChangeEx(Result, '<', '&lt;', True);
  StringChangeEx(Result, '>', '&gt;', True);
end;

procedure RegisterElevatedStartupTask;
var
  Code: Integer;
  XmlPath, ExePath: String;
  Lines: TArrayOfString;
begin
  if not IsAdminInstallMode or not WizardIsTaskSelected('startup_admin') then Exit;
  ExePath := XmlEscape(ExpandConstant('{app}\FastestMon.exe'));
  XmlPath := ExpandConstant('{tmp}\FastestMon-task.xml');
  SetArrayLength(Lines, 21);
  Lines[0]  := '<?xml version="1.0" encoding="UTF-8"?>';
  Lines[1]  := '<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">';
  Lines[2]  := '  <Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers>';
  Lines[3]  := '  <Principals><Principal id="Author">';
  Lines[4]  := '    <GroupId>S-1-5-32-545</GroupId>';
  Lines[5]  := '    <RunLevel>HighestAvailable</RunLevel>';
  Lines[6]  := '  </Principal></Principals>';
  Lines[7]  := '  <Settings>';
  Lines[8]  := '    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>';
  Lines[9]  := '    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>';
  Lines[10] := '    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>';
  Lines[11] := '    <AllowHardTerminate>false</AllowHardTerminate>';
  Lines[12] := '    <StartWhenAvailable>true</StartWhenAvailable>';
  Lines[13] := '    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>';
  Lines[14] := '    <AllowStartOnDemand>true</AllowStartOnDemand>';
  Lines[15] := '    <Enabled>true</Enabled>';
  Lines[16] := '    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>';
  Lines[17] := '  </Settings>';
  Lines[18] := '  <Actions Context="Author"><Exec>';
  Lines[19] := '    <Command>"' + ExePath + '"</Command>';
  Lines[20] := '    <Arguments>--startup</Arguments></Exec></Actions></Task>';
  if SaveStringsToUTF8File(XmlPath, Lines, False) then
  begin
    Exec(ExpandConstant('{sys}\schtasks.exe'),
      '/Create /TN "FastestMon" /XML "' + XmlPath + '" /F',
      '', SW_HIDE, ewWaitUntilTerminated, Code);
    DeleteFile(XmlPath);
  end;
end;

// Keep the system driver independent from the per-user monitor. Never install
// it in silent mode or inherit consent from an earlier installation.
function OfferPawnIO: Boolean;
begin
  Result := not WizardSilent and
    not RegKeyExists(HKLM64, 'SYSTEM\CurrentControlSet\Services\PawnIO') and
    not FileExists(ExpandConstant('{pf64}\PawnIO\PawnIOLib.dll'));
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
  Exe: String;
begin
  if CurStep <> ssPostInstall then Exit;
  ConfigureCapture;
  RegisterElevatedStartupTask;
  if WizardSilent then Exit;
  if not WizardIsTaskSelected('pawnio') or not OfferPawnIO then Exit;
  try
    WizardForm.StatusLabel.Caption := CustomMessage('PawnDownload');
    DownloadTemporaryFile(
      'https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe',
      'PawnIO_setup.exe',
      '1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032', nil);
    Exe := ExpandConstant('{tmp}\PawnIO_setup.exe');
    if not ShellExec('runas', Exe, '', ExpandConstant('{tmp}'), SW_SHOWNORMAL,
                     ewWaitUntilTerminated, Code) or (Code <> 0) then
      MsgBox(CustomMessage('PawnFailed'), mbInformation, MB_OK);
  except
    MsgBox(CustomMessage('PawnFailed'), mbInformation, MB_OK);
  end;
end;
