[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)][string]$RunId,
  [ValidatePattern('^[a-fA-F0-9]{32}$')][string]$ExpectedMd5,
  [string]$Script = "",
  [ValidateSet("baseline", "candidate")][string]$Version = "baseline",
  [int]$Timeout = 60,
  [switch]$Prof,
  [switch]$Trace,
  [switch]$AllocLog,
  [switch]$Dump,
  [switch]$KeepLog,
  [switch]$InputDbg,
  [switch]$NoRestore,
  [int]$Settle = 0,
  [string]$SampleInterval = "0.25",
  [switch]$ClearLibrary,
  [string]$MusicDir = "",
  [string]$StateSrc = "",
  [string]$LibrarySrc = "",
  [int]$TouchTailMs = 30000,
  [string]$ExtraEnv = "",
  [string]$ScriptFile = "",
  [string]$TouchFile = "",
  [string]$QaRoot = (Join-Path $PSScriptRoot "../../out/qa-r95")
)

$ErrorActionPreference = "Continue"
if ($RunId -notmatch '^[a-zA-Z0-9][a-zA-Z0-9_.-]*$') { throw "Invalid run ID" }
if (!$ExpectedMd5 -and $Version -eq "baseline") { $ExpectedMd5 = "32f9d9884494b7c1e437ae3f3267c35a" }
if (!$ExpectedMd5) { throw "Candidate requires -ExpectedMd5 from build archive" }
$ExpectedMd5 = $ExpectedMd5.ToLowerInvariant()
if ($Version -eq "baseline" -and $ExtraEnv -match 'R3_UXPROBE') { throw "Baseline lacks UX export" }
$adb = if ($env:ADB) { $env:ADB } else { (Get-Command adb -ErrorAction Stop).Source }
$deviceDir = "/usr/data/r3dev"
# 两版都命名为 r3player，保证 pidof/内存采样与真实进程名一致；靠目录区分版本。
$bin = if ($Version -eq "baseline") { "$deviceDir/qa/baseline/r3player" } else { "$deviceDir/r3player" }
$runDir = Join-Path $QaRoot "runs\$RunId"
if (Test-Path $runDir) { throw "Run already exists: $RunId" }
New-Item -ItemType Directory -Force -Path $runDir -ErrorAction Stop | Out-Null
$runDir = (Resolve-Path $runDir).Path

function AdbShell([string]$cmd) { & $adb shell $cmd 2>&1 }

# 设备端脚本必须是 LF：CRLF 会让 sh 把 \r 当成路径的一部分（首轮事故根因）。
function WriteLf([string]$path, [string[]]$lines) {
  [IO.File]::WriteAllText($path, (($lines -join "`n") + "`n"), [Text.UTF8Encoding]::new($false))
}
function PushLf([string]$src, [string]$dst) {
  $tmp = [IO.Path]::GetTempFileName()
  try {
    $text = [IO.File]::ReadAllText((Resolve-Path $src -ErrorAction Stop).Path) -replace "`r`n", "`n"
    [IO.File]::WriteAllText($tmp, $text, [Text.UTF8Encoding]::new($false))
    & $adb push $tmp $dst | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Failed push: $dst" }
  } finally { Remove-Item -LiteralPath $tmp -Force }
}

# 夹具脚本（保持 LF）+ 语法自检，未通过直接失败。adb 偶发 "error: closed"，
# 重试时顺带重启 adb server：连接被上轮的 shell 进程拖死时，光重试没用。
$syntax = ""
for ($i = 0; $i -lt 6; $i++) {
  PushLf (Join-Path $PSScriptRoot "run.sh") "/tmp/qa-run.sh"
  PushLf (Join-Path $PSScriptRoot "sample.sh") "/tmp/qa-sample.sh"
  $syntax = (AdbShell "sh -n /tmp/qa-run.sh && sh -n /tmp/qa-sample.sh && echo SYNTAX_OK" | Out-String)
  if ($syntax -match "SYNTAX_OK") { break }
  Start-Sleep -Seconds 2
  & $adb start-server 2>&1 | Out-Null
  Start-Sleep -Seconds 2
}
if ($syntax -notmatch "SYNTAX_OK") {
  throw "设备端夹具脚本语法检查失败: $syntax"
}

$envLines = @(
  "export R3_BIN=$bin",
  "export R3_EXPECT_MD5=$ExpectedMd5",
  "export R3_RESTORE_CONFIG=$(if ($NoRestore) { '0' } else { '1' })",
  "export R3_CLEAR_LIBRARY=$(if ($ClearLibrary) { '1' } else { '0' })",
  "export R3_MEM=/tmp/qa-mem-$RunId.csv",
  "export R3_LOG=$deviceDir/qa-player-$RunId.log",
  "export R3_SAMPLE_INTERVAL=$SampleInterval"
)
# 长脚本必须只经 ScriptFile 推送，不能再把全文放到 adb shell 参数里。
if ($ScriptFile -and -not $Script) {
  $Script = [IO.File]::ReadAllText($ScriptFile)
}
# 观察窗口按脚本最后一个动作自动加长，否则 run.sh 只等 6 秒，后面的动作还没发生就收工。
$lastMs = 0
foreach ($m in [regex]::Matches($Script, '@(\d+)')) { $lastMs = [math]::Max($lastMs, [int]$m.Groups[1].Value) }
# $Settle 与 $settle 是同一个变量（PS 变量名不区分大小写），必须先在原值上取 max。
$settle = [math]::Max($settle, [math]::Ceiling($lastMs / 1000.0) + 8)
$envLines += "export R3_SETTLE=$settle"
$minTimeout = 1 + 12 + 2 + $settle + 12
if ($Timeout -lt $minTimeout) { $Timeout = $minTimeout }
if ($Prof) { $envLines += "export R3_PROF=1" }
if ($Trace) { $envLines += "export R3_TRACE=1" }
if ($AllocLog) { $envLines += "export R3_ALLOC_LOG=1" }
if ($Dump) { $envLines += "export R3_DUMP=1" }
if ($InputDbg) { $envLines += "export R3_INPUTDBG=1" }
if ($MusicDir) { $envLines += "export R3_MUSIC_DIR='$MusicDir'" }
if ($StateSrc) { $envLines += "export R3_STATE_SRC='$StateSrc'" }
if ($LibrarySrc) {
  & $adb push $LibrarySrc /tmp/qa-library-src.txt | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "QA push failed" }
  $envLines += "export R3_LIBRARY_SRC='/tmp/qa-library-src.txt'"
}
if ($ExtraEnv) { $envLines += $ExtraEnv }
if ($ScriptFile) {
  & $adb push $ScriptFile /tmp/qa-script.txt | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "QA push failed" }
  $envLines += "export R3_SCRIPT_FILE='/tmp/qa-script.txt'"
}
if ($TouchFile) {
  if ($Script -or $ScriptFile) { throw "TouchFile 不能与内部 Script/ScriptFile 同轮使用" }
  if ($ExtraEnv -match 'R3_UXPROBE=1' -and $ExtraEnv -notmatch 'R3_UX_DUMP_AT=') {
    # Use the post-trace signal, never export a partial ring during interaction.
    $envLines += "export R3_UX_DUMP_AT=9999999"
  }
  PushLf $TouchFile /tmp/qa-touch.sh
  if ((AdbShell "sh -n /tmp/qa-touch.sh && echo SYNTAX_OK" | Out-String) -notmatch 'SYNTAX_OK') { throw "Bad touch script" }
  Copy-Item $TouchFile (Join-Path $runDir "touch.sh")
  $envLines += "export R3_TOUCH_FILE='/tmp/qa-touch.sh'"
  $lastMs = [math]::Max($lastMs, $TouchTailMs)
  $settle = [math]::Max($settle, [math]::Ceiling($lastMs / 1000.0) + 8)
  $envLines = @($envLines | Where-Object { $_ -notmatch '^export R3_SETTLE=' })
  $envLines += "export R3_SETTLE=$settle"
  $minTimeout = 1 + 12 + 2 + $settle + 12
  if ($Timeout -lt $minTimeout) { $Timeout = $minTimeout }
}
$envLocal = Join-Path $runDir "qa.env"
WriteLf $envLocal $envLines
& $adb push $envLocal /tmp/qa.env | Out-Null
if ($LASTEXITCODE -ne 0) { throw "QA push failed" }

$started = Get-Date
$invokeDescriptor = if ($ScriptFile) { "script_file=$ScriptFile; actions=$([regex]::Matches($Script, '@\d+').Count)" } else { $Script }
"$($started.ToString('o'))`t$Version`t$invokeDescriptor" | Out-File -Encoding utf8 (Join-Path $runDir "invoke.txt")
$safeScript = if ($ScriptFile) { "" } else { ($Script -replace "'", "") }
$job = Start-Job -ScriptBlock {
  param($adb, $safeScript)
  & $adb shell "sh /tmp/qa-run.sh '$safeScript'" 2>&1
} -ArgumentList $adb, $safeScript

Wait-Job $job -Timeout $Timeout | Out-Null
$timedOut = $job.State -eq "Running"
if ($timedOut) {
  Stop-Job $job
  # Stop-Job 不会杀掉 Start-Job 里拉起的 adb.exe，残留会话会让后续 pull 一起卡住。
  Start-Sleep -Milliseconds 500
  & $adb start-server 2>&1 | Out-Null
}
Receive-Job $job | Out-File -Encoding utf8 (Join-Path $runDir "run-console.txt")
Remove-Job $job -Force

$elapsed = ((Get-Date) - $started).TotalSeconds
Start-Sleep -Milliseconds 500
& $adb pull "$deviceDir/qa-player-$RunId.log" (Join-Path $runDir "player.log") 2>&1 | Out-Null
& $adb pull "/tmp/qa-mem-$RunId.csv" (Join-Path $runDir "memory.csv") 2>&1 | Out-Null
# state 小、library 500KB：只拉 state；/tmp 是 tmpfs（27MB），每轮留一份 library
# 副本会吃掉真机内存并让后面的轮次接近 OOM，已在批跑中实际踩到过。
& $adb pull "$deviceDir/state.txt" (Join-Path $runDir "state.txt") 2>&1 | Out-Null
if ($TouchFile) {
  & $adb pull /tmp/qa-stress20.csv (Join-Path $runDir "stress-memory.csv") 2>&1 | Out-Null
  & $adb pull "$deviceDir/uxframes.csv" (Join-Path $runDir "uxframes.csv") 2>&1 | Out-Null
  & $adb pull "$deviceDir/qa-touch-events.log" (Join-Path $runDir "touch-events.log") 2>&1 | Out-Null
}
# 身份核对：跑的是哪个可执行文件，而不是只看进程名。
$pidText = (AdbShell "pidof r3player" | Out-String).Trim()
if ($pidText -notmatch '^\d+$') { $pidText = "INVALID" }
$exeText = if ($pidText -ne "INVALID") { (AdbShell "readlink /proc/$pidText/exe" | Out-String).Trim() } else { "NONE" }
AdbShell "dmesg | grep -E 'oom|Killed process|anon-rss' | tail -8" | Out-File -Encoding utf8 (Join-Path $runDir "device-tail.txt")
$identityText = "pid=$pidText`nexe=$exeText"
if ($exeText -eq "/usr/data/r3dev/r3player" -or $exeText -like "/usr/data/r3dev/qa/*") {
  $deviceMd5 = (AdbShell "md5sum /proc/$pidText/exe" | Out-String).Trim()
  $identityText += "`nmd5=$deviceMd5"
}
$identityText | Out-File -Encoding utf8 (Join-Path $runDir "identity.txt")

# 截图：R3_DUMP 会把停稳帧写到 frame.raw，这里拉回并转 PNG，便于人工核对界面。
if ($Dump) {
  & $adb pull "$deviceDir/frame.raw" (Join-Path $runDir "frame.raw") 2>&1 | Out-Null
  $raw = Join-Path $runDir "frame.raw"
  if (Test-Path $raw) {
    python (Join-Path $PSScriptRoot "../../tools/fb2png.py") $raw (Join-Path $runDir "frame.png") 480 720 2>&1 | Out-Null
  }
}

$logPath = Join-Path $runDir "player.log"
$result = [pscustomobject]@{
  ExpectedMd5 = $ExpectedMd5
  RunId     = $RunId
  Version   = $Version
  Seconds   = [math]::Round($elapsed, 1)
  TimedOut  = $timedOut
  Running   = $pidText
  Exe       = $exeText
  LogBytes  = if (Test-Path $logPath) { (Get-Item $logPath).Length } else { 0 }
  Dir       = $runDir
}
$result | ConvertTo-Json | Out-File -Encoding utf8 (Join-Path $runDir "run.json")
$result | Format-List
$required = @("player.log", "memory.csv", "state.txt")
if ($TouchFile) {
  $required += "touch-events.log"
  if ($ExtraEnv -match "R3_UXPROBE=1") { $required += "uxframes.csv" }
  if ($ExtraEnv -match "R3_SCENE=stress(\s|$)") { $required += "stress-memory.csv" }
}
foreach ($name in $required) {
  if (!(Test-Path (Join-Path $runDir $name)) -or (Get-Item (Join-Path $runDir $name)).Length -eq 0) {
    throw "Missing evidence: $runDir/$name"
  }
}
if ($timedOut -or $exeText -ne $bin -or $deviceMd5 -notlike "$ExpectedMd5 *" -or
    !(Select-String -Quiet -Pattern "QA_RUN_DONE" -Path (Join-Path $runDir "run-console.txt"))) {
  throw "Invalid run: $runDir"
}

# Keep failed evidence intact. Never remove artifacts from an unverified process.
if (!$KeepLog) {
  $cleanup = "/tmp/qa-mem-$RunId.csv $deviceDir/qa-player-$RunId.log"
  if ($TouchFile) { $cleanup += " $deviceDir/uxframes.csv $deviceDir/qa-touch-events.log /tmp/qa-stress20.csv" }
  AdbShell "rm -f $cleanup" | Out-Null
}
