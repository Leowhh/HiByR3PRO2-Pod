# QA-03 场景批跑：同一套 UI 脚本、同一版本，按场景重复 N 轮。
# 逻辑：逐个调用 invoke.ps1（单轮），产物落在 out/qa-20261211/runs/<tag>-<场景>-r<轮>。
# 用法：.\perf-run.ps1 [-Only start,scroll] [-Rounds 3] [-Tag base] [-Version baseline]
[CmdletBinding()]
param(
  [string[]]$Only = @(),
  [int]$Rounds = 3,
  [string]$Tag = "base",
  [switch]$Dump,
  [ValidateSet("baseline", "candidate")][string]$Version = "baseline"
)

$ErrorActionPreference = "Continue"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$invoke = Join-Path $here "invoke.ps1"

# 坐标来源：library/mod.rs（标签栏 y=171、搜索 428,86、行高 88 从 y=206 起）、
# player.rs（返回 52,80、进度条 y=589）、home（音乐库入口 152,414）。
# 每次都必须先上滑解锁：锁屏会吞掉点击，probe 轮曾因此一直停在 Home。
$unlock = "drag:240,620,240,250@1500"
$swipes = @(
  "drag:240,540,240,240@6000"
  "drag:240,540,240,240@6800"
  "drag:240,540,240,240@7600"
  "drag:240,540,240,240@8400"
  "drag:240,540,240,240@9200"
  "drag:240,540,240,240@10000"
  "drag:240,540,240,240@10800"
  "drag:240,540,240,240@11600"
) -join ";"

$scenarios = [ordered]@{
  start     = @{ Script = ""; Prof = $true; Settle = 10; Timeout = 70 }
  scan      = @{ Script = "$unlock;tap:152,414@4500"; Prof = $true; Settle = 25; Timeout = 100; ClearLibrary = $true }
  scroll    = @{ Script = "$unlock;tap:152,414@4500;$swipes"; Prof = $true; Settle = 14; Timeout = 90 }
  tabswitch = @{ Script = "$unlock;tap:152,414@4500;tap:184,171@6000;tap:296,171@7000;tap:408,171@8000;tap:120,171@9000"; Prof = $true; Settle = 14; Timeout = 90 }
  search    = @{ Script = "$unlock;tap:152,414@4500;tap:428,86@6000;tap:128,543@6800;tap:102,601@7400;tap:33,485@8000;tap:421,657@8600"; Prof = $true; Settle = 14; Timeout = 90 }
  cover     = @{ Script = "$unlock;tap:152,414@4500;tap:184,171@6000;drag:240,540,240,250@7000;drag:240,540,240,250@7900;drag:240,540,240,250@8800"; Prof = $true; Settle = 14; Timeout = 90 }
  playseek  = @{ Script = "$unlock;tap:152,414@4500;tap:240,250@6000;drag:100,589,300,589@8000;drag:300,589,150,589@10000"; Prof = $true; Settle = 16; Timeout = 95 }
  playback  = @{ Script = "$unlock;tap:152,414@4500;tap:240,250@6000;tap:52,80@7000;$swipes"; Prof = $true; Settle = 70; Timeout = 120 }
}

$names = @($scenarios.Keys)
# -File 调用时 -Only a,b 可能作为单个字符串绑定；统一拆分，避免静默跑 0 个场景。
$onlyNames = @($Only | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
if ($onlyNames.Count -gt 0) { $names = $names | Where-Object { $onlyNames -contains $_ } }

foreach ($name in $names) {
  $s = $scenarios[$name]
  for ($r = 1; $r -le $Rounds; $r++) {
    $runId = "$Tag-$name-r$r"
    $argv = @{
      RunId   = $runId
      Version = $Version
      Script  = $s.Script
      Timeout = $s.Timeout
      Settle  = $s.Settle
    }
    if ($s.Prof) { $argv.Prof = $true }
    if ($Dump) { $argv.Dump = $true }
    if ($s.ClearLibrary) { $argv.ClearLibrary = $true }
    Write-Host "=== $runId ==="
    # 单轮失败（adb closed、设备拒跑）不能拖垮整批：重试一次，仍失败就记一行继续。
    $ok = $false
    for ($try = 1; $try -le 2 -and -not $ok; $try++) {
      try {
        & $invoke @argv | Out-String | Write-Host
        $ok = $true
      } catch {
        Write-Host "RETRY $runId (try $try): $($_.Exception.Message)"
        Start-Sleep -Seconds 5
      }
    }
    if (-not $ok) { "FAILED $runId" | Out-File -Append -Encoding utf8 (Join-Path $PSScriptRoot "perf-failures.txt") }
    # 让上一轮进程完全退出、内存回落，避免下一轮 MemAvailable 过低被拒跑。
    Start-Sleep -Seconds 3
  }
}
