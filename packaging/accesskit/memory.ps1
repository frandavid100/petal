# Memoria de una app recién abierta, sin lector ni nada que pregunte por la ventana: memory.ps1 APP.EXE
param([string]$Exe)
$app = Start-Process $Exe -PassThru
foreach ($i in 1..60) { Start-Sleep 1; $app.Refresh(); if ($app.HasExited -or $app.MainWindowHandle -ne 0) { break } }
Start-Sleep 12; $app.Refresh()
$p = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($app.Id)"
"{0:N1} reservada, {1:N1} propia en uso, {2:N1} total en uso" -f ($app.PrivateMemorySize64/1MB), ($p.WorkingSetPrivate/1MB), ($app.WorkingSet64/1MB)
if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() }; Start-Sleep 2
