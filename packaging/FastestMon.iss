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
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startup"; Description: "{cm:StartupTask}"; GroupDescription: "{cm:StartupGroup}"; Flags: unchecked

[Files]
Source: "{#SourceRoot}target\release\FastestMon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}ROADMAP.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}CONTRIBUTING.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\FastestMon"; Filename: "{app}\FastestMon.exe"
Name: "{autodesktop}\FastestMon"; Filename: "{app}\FastestMon.exe"; Tasks: desktopicon
Name: "{userstartup}\FastestMon"; Filename: "{app}\FastestMon.exe"; Tasks: startup

[Run]
Filename: "{app}\FastestMon.exe"; Description: "{cm:LaunchProgram,FastestMon}"; Flags: postinstall nowait skipifsilent
