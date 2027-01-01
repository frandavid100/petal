# El texto que lee un lector de pantalla de Windows: text.ps1 APP.EXE "TECLAS PREVIAS" [ARCHIVO]
param([string]$Exe, [string]$Before, [string]$File)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms
if (-not ('Live' -as [type])) {
  Add-Type -ReferencedAssemblies UIAutomationClient, UIAutomationTypes, WindowsBase, System.Collections, System.Collections.Concurrent, System.Runtime -TypeDefinition @'
using System; using System.Windows.Automation; using System.Collections.Concurrent;
public static class Live {
  public static ConcurrentQueue<string> Said = new ConcurrentQueue<string>();
  public static void Watch(AutomationElement window) {
    Automation.AddAutomationEventHandler(AutomationElementIdentifiers.LiveRegionChangedEvent, window, TreeScope.Subtree,
      (s, e) => { try { Said.Enqueue(((AutomationElement)s).Current.Name); } catch (Exception x) { Said.Enqueue("error " + x.Message); } });
  }
}
'@
}
$app = if ($File) { Start-Process $Exe "`"$File`"" -PassThru } else { Start-Process $Exe -PassThru }
foreach ($i in 1..60) { Start-Sleep 1; $app.Refresh(); if ($app.HasExited -or $app.MainWindowHandle -ne 0) { break } }
Start-Sleep 8
$auto = [System.Windows.Automation.AutomationElement]
$window = $auto::FromHandle($app.MainWindowHandle)
$null = $window.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition); Start-Sleep 2
[Live]::Watch($window)
try { $window.SetFocus() } catch {}
function Press($k) { [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep -Milliseconds 600 }
function Show($k) {
  $f = $auto::FocusedElement; $p = $null; $said = @(); $x = ''
  while ([Live]::Said.TryDequeue([ref]$x)) { $said += $x }
  if (!$f.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$p)) { "  $k -> «$($f.Current.Name)» SIN TEXTO. Avisos: $($said -join ' | ')"; return }
  $out = @()
  $sel = $p.GetSelection()
  if ($sel.Count) {
    $out += "elegido «$($sel[0].GetText(40))»"
    foreach ($u in 'Character','Word','Line') { $r = $sel[0].Clone(); $r.ExpandToEnclosingUnit($u); $out += "$u «$($r.GetText(70).Trim())»" }
  }
  "  $k -> «$($f.Current.Name)» $($out -join ', '). Avisos: $($said -join ' | ')"
}
foreach ($k in $Before -split ' ' | Where-Object { $_ }) { Press $k; Show $k }
if (!$File) {
  Press 'Hello world'; Press '{ENTER}'; Press 'Second line'; Show 'escribir'
  $p = $null
  if ($auto::FocusedElement.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$p)) { "  TODO: «$($p.DocumentRange.GetText(200) -replace "`n",'|')»" }
}
foreach ($k in '^{HOME}','{RIGHT}','^{RIGHT}','{DOWN}','{HOME}','+{RIGHT}','+{END}','{RIGHT}') { Press $k; Show $k }
$app.Refresh(); $a = $app.TotalProcessorTime
foreach ($i in 1..15) { [System.Windows.Forms.SendKeys]::SendWait('x'); Start-Sleep -Milliseconds 300; $null = $auto::FocusedElement.Current.Name }
Start-Sleep 2; $app.Refresh(); $b = $app.TotalProcessorTime
foreach ($i in 1..15) { [System.Windows.Forms.SendKeys]::SendWait('{LEFT}'); Start-Sleep -Milliseconds 300; $null = $auto::FocusedElement.Current.Name }
Start-Sleep 2; $app.Refresh(); $c = $app.TotalProcessorTime
"  TIEMPO por letra $([int](($b-$a).TotalMilliseconds/15)) ms, por flecha $([int](($c-$b).TotalMilliseconds/15)) ms. MEMORIA $([int]($app.PrivateMemorySize64/1MB)) MB. CERRADA SOLA: $($app.HasExited)"
if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() }; Start-Sleep 2
