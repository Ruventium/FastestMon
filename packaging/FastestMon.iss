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
DefaultDirName={localappdata}\Programs\FastestMon
DefaultGroupName=FastestMon
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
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
russian.PawnTask=Установить PawnIO для температуры и мощности CPU (интернет, права администратора)
english.PawnTask=Install PawnIO for CPU temperature and power (internet and administrator rights required)
russian.PawnFailed=FastestMon установлен. Не удалось установить PawnIO. Можно установить драйвер позднее с pawnio.eu.
english.PawnFailed=FastestMon is installed. PawnIO could not be installed. You can install it later from pawnio.eu.
russian.PawnDownload=Проверка и загрузка подписанного установщика PawnIO…
english.PawnDownload=Downloading and verifying the signed PawnIO installer…
russian.StartupTask=Запускать FastestMon при входе в Windows
russian.StartupGroup=Дополнительные параметры:
english.StartupTask=Start FastestMon when I sign in to Windows
english.StartupGroup=Additional options:

[Messages]
russian.WelcomeLabel1=Добро пожаловать в FastestMon
russian.WelcomeLabel2=Следите за FPS, временем кадра и памятью процессов в игре.%n%nПосле установки нажмите F10 для настройки оверлея. Alt + F7 переключает профили.%n%nПриложение установится для текущего пользователя.
english.WelcomeLabel1=Welcome to FastestMon
english.WelcomeLabel2=Monitor FPS, frame times and per-process memory in game.%n%nUse F10 for settings and Alt + F7 to switch profiles.%n%nSetup installs FastestMon for the current user.

[Tasks]
Name: "pawnio"; Description: "{cm:PawnTask}"; GroupDescription: "{cm:StartupGroup}"; Flags: unchecked dontinheritcheck; Check: OfferPawnIO
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startup"; Description: "{cm:StartupTask}"; GroupDescription: "{cm:StartupGroup}"; Flags: unchecked

[Files]
Source: "{#SourceRoot}target\release\FastestMon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}README.ru.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}GUIDE.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}TESTING.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}RESULTS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}DEVELOPMENT.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}ROADMAP.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}FEATURE_MATRIX.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}SECURITY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}CONTRIBUTING.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\FastestMon"; Filename: "{app}\FastestMon.exe"
Name: "{autodesktop}\FastestMon"; Filename: "{app}\FastestMon.exe"; Tasks: desktopicon
Name: "{userstartup}\FastestMon"; Filename: "{app}\FastestMon.exe"; Tasks: startup

[Run]
Filename: "{app}\FastestMon.exe"; Description: "{cm:LaunchProgram,FastestMon}"; Flags: postinstall nowait skipifsilent

[Code]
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
  if (CurStep <> ssPostInstall) or WizardSilent then Exit;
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
