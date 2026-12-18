<#
 .SYNOPSIS  Reproduce BENCHMARKS sections 2-3 (ASR latency/VRAM/RAM + accuracy) with one command.
 .EXAMPLE   .\scripts\bench\asr\run.ps1 -Binary C:\dev\SlopFlow\src-tauri\target\release\handy.exe
 .EXAMPLE   .\scripts\bench\asr\run.ps1 -Binary ...\debug\handy.exe -Quick     # smoke test only
 Data (models, corpus, venv, portable app copy) lives in C:\dev\slopflow-bench\asr (override: $env:SLOPFLOW_BENCH_ROOT).
#>
param(
  [string]$Binary = (Join-Path $PSScriptRoot '..\..\..\src-tauri\target\release\handy.exe'),
  [string]$Models = 'parakeet-unified-en-0.6b,cohere-transcribe-2.0-nano,cohere-transcribe-2.0,Qwen3-ASR-1.7B,whisper-large-v3-turbo,parakeet-tdt-0.6b-v2,parakeet-tdt-0.6b-v3',
  [string]$Backends = 'vulkan,cpu,cuda',
  [switch]$Quick,
  [switch]$Force,
  [switch]$SkipLatency,
  [switch]$SkipAccuracy
)
$ErrorActionPreference = 'Stop'
$root = if ($env:SLOPFLOW_BENCH_ROOT) { $env:SLOPFLOW_BENCH_ROOT } else { 'C:\dev\slopflow-bench\asr' }
$py = Join-Path $root 'venv\Scripts\python.exe'
if (-not (Test-Path $py)) {
  New-Item -ItemType Directory -Force $root | Out-Null
  py -3 -m venv (Join-Path $root 'venv')
  & $py -m pip install --quiet numpy scipy soundfile jiwer psutil requests
}
$Binary = (Resolve-Path $Binary).Path
$a = @('run_bench.py', '--binary', $Binary, '--models', $Models, '--backends', $Backends)
if ($Quick) { $a += '--quick' }
if ($Force) { $a += '--force' }
if ($SkipLatency) { $a += '--skip-latency' }
if ($SkipAccuracy) { $a += '--skip-accuracy' }
Push-Location $PSScriptRoot
try { & $py @a; if ($LASTEXITCODE -ne 0) { throw "run_bench.py exited with $LASTEXITCODE" } } finally { Pop-Location }
