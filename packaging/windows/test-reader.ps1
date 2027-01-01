# Lee la ventana de Petal como el Narrador, con UI Automation, y comprueba que enseña lo de dentro
# y que Petal sigue en marcha al escribir. Con Windows PowerShell, que trae UI Automation.
# Uso: test-reader.ps1 RUTA\petal.exe
param($exe)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms
$deck = "$env:RUNNER_TEMP\lector.pptx"
$make = "from pptx import Presentation; import sys; d = Presentation(); " +
  "d.slides.add_slide(d.slide_layouts[0]).shapes.title.text = 'Prueba'; d.save(sys.argv[1])"
python -c $make $deck
$automation = [System.Windows.Automation.AutomationElement]
$app = Start-Process $exe "`"$deck`"" -PassThru
Start-Sleep 15
$app.Refresh()
'Memoria sin lector: {0:n0} MB privados, {1:n0} en uso' -f ($app.PrivateMemorySize64 / 1MB), ($app.WorkingSet64 / 1MB)
Start-Process narrator.exe
Start-Sleep 8

function Read-Window($when) {
  $own = New-Object System.Windows.Automation.PropertyCondition($automation::ProcessIdProperty, $app.Id)
  $script:names = @()
  foreach ($window in $automation::RootElement.FindAll('Children', $own)) {
    foreach ($element in $window.FindAll('Subtree', [System.Windows.Automation.Condition]::TrueCondition)) {
      try { $script:names += $element.Current.ControlType.ProgrammaticName.Substring(12) + ':' + $element.Current.Name } catch {}
      # Lo que pregunta un lector de un texto.
      $pattern = $null
      try {
        if ($element.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) {
          $null = $pattern.DocumentRange.GetText(200)
          foreach ($range in $pattern.GetSelection()) { $null = $range.GetText(-1) }
        }
      } catch {}
    }
  }
  $app.Refresh()
  Write-Host "${when}: $($script:names.Count) elementos, cerrada: $($app.HasExited)"
}

$null = (New-Object -ComObject WScript.Shell).AppActivate($app.Id)
Read-Window 'Al abrir'
$first = $names
Write-Host (($first | Select-Object -First 60) -join ' | ')
foreach ($key in '{F6}', '{TAB}', '{TAB}', '{ENTER}', 'hola', '+{LEFT}', '^a', '{BACKSPACE}', '{ESC}', '{ESC}', '{TAB}') {
  [System.Windows.Forms.SendKeys]::SendWait($key)
  Start-Sleep -Milliseconds 400
  Read-Window "Tras $key"
  if ($app.HasExited) { break }
}
Get-Process narrator -ErrorAction SilentlyContinue | Stop-Process -Force
$open = !$app.HasExited
if ($open) { $app.Kill() }
$buttons = @($first | Where-Object { $_ -match '^Button:.' }).Count
if (!$open -or $first.Count -lt 30 -or $buttons -lt 5) { Write-Host "Mal: abierta $open, $($first.Count) elementos, $buttons botones con nombre"; exit 1 }
Write-Host "Bien: $($first.Count) elementos, $buttons botones con nombre"
exit 0
