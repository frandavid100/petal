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
ChangesAssociations=yes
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
[CustomMessages]
english.Presentation=PowerPoint presentation
spanish.Presentation=Presentación de PowerPoint
; Petal sale en «Abrir con» del Explorador y en las aplicaciones predeterminadas de Windows, sin
; quitarle el sitio a la que ya abra esos archivos. Son los mismos de `package.py` en Mac.
#define Program "io.github.frandavid100.petal"
[Registry]
Root: HKA; Subkey: "Software\Classes\{#Program}"; ValueType: string; ValueData: "{cm:Presentation}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\{#Program}\DefaultIcon"; ValueType: string; ValueData: "{app}\bin\petal.exe,0"
Root: HKA; Subkey: "Software\Classes\{#Program}\shell\open"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "Petal"
Root: HKA; Subkey: "Software\Classes\{#Program}\shell\open\command"; ValueType: string; ValueData: """{app}\bin\petal.exe"" ""%1"""
Root: HKA; Subkey: "Software\Petal"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Petal\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Petal"
Root: HKA; Subkey: "Software\Petal\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Petal"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Petal"; ValueData: "Software\Petal\Capabilities"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.pptx\OpenWithProgids"; ValueType: string; ValueName: "{#Program}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Petal\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pptx"; ValueData: "{#Program}"
Root: HKA; Subkey: "Software\Classes\.potx\OpenWithProgids"; ValueType: string; ValueName: "{#Program}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Petal\Capabilities\FileAssociations"; ValueType: string; ValueName: ".potx"; ValueData: "{#Program}"
Root: HKA; Subkey: "Software\Classes\.ppsx\OpenWithProgids"; ValueType: string; ValueName: "{#Program}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Petal\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ppsx"; ValueData: "{#Program}"
Root: HKA; Subkey: "Software\Classes\.pptm\OpenWithProgids"; ValueType: string; ValueName: "{#Program}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Petal\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pptm"; ValueData: "{#Program}"
Root: HKA; Subkey: "Software\Classes\.ppt\OpenWithProgids"; ValueType: string; ValueName: "{#Program}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Petal\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ppt"; ValueData: "{#Program}"
Root: HKA; Subkey: "Software\Classes\.pot\OpenWithProgids"; ValueType: string; ValueName: "{#Program}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Petal\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pot"; ValueData: "{#Program}"
Root: HKA; Subkey: "Software\Classes\.pps\OpenWithProgids"; ValueType: string; ValueName: "{#Program}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Petal\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pps"; ValueData: "{#Program}"
[Run]
Filename: "{app}\bin\petal.exe"; Description: "{cm:LaunchProgram,Petal}"; Flags: nowait postinstall skipifsilent
