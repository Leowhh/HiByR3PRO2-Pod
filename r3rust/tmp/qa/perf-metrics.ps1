# QA-03/11 指标汇总：把 runs 下的 player.log + memory.csv 解析成 CSV，供前后对比。
# 用法：.\perf-metrics.ps1 [-Tag base] [-OutName metrics-baseline]
[CmdletBinding()]
param(
  [string]$Tag = "base",
  [string]$OutName = "metrics-baseline",
  [string]$QaRoot = "c:\Users\Administrator\Documents\trae_projects\R3PRO2\r3rust\out\qa-20261211"
)

$ErrorActionPreference = "Stop"
$runsDir = Join-Path $QaRoot "runs"
$metricsDir = Join-Path $QaRoot "metrics"
New-Item -ItemType Directory -Force -Path $metricsDir | Out-Null

function Pct([double[]]$v, [double]$p) {
  if ($v.Count -eq 0) { return $null }
  $sorted = $v | Sort-Object
  if ($sorted.Count -eq 1) { return $sorted[0] }
  $pos = ($sorted.Count - 1) * $p
  $lo = [math]::Floor($pos); $hi = [math]::Ceiling($pos)
  if ($lo -eq $hi) { return $sorted[[int]$lo] }
  return $sorted[[int]$lo] + ($sorted[[int]$hi] - $sorted[[int]$lo]) * ($pos - $lo)
}
function Med([double[]]$v) { Pct $v 0.5 }
function R1($x) { if ($null -eq $x) { return "" } ; [math]::Round([double]$x, 1) }

$rows = New-Object System.Collections.Generic.List[object]
$routeRows = New-Object System.Collections.Generic.List[object]

Get-ChildItem $runsDir -Directory | Where-Object { $_.Name -like "$Tag-*-r*" } | Sort-Object Name | ForEach-Object {
  $dir = $_.FullName
  $name = $_.Name
  if (-not (Test-Path (Join-Path $dir "player.log"))) { return }
  $m = [regex]::Match($name, "^$([regex]::Escape($Tag))-(.+)-r(\d+)$")
  if (-not $m.Success) { return }
  $scenario = $m.Groups[1].Value
  $round = [int]$m.Groups[2].Value
  $log = Get-Content (Join-Path $dir "player.log") -Encoding UTF8

  $dur = New-Object System.Collections.Generic.List[double]
  $flip = New-Object System.Collections.Generic.List[double]
  $sel = New-Object System.Collections.Generic.List[double]
  $byRoute = @{}
  $fontMs = $null; $firstFlip = $null; $scanMs = $null; $tracks = $null
  $snapMax = 0.0; $phases = @{}; $errs = 0; $firstT = $null; $lastT = $null

  foreach ($line in $log) {
    if ($line -match '^font at (\d+)ms') { $fontMs = [int]$Matches[1] }
    elseif ($line -match '^first flip ok=true.* at (\d+)ms') { $firstFlip = [int]$Matches[1] }
    elseif ($line -match '^scan done at (\d+)ms: (\d+) tracks') { $scanMs = [int]$Matches[1]; $tracks = [int]$Matches[2] }
    elseif ($line -match '(?:^snap \w+ cached in|^home_snap rendered in) (\d+)us') {
      $us = [int]$Matches[1] / 1000.0
      if ($us -gt $snapMax) { $snapMax = $us }
    }
    elseif ($line -match '^phase (.+?) (\d+)ms') {
      $k = $Matches[1]; $v = [int]$Matches[2]
      if (-not $phases.ContainsKey($k) -or $phases[$k] -lt $v) { $phases[$k] = $v }
    }
    elseif ($line -match '^frame \d+ t=(\d+)ms dur (\d+)ms flip (\d+)ms sel (\d+)ms dirty=\S+ route=(\S+)') {
      $t = [int]$Matches[1]; $d = [int]$Matches[2]; $f = [int]$Matches[3]; $s = [int]$Matches[4]; $route = $Matches[5]
      $dur.Add($d); $flip.Add($f); $sel.Add($s)
      if ($null -eq $firstT) { $firstT = $t }
      $lastT = $t
      if (-not $byRoute.ContainsKey($route)) { $byRoute[$route] = @{ d = New-Object System.Collections.Generic.List[double]; f = New-Object System.Collections.Generic.List[double] } }
      $byRoute[$route].d.Add($d); $byRoute[$route].f.Add($f)
    }
    if ($line -match 'panic|OOM|out of memory|Killed process') { $errs++ }
  }

  $rssPeak = $null; $rssLast = $null; $vmdataMax = $null; $thrMax = $null; $availMin = $null; $samples = 0
  $memPath = Join-Path $dir "memory.csv"
  if (Test-Path $memPath) {
    $mem = Get-Content $memPath | Select-Object -Skip 1
    foreach ($l in $mem) {
      $c = $l -split ","
      if ($c.Count -lt 6 -or $c[0] -eq "gone") { continue }
      $samples++
      $rss = [int]$c[1]; $vd = [int]$c[2]; $thr = [int]$c[4]; $av = [int]$c[5]
      if ($null -eq $rssPeak -or $rss -gt $rssPeak) { $rssPeak = $rss }
      if ($null -eq $vmdataMax -or $vd -gt $vmdataMax) { $vmdataMax = $vd }
      if ($null -eq $thrMax -or $thr -gt $thrMax) { $thrMax = $thr }
      if ($null -eq $availMin -or $av -lt $availMin) { $availMin = $av }
      $rssLast = $rss
    }
  }

  $durArr = $dur.ToArray()
  $flipArr = $flip.ToArray()
  $frames = $durArr.Count
  $spanMs = if ($firstT -ne $null -and $lastT -ne $null) { [math]::Max(1, $lastT - $firstT) } else { 0 }
  $fps = if ($spanMs -gt 0) { $frames * 1000.0 / $spanMs } else { 0 }
  $over50 = ($durArr | Where-Object { $_ -ge 50 }).Count
  $phaseText = (($phases.GetEnumerator() | Sort-Object Value -Descending | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join " ")

  $rows.Add([pscustomobject]@{
    run            = $name
    scenario       = $scenario
    round          = $round
    font_ms        = $fontMs
    first_flip_ms  = $firstFlip
    scan_ms        = $scanMs
    tracks         = $tracks
    snap_max_ms    = (R1 $snapMax)
    frames         = $frames
    fps            = (R1 $fps)
    draw_mean      = (R1 (Med $durArr))
    draw_p95       = (R1 (Pct $durArr 0.95))
    draw_max       = (R1 (Pct $durArr 1.0))
    frames_over50  = $over50
    flip_mean      = (R1 (Med $flipArr))
    flip_p95       = (R1 (Pct $flipArr 0.95))
    sel_max        = (R1 (Pct $sel.ToArray() 1.0))
    rss_peak_kb    = $rssPeak
    rss_last_kb    = $rssLast
    vmdata_max_kb  = $vmdataMax
    threads_max    = $thrMax
    memavail_min   = $availMin
    mem_samples    = $samples
    phases_max     = $phaseText
    errors         = $errs
  })

  foreach ($k in $byRoute.Keys) {
    $routeRows.Add([pscustomobject]@{
      run       = $name
      scenario  = $scenario
      round     = $round
      route     = $k
      frames    = $byRoute[$k].d.Count
      draw_mean = (R1 (Med $byRoute[$k].d.ToArray()))
      draw_p95  = (R1 (Pct $byRoute[$k].d.ToArray() 0.95))
      draw_max  = (R1 (Pct $byRoute[$k].d.ToArray() 1.0))
      flip_mean = (R1 (Med $byRoute[$k].f.ToArray()))
    })
  }
}

$csv = Join-Path $metricsDir "$OutName.csv"
$rows | Export-Csv -Encoding UTF8 -NoTypeInformation -Path $csv
$routeCsv = Join-Path $metricsDir "$OutName-routes.csv"
$routeRows | Export-Csv -Encoding UTF8 -NoTypeInformation -Path $routeCsv

# 每场景中位数：直接打印，方便贴进 hotspots.md / 报告。
"# $OutName （每场景中位）"
"{0,-10} {1,4} {2,7} {3,7} {4,7} {5,7} {6,7} {7,7} {8,8} {9,7} {10,7}" -f "场景", "轮", "字体", "首帧", "draw中", "p95", "max", "flip中", "RSS峰", "可用低", ">50ms"
foreach ($g in ($rows | Group-Object scenario | Sort-Object Name)) {
  $r = $g.Group
  "{0,-10} {1,4} {2,7} {3,7} {4,7} {5,7} {6,7} {7,7} {8,8} {9,7} {10,7}" -f `
    $g.Name, $r.Count,
    (R1 (Med ($r | ForEach-Object { $_.font_ms } | Where-Object { $_ }))),
    (R1 (Med ($r | ForEach-Object { $_.first_flip_ms } | Where-Object { $_ }))),
    (R1 (Med ($r | ForEach-Object { $_.draw_mean } | Where-Object { $_ -ne "" }))),
    (R1 (Med ($r | ForEach-Object { $_.draw_p95 } | Where-Object { $_ -ne "" }))),
    (R1 (Med ($r | ForEach-Object { $_.draw_max } | Where-Object { $_ -ne "" }))),
    (R1 (Med ($r | ForEach-Object { $_.flip_mean } | Where-Object { $_ -ne "" }))),
    (R1 (Med ($r | ForEach-Object { $_.rss_peak_kb } | Where-Object { $_ }))),
    (R1 (Med ($r | ForEach-Object { $_.memavail_min } | Where-Object { $_ }))),
    (R1 (Med ($r | ForEach-Object { $_.frames_over50 } | Where-Object { $_ -ne "" })))
}
"CSV: $csv"
"CSV(routes): $routeCsv"
