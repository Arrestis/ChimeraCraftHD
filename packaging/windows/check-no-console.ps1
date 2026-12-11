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
  public static List<string> Visible() {
    var r = new List<string>();
    EnumWindows((h, l) => { if (IsWindowVisible(h)) { var c = new StringBuilder(256); GetClassName(h, c, 256); r.Add(h + " " + c); } return true; }, IntPtr.Zero);
    return r;
  }
}
'@
$console = 'ConsoleWindowClass|CASCADIA_HOSTING_WINDOW_CLASS|PseudoConsoleWindow'
$before = [Windows]::Visible()
$bad = @(); $app = $false
foreach ($run in @(@(), @('--hd', 'encoder'), @('--hd', 'player'))) {
  $p = if ($run.Count) { Start-Process $Exe -ArgumentList $run -PassThru } else { Start-Process $Exe -PassThru }
  $end = (Get-Date).AddSeconds(10)
  while ((Get-Date) -lt $end) {
    foreach ($w in [Windows]::Visible()) {
      if ($before -contains $w) { continue }
      if ($w -match $console) { $bad += $w }
      if ($w -match 'Window Class') { $app = $true }
    }
    Start-Sleep -Milliseconds 40
  }
  Get-Process chimeracrafthd -ErrorAction SilentlyContinue | Stop-Process -Force
}
if ($bad) { Write-Error "Text windows appeared: $($bad | Sort-Object -Unique)" }
if (-not $app) { Write-Host "Note: the program's window wasn't seen (no desktop on this machine?)" }
Write-Host "No text windows appeared."
