# 功能测试批跑（QA-05 起）：每项一次运行，带截图，便于人工核对界面状态。
# 用法：.\func-run.ps1 -Suite sys [-Version baseline]
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)][string]$Suite,
  [ValidateSet("baseline", "candidate")][string]$Version = "baseline",
  [int]$Rounds = 1,
  [string]$Prefix = "qa"
)
$ErrorActionPreference = "Continue"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$invoke = Join-Path $here "invoke.ps1"
$unlock = "drag:240,620,240,250@1500"

$suites = @{
  # QA-05 系统：锁屏、桌面、四图标、快捷面板、快速导航压力
  sys = @(
    @{ Id = "lock"; Script = ""; Settle = 8 }
    @{ Id = "home"; Script = "$unlock"; Settle = 9 }
    @{ Id = "pages"; Script = "$unlock;tap:328,414@5000;tap:52,80@6200;tap:152,584@7400;drag:2,400,320,400@8600;tap:328,584@9800"; Settle = 13 }
    @{ Id = "sheet"; Script = "$unlock;drag:240,10,240,300@4500"; Settle = 10 }
    @{ Id = "stress"; Script = "$unlock;tap:152,414@4500;drag:2,400,320,400@5300;tap:328,414@6100;tap:52,80@6900;tap:328,584@7700;drag:2,400,320,400@8500;tap:152,584@9300;drag:2,400,320,400@10100;tap:152,414@10900;drag:2,400,320,400@11700;tap:328,414@12500;tap:52,80@13300;tap:328,584@14100;drag:2,400,320,400@14900;tap:152,584@15700;drag:2,400,320,400@16500"; Settle = 20 }
  )
  # QA-06 播放：封面页起播、暂停/继续、切歌、seek（坐标来自 player.rs）
  play = @(
    @{ Id = "nowplaying"; Script = "$unlock;tap:152,414@4500;tap:240,250@6000"; Settle = 12 }
    @{ Id = "controls"; Script = "$unlock;tap:152,414@4500;tap:240,250@6000;tap:240,660@7500;tap:240,660@8500;tap:340,660@9500;tap:140,660@10500;drag:100,589,320,589@11500"; Settle = 16 }
  )
  # QA-07 曲库：四分类、搜索提交
  lib = @(
    @{ Id = "tabs"; Script = "$unlock;tap:152,414@4500;tap:184,171@6000;tap:296,171@7000;tap:408,171@8000;tap:120,171@9000"; Settle = 13 }
    @{ Id = "search"; Script = "$unlock;tap:152,414@4500;tap:428,86@6000;tap:128,543@6800;tap:102,601@7400;tap:33,485@8000;tap:421,657@8600"; Settle = 14 }
  )
  # QA-08 设置：根页
  set = @(
    @{ Id = "root"; Script = "$unlock;tap:328,584@4500"; Settle = 11 }
  )
  # QA-08 设置二级页：声音、显示与亮度（返回按钮与侧滑两种退出）
  set2 = @(
    @{ Id = "sound"; Script = "$unlock;tap:328,584@4500;tap:240,600@6200"; Settle = 12 }
    @{ Id = "pairs"; Script = "$unlock;tap:328,584@4500;tap:240,600@6200;tap:52,80@7600;tap:240,496@8600"; Settle = 13 }
  )
}

if (-not $suites.ContainsKey($Suite)) { throw "未知套件 $Suite" }
foreach ($c in $suites[$Suite]) {
  for ($r = 1; $r -le $Rounds; $r++) {
    $runId = "$Prefix-$Suite-$($c.Id)-r$r"
    Write-Host "=== $runId"
    try {
      & $invoke -RunId $runId -Version $Version -Script $c.Script -Prof -Dump -Settle $c.Settle | Out-String | Write-Host
    } catch {
      Write-Host "FAILED $runId : $($_.Exception.Message)"
    }
    Start-Sleep -Seconds 3
  }
}
