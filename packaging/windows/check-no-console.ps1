# Fails if the program, or anything it starts, shows a text (console) window.
#   packaging/windows/check-no-console.ps1 <ChimeraCraftHD.exe>
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Windows {
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each f, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  public static List<string> Visible() {
    var r = new List<string>();
    EnumWindows((h, l) => { if (IsWindowVisible(h)) { var c = new StringBuilder(256); GetClassName(h, c, 256); uint p; GetWindowThreadProcessId(h, out p); r.Add(h + " " + c + " " + p); } return true; }, IntPtr.Zero);
    return r;
  }
}
'@
$console = 'ConsoleWindowClass|CASCADIA_HOSTING_WINDOW_CLASS|PseudoConsoleWindow'
$before = [Windows]::Visible()
$bad = @(); $other = @(); $app = $false
# The program and everything it starts, however deep.
function Family([int]$root) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
  $ids = @{ $root = 1 }; $grew = $true
  while ($grew) { $grew = $false; foreach ($x in $all) { if ($ids.ContainsKey([int]$x.ParentProcessId) -and -not $ids.ContainsKey([int]$x.ProcessId)) { $ids[[int]$x.ProcessId] = 1; $grew = $true } } }
  $ids
}
foreach ($run in @(@(), @('--hd', 'encoder'), @('--hd', 'player'))) {
  $p = if ($run.Count) { Start-Process $Exe -ArgumentList $run -PassThru } else { Start-Process $Exe -PassThru }
  $family = @{ $p.Id = 1 }
  $end = (Get-Date).AddSeconds(10)
  while ((Get-Date) -lt $end) {
    foreach ($k in (Family $p.Id).Keys) { $family[$k] = 1 }
    foreach ($w in [Windows]::Visible()) {
      if ($before -contains $w) { continue }
      $owner = [int]($w -split ' ')[-1]
      $name = (Get-Process -Id $owner -ErrorAction SilentlyContinue).ProcessName
      if ($w -match $console) { if ($family.ContainsKey($owner)) { $bad += "$w ($name)" } else { $other += "$w ($name)" } }
      if ($w -match 'Window Class') { $app = $true }
    }
    Start-Sleep -Milliseconds 40
  }
  Get-Process chimeracrafthd -ErrorAction SilentlyContinue | Stop-Process -Force
}
if ($other) { Write-Host "Text windows from other programs on this machine (not counted): $($other | Sort-Object -Unique)" }
if ($bad) { Write-Error "Text windows appeared: $($bad | Sort-Object -Unique)" }
if (-not $app) { Write-Host "Note: the program's window wasn't seen (no desktop on this machine?)" }
Write-Host "No text windows appeared."
