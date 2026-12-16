; Velox v1.1.0 — Windows Installer Script (Inno Setup 6)
; Build prerequisite: run `scripts\build-release-bundle.ps1` first so `dist\Velox-v1.1.0-Full-Portable` exists.
; Compile with: "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" scripts\velox-setup.iss

#define MyAppName "Velox"
#define MyAppVersion "1.1.0"
#define MyAppPublisher "Eka Revandi (caidenrev)"
#define MyAppURL "https://github.com/caidenrev/velox"
#define MyAppExeName "velox.exe"
#define SourceDir "..\dist\Velox-v1.1.0-Full-Portable"

[Setup]
AppId={{8D6B4F7A-9C3E-4A2E-9F5B-7E1A4C6D2B10}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName=C:\velox
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\dist
OutputBaseFilename=Velox-Setup-v{#MyAppVersion}
SetupIconFile=..\assets\brand\velox.ico
UninstallDisplayIcon={app}\velox.ico
WizardImageFile=..\assets\brand\velox-wizard-banner.bmp
WizardSmallImageFile=..\assets\brand\velox-wizard-small.bmp
WizardImageStretch=no
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: checkedonce

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\velox.ico"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\velox.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
