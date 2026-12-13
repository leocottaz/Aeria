# Lance Aeria natif avec des données d'essai, mesure sa mémoire (et son processeur) dans chaque état, puis l'arrête.
#   powershell -File tools/measure.ps1 -Data <dossier de données d'essai>
param([Parameter(Mandatory)][string]$Data, [string]$Exe)
if (-not $Exe) { $Exe = Join-Path (Split-Path $PSScriptRoot) 'target\release\aeria.exe' }
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  public struct RECT { public int L, T, R, B; }
}
'@
$env:AERIA_DATA = $Data
$p = Start-Process $Exe -PassThru
function Show($state) {
    $p.Refresh()
    $c0 = $p.TotalProcessorTime.TotalMilliseconds
    Start-Sleep -Milliseconds 2000
    $p.Refresh()
    $cpu = ($p.TotalProcessorTime.TotalMilliseconds - $c0) / 20
    $ws = (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($p.Id)").WorkingSetPrivate
    $h = [Win]::FindWindowW('AeriaNativeDock.Trial', [NullString]::Value)
    $r = New-Object Win+RECT
    [void][Win]::GetWindowRect($h, [ref]$r)
    '{0,-16} octets prives {1,5:N1} Mo   en memoire vive {2,5:N1} Mo   processeur {3,4:N1} % d''un coeur   visible {4}  {5}x{6} a {7},{8}' -f `
        $state, ($p.PrivateMemorySize64 / 1MB), ($ws / 1MB), $cpu, [Win]::IsWindowVisible($h), ($r.R - $r.L), ($r.B - $r.T), $r.L, $r.T
}
try {
    Start-Sleep -Milliseconds 600
    Show 'barre'
    Start-Sleep -Seconds 5
    Show 'range'
    $h = [Win]::FindWindowW('AeriaNativeDock.Trial', [NullString]::Value)
    [void][Win]::PostMessageW($h, 0x8003, [IntPtr]::Zero, [IntPtr]::Zero)   # WM_SUMMON : ouvre le panneau
    Start-Sleep -Seconds 1
    Show 'panneau'
    [void][Win]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)   # WM_CLOSE : replie
    Start-Sleep -Seconds 8
    Show 'range ensuite'
    'Pic : {0:N1} Mo, arret inattendu : {1}' -f ($p.PeakPagedMemorySize64 / 1MB), $p.HasExited
} finally {
    if (-not $p.HasExited) { Stop-Process -Id $p.Id }
}
