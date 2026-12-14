# DEF-09 真机回归：指定 125 秒 MP3 从 120 秒恢复，自然 EOF 后必须自动下一首。
# 前置：真实曲库扫描后 cur=0 对应 1774507177-61224.mp3；仅使用独立 QA state。
[CmdletBinding()]
param(
  [ValidateSet("baseline", "candidate")][string]$Version = "candidate",
  [string]$RunId = "def09-eof-next"
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$invoke = Join-Path $here "invoke.ps1"
$adb = "C:\Program Files (x86)\pcsuite\adb_41\adb.exe"
$state = "/usr/data/r3dev/qa-state-cur0-pos120.txt"
$localState = Join-Path $here "state-cur0-pos120.txt"
if (-not (Test-Path $localState)) { throw "缺少 $localState" }
& $adb push $localState $state | Out-Null

& $invoke -RunId $RunId -Version $Version `
  -Script 'drag:240,620,240,250@1500;tap:328,414@4500;tap:240,660@16000' `
  -StateSrc $state -Prof -KeepLog -Settle 48 -Timeout 110

$qaRoot = "c:\Users\Administrator\Documents\trae_projects\R3PRO2\r3rust\out\qa-20261211"
$dir = Join-Path $qaRoot "runs\$RunId"
$log = Get-Content (Join-Path $dir "player.log") -Raw
$stateText = Get-Content (Join-Path $dir "state.txt") -Raw
$checks = [ordered]@{
  mp3_finished = ($log -match 'audio: mp3 finished')
  track_ended = ($log -match 'ui: track ended')
  next_started = ($log -match 'Over_the_horizon\.mp3' -and $log -match 'audio: start rc=0')
  advanced_cur = ($stateText -match '(?m)^cur=1\s*$')
  progressed = ($stateText -match '(?m)^pos=(\d+)\s*$' -and [int]$Matches[1] -ge 5)
}
$checks.GetEnumerator() | ForEach-Object { "{0}={1}" -f $_.Key, $_.Value }
if ($checks.Values -contains $false) {
  throw "DEF-09 回归失败，证据目录：$dir"
}
"DEF-09 PASS: $dir"
