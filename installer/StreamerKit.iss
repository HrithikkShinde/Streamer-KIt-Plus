#define MyAppName "Streamer Kit"
#ifndef MyAppVersion
#define MyAppVersion "0.1.0"
#endif
#define MyAppPublisher "Streamer Kit"
#define MyAppExeName "StreamerKit.exe"

[Setup]
AppId={{8D6B3C7A-9F1E-4A31-9B14-6E2A5C44F901}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
AllowNoIcons=yes
OutputDir=output
OutputBaseFilename=StreamerKit-Setup-{#MyAppVersion}
SetupIconFile=..\src-tauri\icons\icon.ico
InfoBeforeFile=INSTALL_INFO.txt
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=force
RestartApplications=yes
UninstallDisplayIcon={app}\{#MyAppExeName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "installmiccable"; Description: "Install & sync Global Mic (Streamer Kit Mic) virtual cable for Discord, OBS & games (recommended — auto-skips if already installed)"; GroupDescription: "Audio Drivers:"
Name: "installstreamcable"; Description: "Install & sync Stream Audio (Streamer Kit) virtual cable for separated stream output (recommended — auto-skips if already installed)"; GroupDescription: "Audio Drivers:"

[Files]
Source: "..\StreamerKit.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\drivers\*"; DestDir: "{app}\drivers"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\drivers\install_mic_driver.ps1"" -CustomDesc ""Global Mic"" -CustomAdapter ""Streamer Kit Mic"""; Flags: runhidden waituntilterminated; Tasks: installmiccable; StatusMsg: "Installing & syncing 48 kHz Global Mic virtual cable..."
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\drivers\install_stream_driver.ps1"" -CustomDesc ""Stream Audio"" -CustomAdapter ""Streamer Kit"""; Flags: runhidden waituntilterminated; Tasks: installstreamcable; StatusMsg: "Installing & syncing 48 kHz Stream Audio virtual cable..."
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent runasoriginaluser
Filename: "{app}\{#MyAppExeName}"; Flags: nowait skipifnotsilent runasoriginaluser
