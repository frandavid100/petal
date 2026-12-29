# Instala el paquete de la tienda como lo haría Windows, usa Petal dentro, hace las capturas de la
# ficha y lo desinstala. Solo para máquinas de usar y tirar: acepta un certificado de prueba y
# escribe en el escritorio. Sale de tools/test_msix.ps1 de Leaf.
# Uso: test.ps1 MUESTRAS (los vídeos y sonidos de packaging/samples.sh y las presentaciones de presentation.py)
param([Parameter(Mandatory)][string]$Samples, [string]$Output = "$PSScriptRoot/../../dist/store")
$ErrorActionPreference = 'Stop'
$Output = (Resolve-Path $Output).Path
$Samples = (Resolve-Path $Samples).Path
$info = Get-Content "$Output/package.json" -Raw | ConvertFrom-Json
$logs = Join-Path $Output 'logs'
New-Item $logs -ItemType Directory -Force | Out-Null
$kit = (Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1).FullName
Set-DisplayResolution -Width 1600 -Height 900 -Force -ErrorAction Continue

# Se firma una copia: el paquete para la tienda sigue sin firma.
$signed = Join-Path $env:RUNNER_TEMP 'petal-signed.msix'
Copy-Item "$Output/$($info.file)" $signed -Force
$certificate = New-SelfSignedCertificate -Type Custom -Subject $info.publisher -KeyUsage DigitalSignature `
    -CertStoreLocation Cert:\CurrentUser\My -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
$public = Join-Path $env:RUNNER_TEMP 'petal-test.cer'
Export-Certificate -Cert $certificate -FilePath $public | Out-Null
Import-Certificate -FilePath $public -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
& $kit sign /fd SHA256 /sha1 $certificate.Thumbprint $signed
if ($LASTEXITCODE -ne 0) { throw 'No se ha podido firmar la copia de prueba' }

Import-Module Appx -UseWindowsPowerShell -WarningAction SilentlyContinue
Add-AppxPackage $signed
$installed = Get-AppxPackage $info.identityName
if (!$installed) { throw 'El paquete no está instalado' }
$family = $installed.PackageFamilyName
$app = "$family!Petal"
$program = Join-Path $installed.InstallLocation 'bin\petal.exe'
$private = Join-Path $env:LOCALAPPDATA "Packages\$family\LocalCache\Local\petal"
"Instalado: $($installed.PackageFullName)"

Add-Type -AssemblyName System.Windows.Forms, System.Drawing, System.IO.Compression.FileSystem
Add-Type -TypeDefinition @'
using System; using System.ComponentModel; using System.Runtime.InteropServices;
public static class Shell {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct Info {
    public int size; public uint mask; public IntPtr window; public string verb, file, parameters, directory;
    public int show; public IntPtr instance, list; public string type; public IntPtr key; public uint hotkey;
    public IntPtr icon, process;
  }
  [DllImport("shell32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool ShellExecuteExW(ref Info info);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int how);
  [StructLayout(LayoutKind.Sequential)] struct Rect { public int left, top, right, bottom; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr window);
  public static int[] Place(IntPtr window) { Rect r; GetWindowRect(window, out r); return new[] { r.left, r.top, r.right - r.left, r.bottom - r.top }; }
  public static string Describe(IntPtr window) {
    Rect r, c; GetWindowRect(window, out r); GetClientRect(window, out c);
    return string.Format("maximizada {0}, ventana {1},{2} {3}x{4}, dentro {5}x{6}", IsZoomed(window), r.left, r.top, r.right - r.left, r.bottom - r.top, c.right, c.bottom);
  }
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
  public static void Move(int x, int y) { SetCursorPos(x, y); }
  public static void Click(int x, int y) {
    SetCursorPos(x, y); System.Threading.Thread.Sleep(300);
    mouse_event(2, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60); mouse_event(4, 0, 0, 0, UIntPtr.Zero);
  }
  // Lo mismo que elegir el programa de ese tipo de archivo en «Abrir con».
  public static void OpenWith(string type, string path) {
    Info info = new Info { mask = 1, verb = "open", file = path, type = type, show = 1 };
    info.size = Marshal.SizeOf(info);
    if (!ShellExecuteExW(ref info)) throw new Win32Exception();
  }
}
'@
function Save-Screen([string]$Name) {
    # Sin la barra de tareas.
    $area = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $image = [Drawing.Bitmap]::new($area.Width, $area.Height)
    [Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
    $image.Save("$logs/$Name.png")
    if ($env:VER_CAPTURA) {
        # Los artefactos no se pueden bajar desde los hilos del proyecto; el registro, sí.
        $data = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$logs/$Name.png"))
        for ($i = 0; $i -lt $data.Length; $i += 4000) { "CAPTURA $Name $($data.Substring($i, [Math]::Min(4000, $data.Length - $i)))" | Out-Host }
    }
}
function Wait-For([scriptblock]$Condition, [string]$What, [int]$Seconds = 60) {
    $end = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $end) { $value = & $Condition; if ($value) { return $value }; Start-Sleep -Milliseconds 500 }
    Save-Screen 'fallo'
    throw "No llega: $What"
}
function Send([string]$Keys, [int]$Seconds = 1) { [Windows.Forms.SendKeys]::SendWait($Keys); Start-Sleep $Seconds }
function Find-Window([string]$Title) {
    Get-Process petal -ErrorAction SilentlyContinue |
        Where-Object { $_.MainWindowHandle -ne 0 -and $_.MainWindowTitle -like $Title } | Select-Object -First 1
}
# Ejecuta algo con la identidad y las carpetas propias del paquete.
function Invoke-Inside([string]$Name, [string]$Language, [string]$Arguments) {
    $script = Join-Path $env:RUNNER_TEMP "$Name.cmd"
    Remove-Item "$logs\$Name.exit" -ErrorAction SilentlyContinue
    Set-Content $script -Encoding utf8NoBOM @"
@echo off
chcp 65001 > nul
set PATH=%SystemRoot%\system32;%SystemRoot%
set GSK_RENDERER=cairo
set LANGUAGE=$Language
"$program" $Arguments > "$logs\$Name.log" 2>&1
> "$logs\$Name.exit" echo exit=%ERRORLEVEL%
"@
    Invoke-CommandInDesktopPackage -PackageFamilyName $family -AppId Petal -Command cmd.exe -Args "/c `"$script`"" -PreventBreakaway
}

# 1. Las pruebas de Petal, dentro del paquete.
foreach ($language in 'en', 'es') {
    $folder = Join-Path $env:RUNNER_TEMP "check-$language"
    New-Item $folder -ItemType Directory -Force | Out-Null
    $clips = @("$Samples\h264.mp4") + (Get-ChildItem $Samples -Exclude *.pptx).FullName
    Invoke-Inside "check-$language" $language (@("--check-package `"$folder`"") + ($clips | ForEach-Object { "`"$_`"" }) -join ' ')
    [void](Wait-For { Test-Path "$logs\check-$language.exit" } "las pruebas en $language" 400)
    Start-Sleep 1
    Get-Content "$logs\check-$language.log"
    if (!(Get-Content "$logs\check-$language.log" -Raw).Contains('PETAL_PACKAGE_OK')) { throw 'Petal no pasa sus pruebas dentro del paquete' }
}

# 2. Como lo usa la gente: Windows abre Petal y después le da una presentación.
Start-Process "shell:AppsFolder\$app"
$petal = Wait-For { Find-Window '*' } 'la primera ventana'
if (!$petal.Path.StartsWith($installed.InstallLocation)) { throw "Se ha abierto otro Petal: $($petal.Path)" }
Start-Sleep 5
Save-Screen '1-inicio'

$types = @{}
foreach ($extension in '.pptx', '.ppt', '.potx', '.ppsx', '.pptm', '.pot', '.pps') {
    $names = (Get-Item "HKCU:\Software\Classes\$extension\OpenWithProgids" -ErrorAction SilentlyContinue).Property
    $types[$extension] = $names | Where-Object {
        (Get-ItemProperty "HKCU:\Software\Classes\$_\Application" -ErrorAction SilentlyContinue).AppUserModelID -eq $app } | Select-Object -First 1
    if (!$types[$extension]) { throw "Windows no ofrece Petal para $extension (hay: $names)" }
}
"Windows lo ofrece para: $($types.Keys -join ' ')"
$documents = [Environment]::GetFolderPath('MyDocuments')
$file = Join-Path $documents 'Presentación ñ.pptx'
Copy-Item "$Samples\es.pptx" $file
[Shell]::OpenWith($types['.pptx'], $file)
$window = Wait-For { Find-Window '*Presentaci*' } 'la ventana de la presentación'
Start-Sleep 6
Save-Screen '2-abierta'
Get-Process petal | Select-Object Id, MainWindowTitle | Format-Table | Out-String

# 3. Cambiar el título, esperar la copia de recuperación y guardar con el diálogo de Windows.
[void][Shell]::SetForegroundWindow($window.MainWindowHandle)
Start-Sleep 1
Send '{TAB}'
Send 'Guardado ' 3
Save-Screen '3-cambiada'
[void](Wait-For { Get-ChildItem "$private\recovery\*.deckcraft" -ErrorAction SilentlyContinue } 'la copia de recuperación, en la carpeta del paquete' 60)
Send '^+s' 4
Save-Screen '4-guardar'
$saved = Join-Path $documents 'Copia ñ.pptx'
Set-Clipboard $saved
Send '^v'
Send '{ENTER}'
[void](Wait-For { Test-Path $saved } 'la copia guardada en Documentos')
Start-Sleep 3
Save-Screen '5-guardada'
$zip = [IO.Compression.ZipFile]::OpenRead($saved)
$slide = [IO.StreamReader]::new($zip.GetEntry('ppt/slides/slide1.xml').Open()).ReadToEnd()
$zip.Dispose()
if (!$slide.Contains('Guardado')) { throw 'La copia no tiene el cambio' }
Get-Process petal | Stop-Process -Force
Remove-Item "$private\recovery" -Recurse -Force -ErrorAction SilentlyContinue
"Cambiada y guardada: $saved"

# 4. Las capturas de la ficha, con las presentaciones de ejemplo en cada idioma.
function Open-Example([string]$Language, [string]$Path, [string]$Theme) {
    New-Item $private -ItemType Directory -Force | Out-Null
    Set-Content "$private\preferences.ini" "[interface]`ntheme=$Theme" -Encoding utf8NoBOM
    Invoke-Inside "ficha-$Language-$Theme" $Language "`"$Path`""
    $window = Wait-For { Find-Window "*$([IO.Path]::GetFileNameWithoutExtension($Path))*" } 'la presentación de ejemplo'
    $script:handle = $window.MainWindowHandle
    [void][Shell]::SetForegroundWindow($handle)
    Start-Sleep 3
    if ($Theme -eq 'light') {
        # Como la gente: con dos clics en la cabecera, entre los botones y el título.
        $place = [Shell]::Place($handle)
        $x, $y = ($place[0] + [int]($place[2] * 0.45)), ($place[1] + 40)
        [Shell]::Click($x, $y); Start-Sleep -Milliseconds 80; [Shell]::Click($x, $y)
    } else { [void][Shell]::ShowWindow($handle, 3) }
    Start-Sleep 3
    "Al maximizar: $([Shell]::Describe($handle))"
}
function Close-Example { Get-Process petal | Stop-Process -Force; Start-Sleep 2; Remove-Item "$private\recovery" -Recurse -Force -ErrorAction SilentlyContinue }
foreach ($language in 'en', 'es') {
    $name = @{ en = 'Greener streets'; es = 'Calles verdes' }[$language]
    # Una carpeta corta: la ruta sale debajo del título.
    $folder = @{ en = 'C:\Presentations'; es = 'C:\Presentaciones' }[$language]
    New-Item $folder -ItemType Directory -Force | Out-Null
    $path = Join-Path $folder "$name.pptx"
    Copy-Item "$Samples\$language.pptx" $path
    Open-Example $language $path 'light'
    [Shell]::Click(560, 390); Start-Sleep 1
    [Shell]::Move(1590, 450); Start-Sleep 2
    Save-Screen "ficha-$language-1"
    Send '{ESC}'; Send '{ESC}'; Send '{PGDN}'; Send '{PGDN}' 2
    [Shell]::Click(920, 470); Start-Sleep 1
    [Shell]::Move(1590, 450); Start-Sleep 2
    Save-Screen "ficha-$language-2"
    Send '{ESC}'; Send '{PGUP}' 2
    "Antes de Revisión: $([Shell]::Describe($handle))"
    [Shell]::Click(178, 837); Start-Sleep 5
    "En Revisión: $([Shell]::Describe($handle))"
    [Shell]::Move(1590, 450); Start-Sleep 2
    Save-Screen "ficha-$language-4"
    Close-Example
    Open-Example $language $path 'dark'
    Send '{PGDN}'; Send '{PGDN}'; Send '{PGDN}' 2
    [Shell]::Click(720, 400); Start-Sleep 1; [Shell]::Click(720, 400); Start-Sleep 1
    [Shell]::Move(1590, 450); Start-Sleep 2
    Save-Screen "ficha-$language-3"
    [Shell]::Click(178, 837); Start-Sleep 5
    "En Revisión, maximizada desde fuera: $([Shell]::Describe($handle))"
    Save-Screen "revision-$language"
    Close-Example
}

# 5. Al quitarlo se van el programa y sus datos, y las presentaciones se quedan.
Remove-AppxPackage $installed.PackageFullName
[void](Wait-For { !(Get-AppxPackage $info.identityName) } 'la desinstalación')
if (Test-Path $private) { throw 'Quedan datos de Petal' }
if (!(Test-Path $file) -or !(Test-Path $saved)) { throw 'Se ha borrado una presentación' }
'MSIX_OK'
