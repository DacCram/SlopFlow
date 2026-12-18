<#
.SYNOPSIS
  Builds SlopFlow-<version>-portable-x64.zip from a finished release build.

.DESCRIPTION
  Mirrors what the NSIS bundle installs next to the exe (see src-tauri/tauri.conf.json and
  src-tauri/tauri.windows.conf.json):

    <exe>                    the main binary (slopflow.exe)
    *.dll next to the exe    runtime DLLs cargo/transcribe-cpp placed in target\release
    transcribe-libs\*        -> zip root  (tauri.windows.conf.json: "transcribe-libs": ".")
                             transcribe/ggml/Vulkan backend DLLs + staged VC++ runtime DLLs
                             (src-tauri/build.rs); skipped per file when already present
    resources\**             -> resources\ (tauri.windows.conf.json: "resources": "resources")
    Data\                    empty folder (portable data root, see src-tauri/src/portable.rs)
    portable                 marker file, exact content "SlopFlow Portable Mode" (no newline)

  No admin rights, no registry access, no network. Nothing is built; it only copies.

.PARAMETER Exe
  Path to the release exe. Default: <repo>\src-tauri\target\release\slopflow.exe

.PARAMETER Out
  Output directory for the zip. Default: <repo>\dist-portable

.PARAMETER SrcTauri
  The src-tauri directory holding tauri.conf.json, resources\ and transcribe-libs\.
  Default: <repo>\src-tauri
#>
[CmdletBinding()]
param(
  [string]$Exe,
  [string]$Out,
  [string]$SrcTauri
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
if (-not $SrcTauri) { $SrcTauri = Join-Path $repo 'src-tauri' }
if (-not $Exe) { $Exe = Join-Path $SrcTauri 'target\release\slopflow.exe' }
if (-not $Out) { $Out = Join-Path $repo 'dist-portable' }

if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { throw "Exe not found: $Exe" }
$exeFile = Get-Item -LiteralPath $Exe
$exeDir = $exeFile.DirectoryName

$conf = Get-Content -LiteralPath (Join-Path $SrcTauri 'tauri.conf.json') -Raw | ConvertFrom-Json
$version = $conf.version
if (-not $version) { throw 'No version in tauri.conf.json' }

$zipName = "SlopFlow-$version-portable-x64.zip"
$stage = Join-Path ([System.IO.Path]::GetTempPath()) ("slopflow-portable-" + [guid]::NewGuid().ToString('N'))
$root = Join-Path $stage "SlopFlow-$version-portable-x64"
New-Item -ItemType Directory -Force -Path $root | Out-Null

try {
  # 1. exe
  Copy-Item -LiteralPath $exeFile.FullName -Destination (Join-Path $root $exeFile.Name)

  # 2. DLLs sitting next to the exe
  Get-ChildItem -LiteralPath $exeDir -Filter '*.dll' -File -ErrorAction SilentlyContinue |
    ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $root $_.Name) }

  # 3. transcribe-libs -> root (do not overwrite what is already there)
  $libs = Join-Path $SrcTauri 'transcribe-libs'
  if (Test-Path -LiteralPath $libs -PathType Container) {
    Get-ChildItem -LiteralPath $libs -File | ForEach-Object {
      $dest = Join-Path $root $_.Name
      if (-not (Test-Path -LiteralPath $dest)) { Copy-Item -LiteralPath $_.FullName -Destination $dest }
    }
  } else {
    Write-Warning "transcribe-libs not found at $libs; the zip will only contain DLLs found next to the exe."
  }

  # 4. resources\ tree
  $res = Join-Path $SrcTauri 'resources'
  if (Test-Path -LiteralPath $res -PathType Container) {
    Copy-Item -LiteralPath $res -Destination (Join-Path $root 'resources') -Recurse
  } else {
    throw "resources directory not found: $res"
  }

  # 5. portable data dir + marker (exact bytes, no BOM, no newline)
  New-Item -ItemType Directory -Force -Path (Join-Path $root 'Data') | Out-Null
  [System.IO.File]::WriteAllBytes((Join-Path $root 'portable'), [System.Text.Encoding]::ASCII.GetBytes('SlopFlow Portable Mode'))

  # 6. zip via System.IO.Compression directly so the empty Data\ folder is stored as a directory entry
  New-Item -ItemType Directory -Force -Path $Out | Out-Null
  $zipPath = Join-Path (Resolve-Path -LiteralPath $Out).Path $zipName
  if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }

  Add-Type -AssemblyName System.IO.Compression
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $zip = [System.IO.Compression.ZipFile]::Open($zipPath, 'Create')
  try {
    $prefixLen = $root.Length + 1
    $topName = Split-Path -Leaf $root
    Get-ChildItem -LiteralPath $root -Recurse -Force | ForEach-Object {
      $rel = $_.FullName.Substring($prefixLen).Replace('\', '/')
      $entry = "$topName/$rel"
      if ($_.PSIsContainer) {
        [void]$zip.CreateEntry($entry + '/')
      } else {
        [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $entry, 'Optimal')
      }
    }
  } finally {
    $zip.Dispose()
  }

  $hash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash
  Write-Host "Wrote $zipPath"
  Write-Host "SHA-256 $hash"
} finally {
  Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
}
