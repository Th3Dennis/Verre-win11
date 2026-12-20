; Build with: iscc /DAppVersion=0.1.0 installer\verre.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6F1C2B8E-4D3A-4E8B-9C57-2A9D1E7B5F30}
AppName=Verre
AppVersion={#AppVersion}
AppPublisher=Verre contributors
AppPublisherURL=https://github.com/Th3Dennis/Verre-win11
DefaultDirName={localappdata}\Programs\Verre
DefaultGroupName=Verre
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22621
OutputDir=..\target\installer
OutputBaseFilename=verre-setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\verre.exe
UninstallDisplayName=Verre
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: autostart; Description: "Start Verre when I sign in"

[Files]
Source: "..\target\release\verre.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Verre"; Filename: "{app}\verre.exe"
Name: "{autoprograms}\Verre Settings"; Filename: "{app}\verre.exe"; Parameters: "--settings"
Name: "{autoprograms}\Restore Windows taskbar"; Filename: "{app}\verre.exe"; Parameters: "--restore"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Verre"; ValueData: """{app}\verre.exe"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\verre.exe"; Description: "Start Verre now"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\verre.exe"; Parameters: "--uninstall"; RunOnceId: "PrepareUninstall"; Flags: waituntilterminated runhidden

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Exe: String;
  Code: Integer;
begin
  Exe := ExpandConstant('{app}\verre.exe');
  if FileExists(Exe) then
    Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;
