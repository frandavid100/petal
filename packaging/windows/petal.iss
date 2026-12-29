; Instalador para el usuario actual, sin permisos de administrador. Como el de Leaf.
#ifndef Version
  #error Falta /DVersion
#endif
[Setup]
AppId=io.github.frandavid100.petal.windows
AppName=Petal
AppVersion={#Version}
AppPublisher=David Prieto
AppPublisherURL=https://github.com/frandavid100/petal
DefaultDirName={localappdata}\Programs\Petal
DefaultGroupName=Petal
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\..\dist
OutputBaseFilename=Petal-{#Version}-x86_64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupIconFile=petal.ico
UninstallDisplayIcon={app}\bin\petal.exe
CloseApplications=yes
LicenseFile=..\..\LICENSE
[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
[InstallDelete]
Type: filesandordirs; Name: "{app}\bin"
Type: filesandordirs; Name: "{app}\lib"
Type: filesandordirs; Name: "{app}\share"
[Files]
Source: "..\..\dist\Petal-{#Version}-x86_64\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
[Icons]
Name: "{group}\Petal"; Filename: "{app}\bin\petal.exe"
Name: "{autodesktop}\Petal"; Filename: "{app}\bin\petal.exe"; Tasks: desktopicon
[Run]
Filename: "{app}\bin\petal.exe"; Description: "{cm:LaunchProgram,Petal}"; Flags: nowait postinstall skipifsilent
