<#
 SlopFlow P0-B cleanup-LLM benchmark launcher.
 - waits (check every 60 s, give up after 120 min -> results flagged machine busy) until no build processes
   (cargo, rustc, cl, link, MSBuild, cmake) and no `handy` process are running, so GPU/CPU timings are clean
 - runs run_bench.py inside the bench venv (stdlib only; `python -I` isolated mode)
 Large data lives OUTSIDE the repo: $Root (binaries, models, venv, per-config results).
 Usage: powershell -File run.ps1 [-Models all] [-Backends CUDA,Vulkan] [-Specs off,ngram] [-Modes slopflow,native] [-Limit 0] [-Resume]
#>
param(
  [string]$Root = "C:\dev\slopflow-bench\llm",
  [string]$Models = "all",
  [string]$Backends = "CUDA,Vulkan",
  [string]$Specs = "off,ngram",
  [string]$Modes = "slopflow,native",
  [int]$Limit = 0,
  [switch]$Resume,
  [switch]$NoWait
)
$ErrorActionPreference = "Stop"
$env:SLOPFLOW_LLM_BENCH = $Root
$busyNames = "cargo","rustc","cl","link","MSBuild","cmake","handy"
$busy = $false
if (-not $NoWait) {
  $t0 = Get-Date
  while ($true) {
    $p = Get-Process -Name $busyNames -ErrorAction SilentlyContinue
    if (-not $p) { break }
    if (((Get-Date) - $t0).TotalMinutes -ge 120) { $busy = $true; Write-Warning "machine busy after 120 min ($(($p.Name | Sort-Object -Unique) -join ', ')): proceeding, results flagged machine_busy"; break }
    Write-Host ("{0} waiting for: {1}" -f (Get-Date -Format s), (($p.Name | Sort-Object -Unique) -join ", "))
    Start-Sleep -Seconds 60
  }
}
$py = Join-Path $Root "venv\Scripts\python.exe"
$args = @("-I", (Join-Path $PSScriptRoot "run_bench.py"), "--models", $Models, "--backends", $Backends, "--specs", $Specs, "--modes", $Modes)
if ($Limit -gt 0) { $args += @("--limit", $Limit) }
if ($Resume) { $args += "--resume" }
if ($busy) { $args += "--machine-busy" }
& $py @args
if ($LASTEXITCODE -ne 0) { throw "run_bench.py failed ($LASTEXITCODE)" }
& $py -I (Join-Path $PSScriptRoot "report.py") $Root
