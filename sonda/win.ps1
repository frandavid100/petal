param($exe, $deck)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
$A = [System.Windows.Automation.AutomationElement]; $T = [System.Windows.Automation.TextPattern]
Start-Process narrator.exe; Start-Sleep 8
"Narrador en marcha: " + [bool](Get-Process narrator -ErrorAction SilentlyContinue)
$p = Start-Process $exe $deck -PassThru; Start-Sleep 15
function Leer($cuando) {
  $root = $A::RootElement.FindAll('Children', (New-Object System.Windows.Automation.PropertyCondition($A::ProcessIdProperty, $p.Id)))
  $n = 0; $texts = 0; $names = @()
  foreach ($w in $root) { foreach ($e in $w.FindAll('Subtree', [System.Windows.Automation.Condition]::TrueCondition)) {
    $n++; try { $names += $e.Current.ControlType.ProgrammaticName.Substring(12) + ':' + $e.Current.Name } catch {}
    $pat = $null
    try { $ok = $e.TryGetCurrentPattern($T::Pattern, [ref]$pat) } catch { $ok = $false }
    if ($ok) { $texts++; $r = $pat.DocumentRange
      try { "  texto: " + $r.GetText(200) } catch { "  error: $_" }
      foreach ($at in $r.GetType().Assembly.GetType('System.Windows.Automation.TextPattern').GetFields('Public,Static') | ? Name -like '*Attribute') {
        try { $null = $r.GetAttributeValue($at.GetValue($null)) } catch {} }
      try { foreach ($s in $pat.GetSelection()) { $null = $s.GetText(-1); $null = $s.GetEnclosingElement() } } catch {}
      foreach ($u in 'Character','Word','Line','Document') { try { $c = $r.Clone(); $c.ExpandToEnclosingUnit($u); $null = $c.Move($u, 3); $null = $c.GetBoundingRectangles() } catch {} }
    } } }
  $p.Refresh()
  "${cuando}: $n elementos, $texts con texto, cerrada: $($p.HasExited)"
  if ($cuando -eq 'al abrir') { ($names | select -First 60) -join ' | ' }
}
function Foto($name) {
  $b = New-Object System.Drawing.Bitmap 1280,800; [System.Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$b.Size); $b.Save("$pwd\$name.png")
  $d = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$pwd\$name.png")); for ($i=0; $i -lt $d.Length; $i+=4000) { "CAPTURA $name " + $d.Substring($i, [Math]::Min(4000, $d.Length-$i)) }
}
$null = (New-Object -ComObject WScript.Shell).AppActivate($p.Id)
Leer 'al abrir'
$keys = '{F6}','{TAB}','{TAB}','{ENTER}','h','o','l','a',' ','{LEFT}','{LEFT}','+{LEFT}','{HOME}','{END}','{DOWN}','{UP}','^a','x','{BACKSPACE}','{BACKSPACE}','{ESC}','{ESC}','{TAB}','+{TAB}'
foreach ($round in 1,2) { foreach ($k in $keys) { [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep -m 400; if ($p.HasExited) { "CERRADA tras $k, código $($p.ExitCode)"; exit 1 }
  if ($k -in 'a','^a','{BACKSPACE}','{TAB}') { Leer "tras $k" } }; if ($round -eq 1) { [System.Windows.Forms.SendKeys]::SendWait('{TAB}{ENTER}hola'); Start-Sleep 1; Foto 'windows'; [System.Windows.Forms.SendKeys]::SendWait('{ESC}{ESC}') } }
Start-Sleep 5; "Narrador en marcha: " + [bool](Get-Process narrator -ErrorAction SilentlyContinue)
if ($p.HasExited) { 'CERRADA'; exit 1 } else { 'SIGUE EN MARCHA' }
