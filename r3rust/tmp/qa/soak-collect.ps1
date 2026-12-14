[CmdletBinding()]
param(
  [string]$Tag = "valid",
  [int]$Seconds = 7000,
  [string]$OutDir = "c:\Users\Administrator\Documents\trae_projects\R3PRO2\r3rust\out\qa-20261211\runs\cand7-soak2h-valid"
)
$adb = "C:\Program Files (x86)\pcsuite\adb_41\adb.exe"
$memPath = Join-Path $OutDir "soak-memory.csv"
"wall_utc,uptime_s,rss_kb,vmdata_kb,threads,memavail_kb,alive,cur,pos,state_bytes,pcm_state" | Out-File -Encoding ascii $memPath
$end = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $end) {
  $line = (& $adb shell 'sh /tmp/qa-soak-snapshot.sh' 2>$null | Out-String).Trim()
  if ($line -match '^[0-9]+\.[0-9]+,[0-9]+,[0-9]+,[0-9]+,[0-9]+,[01],') {
    $now = (Get-Date).ToUniversalTime().ToString('o')
    "$now,$line" | Out-File -Encoding ascii -Append $memPath
  } else {
    "$((Get-Date).ToUniversalTime().ToString('o')),INVALID,$($line -replace ',',';')" | Out-File -Encoding ascii -Append $memPath
  }
  Start-Sleep -Seconds 15
}
"done $(Get-Date -Format o)" | Out-File -Encoding ascii (Join-Path $OutDir "soak-collector-done.txt")
