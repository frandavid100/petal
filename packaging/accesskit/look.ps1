# Lo que ve un lector de pantalla de Windows en una app: look.ps1 APP.EXE [ARCHIVO]
param([string]$Exe, [string]$File)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms
$app = if ($File) { Start-Process $Exe "`"$File`"" -PassThru } else { Start-Process $Exe -PassThru }
$auto = [System.Windows.Automation.AutomationElement]
$same = New-Object System.Windows.Automation.PropertyCondition($auto::ProcessIdProperty, $app.Id)
$all = [System.Windows.Automation.Condition]::TrueCondition
$window = $null
foreach ($i in 1..40) { Start-Sleep 1; $window = $auto::RootElement.FindFirst('Children', $same); if ($window) { break } }
if (!$window) { Write-Output "SIN VENTANA (terminada: $($app.HasExited))"; exit }
Start-Sleep 4
$null = $window.FindAll('Descendants', $all); Start-Sleep 2
$found = $window.FindAll('Descendants', $all)
Write-Output "ELEMENTOS: $($found.Count)"
$found | Select-Object -First 70 | ForEach-Object { "  $($_.Current.ControlType.ProgrammaticName -replace 'ControlType.','') «$($_.Current.Name)»" }
try { $window.SetFocus() } catch {}
foreach ($k in '{F6}','{TAB}','{TAB}','{F6}','{DOWN}','{RIGHT}','h','o','l','a','{ENTER}','+{LEFT}','^b','{F10}','{DOWN}','{ESC}','{ESC}','^f','{ESC}','{TAB}','+{TAB}') {
  [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep -Milliseconds 700
  $f = $auto::FocusedElement
  if ($f) { Write-Output "  $k -> $($f.Current.ControlType.ProgrammaticName -replace 'ControlType.','') «$($f.Current.Name)»" }
}
$app.Refresh()
Write-Output "MEMORIA: $([int]($app.PrivateMemorySize64/1MB)) MB. CERRADA SOLA: $($app.HasExited)"
if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() }; Start-Sleep 2
