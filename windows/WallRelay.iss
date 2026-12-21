#ifdef NativeArm64
#define ExePath "..\dist\arm64\WallRelay.exe"
#else
#define ExePath "..\dist\WallRelay.exe"
#endif
#define AppVersion GetFileVersion(ExePath)
[Setup]
AppId=Prem-Tomar.WallRelay
AppName=WallRelay
AppVersion={#AppVersion}
AppPublisher=Prem Tomar
AppPublisherURL=https://github.com/Prem-Tomar/wall-relay
DefaultDirName={localappdata}\Programs\WallRelay
PrivilegesRequired=lowest
#ifdef NativeArm64
ArchitecturesAllowed=arm64
MinVersion=10.0.22000
OutputBaseFilename=WallRelay-Setup-arm64
#else
ArchitecturesAllowed=x64compatible
MinVersion=10.0
OutputBaseFilename=WallRelay-Setup
#endif
UninstallDisplayIcon={app}\WallRelay.exe
OutputDir=..\dist
SetupIconFile=..\target\WallRelay.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
DisableProgramGroupPage=yes
DisableDirPage=no
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: "startmenu"; Description: "Add WallRelay to the Start menu"; GroupDescription: "Shortcuts"
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts"; Flags: unchecked
Name: "startup"; Description: "Start WallRelay when I sign in"; GroupDescription: "Startup"; Flags: unchecked

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\WallRelay"; Filename: "{app}\WallRelay.exe"; Tasks: startmenu
Name: "{userdesktop}\WallRelay"; Filename: "{app}\WallRelay.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WallRelay"; ValueData: """{app}\WallRelay.exe"" --background"; Tasks: startup

[Run]
Filename: "{app}\WallRelay.exe"; Description: "Launch WallRelay"; Flags: nowait postinstall skipifsilent

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Command: String;
begin
  if (CurUninstallStep = usUninstall) and
     RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'WallRelay', Command) and
     (CompareText(Command, ExpandConstant('"{app}\WallRelay.exe" --background')) = 0) then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'WallRelay');
end;
