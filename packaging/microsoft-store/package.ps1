# Envuelve en un MSIX para la Microsoft Store el ZIP de Windows que ya ha pasado las pruebas.
# No recompila ni firma: la tienda firma lo que publica. Sale de tools/package_msix.ps1 de Leaf.
param(
    [Parameter(Mandatory)][string]$Portable,
    [string]$Output = "$PSScriptRoot/../../dist/store"
)
$ErrorActionPreference = 'Stop'
$id = Get-Content "$PSScriptRoot/identity.json" -Raw | ConvertFrom-Json
$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (!$kit) { throw 'Falta el SDK de Windows' }
$kit = $kit.DirectoryName
function Invoke-Kit([string]$Tool, [string[]]$Arguments) {
    $log = & "$kit\$Tool" @Arguments 2>&1
    if ($LASTEXITCODE -ne 0) { $log | Select-Object -Last 40 | Out-Host; throw "Falla $Tool" }
}

New-Item $Output -ItemType Directory -Force | Out-Null
$Output = (Resolve-Path $Output).Path
$work = Join-Path $Output 'work'
if (Test-Path $work) { Remove-Item $work -Recurse -Force }
Expand-Archive $Portable "$work/unpacked"
$stage = (Get-ChildItem "$work/unpacked" -Directory | Select-Object -First 1).FullName
$build = Get-Content "$stage/BUILD.json" -Raw | ConvertFrom-Json
$petal = $build.version

# La tienda pide cuatro números que siempre suban, el primero distinto de 0 y el último 0.
# 0.1.0-alpha.3-windows.1 es 1.0.31.0, y 0.1.0-beta.1-windows.1, 1.0.10011.0. Como en Leaf.
if ($petal -notmatch '^0\.1\.0-(alpha|beta)\.(\d+)-windows\.(\d)$') { throw "Falta decidir la versión de tienda de $petal" }
$number = [int]$Matches[2] * 10 + [int]$Matches[3]
if ($Matches[1] -eq 'beta') { $number += 10000 }
$version = "1.0.$number.0"

$manifest = Get-Content "$PSScriptRoot/AppxManifest.xml.in" -Raw
$values = @{ IDENTITY_NAME = $id.identityName; PUBLISHER = $id.publisher; VERSION = $version
    DISPLAY_NAME = $id.displayName; PUBLISHER_DISPLAY_NAME = $id.publisherDisplayName }
foreach ($key in $values.Keys) {
    $manifest = $manifest.Replace("@$key@", [Security.SecurityElement]::Escape($values[$key]))
}
if ($manifest -match '@[A-Z_]+@') { throw "Falta $($Matches[0])" }

# En el índice, solo los logotipos: tomaría share/locale/es por una variante de idioma.
$index = Join-Path $work 'index'
New-Item $index -ItemType Directory | Out-Null
Copy-Item "$PSScriptRoot/Assets" $index -Recurse
Set-Content "$index/AppxManifest.xml" $manifest -Encoding utf8NoBOM
Invoke-Kit makepri.exe @('createconfig', '/cf', "$work\priconfig.xml", '/dq', 'en-US', '/o')
# Todos los tamaños en el mismo paquete, no en paquetes de recursos.
[xml]$config = Get-Content "$work\priconfig.xml"
$config.resources.SelectNodes('packaging') | ForEach-Object { [void]$config.resources.RemoveChild($_) }
$config.Save("$work\priconfig.xml")
Invoke-Kit makepri.exe @('new', '/pr', $index, '/cf', "$work\priconfig.xml", '/mn', "$index\AppxManifest.xml", '/of', "$index\resources.pri", '/o')
Copy-Item "$index/*" $stage -Recurse -Force

Set-Content "$stage/README.txt" @"
Petal $petal, packaged for the Microsoft Store as $version

Source: https://github.com/frandavid100/petal/tree/$($build.source)
Libraries: BUILD.json has their versions, https://github.com/msys2/MINGW-packages their recipes, and
https://github.com/FFmpeg/FFmpeg the source of FFmpeg, built with packaging/ffmpeg.sh.
License: GPL-3.0-or-later. The other licenses are in share/licenses.
"@ -Encoding utf8NoBOM

$package = Join-Path $Output "Petal-$petal-x86_64.msix"
Invoke-Kit makeappx.exe @('pack', '/o', '/h', 'SHA256', '/d', $stage, '/p', $package)
Set-Content "$Output/package.json" (@{ petal = $petal; version = $version; source = $build.source
    identityName = $id.identityName; publisher = $id.publisher; familyName = $id.familyName; file = (Split-Path $package -Leaf) } | ConvertTo-Json)
Remove-Item $work -Recurse -Force
"Hecho: $package, versión $version, $((Get-Item $package).Length) bytes"
