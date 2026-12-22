; The installer, for one user and without administrator rights. Built with
;   iscc /DVersion=0.1.0 installer\setup.iss
; after `cargo build --release`.

#ifndef Version
  #error Give the version with /DVersion=…
#endif
#ifndef Exe
  #define Exe "..\target\release\model-launcher.exe"
#endif

; /DTest makes one that stands beside the real app, to try out updating with a
; debug build that has MODEL_LAUNCHER_HOME set.
#ifdef Test
  #define Name "Model Launcher Test"
  #define Id "B1D5C0F4-0E0C-4B55-9E55-2C1D3A1F7E10"
  #define Internal "ModelLauncher.Test"
#else
  #define Name "Model Launcher"
  #define Id "6E0B6C6B-3C1F-4D0B-9B8B-6A5E1C6F7D21"
  #define Internal "ModelLauncher"
#endif

[Setup]
AppId={{{#Id}}
AppName={#Name}
AppVersion={#Version}
AppPublisher=F3NN3X
AppPublisherURL=https://github.com/F3NN3X/model-launcher
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile=..\LICENSE
SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\model-launcher.exe
OutputDir=..\target\installer
OutputBaseFilename=model-launcher-{#Version}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; The app lives in the tray and stops its server first, so it is waited for
; below instead of being closed.
CloseApplications=no

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "model-launcher.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\model-launcher.exe"

[Run]
Filename: "{app}\model-launcher.exe"; Description: "Start Model Launcher"; Flags: nowait postinstall

[Registry]
; "Start with Windows", which the app itself switches on.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "{#Internal}"; Flags: uninsdeletevalue dontcreatekey

[Code]
const
  AppMutex = 'Local\{#Internal}.Instance';

{ An update is started by the app, which then stops its server and ends. }
function AppHasEnded(Seconds: Integer): Boolean;
var
  Waited: Integer;
begin
  Waited := 0;
  while CheckForMutexes(AppMutex) and (Waited < Seconds * 4) do begin
    Sleep(250);
    Waited := Waited + 1;
  end;
  Result := not CheckForMutexes(AppMutex);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not AppHasEnded(60) then
    Result := 'Model Launcher is still running. Quit it from its icon in the tray, then try again.';
end;

function InitializeUninstall(): Boolean;
begin
  Result := AppHasEnded(2);
  if not Result then
    SuppressibleMsgBox('Model Launcher is still running. Quit it from its icon in the tray, then try again.',
      mbError, MB_OK, IDOK);
end;
