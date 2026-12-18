# Builds a signed SlopFlow release and publishes it to GitHub (DacCram/SlopFlow) so the
# in-app "Update" button can install it.
#
#   & scripts\release.ps1 -Version 0.11.0 -Notes "What changed"   # build + publish
#   & scripts\release.ps1 -Version 0.11.0 -SkipPublish            # build only
#
# The updater signing key lives OUTSIDE the repo (default C:\dev\slopflow-bench\keys) and is
# never committed; its public half is `plugins.updater.pubkey` in src-tauri/tauri.conf.json.
# CI keeps `createUpdaterArtifacts: false`; only this script turns it on, so CI needs no key.
# Run from the Terminal panel (native toolchain, outside the Claude app's file virtualization).
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Notes = '',
    [string]$KeyFile = 'C:\dev\slopflow-bench\keys\slopflow-updater.key',
    [string]$Repo = 'DacCram/SlopFlow',
    [switch]$SkipPublish
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must be MAJOR.MINOR.PATCH" }
if (-not (Test-Path $KeyFile)) { throw "Updater signing key not found at $KeyFile" }

# 1. Version in the three places Tauri and Cargo read it.
$utf8 = [Text.UTF8Encoding]::new($false)
function Set-VersionIn([string]$path, [string]$pattern, [string]$replacement) {
    $text = [IO.File]::ReadAllText($path)
    $new = [regex]::Replace($text, $pattern, $replacement, 1)
    [IO.File]::WriteAllText($path, $new, $utf8)
}
Set-VersionIn 'package.json' '"version":\s*"[^"]+"' ('"version": "' + $Version + '"')
Set-VersionIn 'src-tauri\tauri.conf.json' '"version":\s*"[^"]+"' ('"version": "' + $Version + '"')
Set-VersionIn 'src-tauri\Cargo.toml' '(?m)^version = "[^"]+"' ('version = "' + $Version + '"')

# 2. Signed build (NSIS installer + .sig).
$env:TAURI_SIGNING_PRIVATE_KEY = [IO.File]::ReadAllText($KeyFile)
# PowerShell deletes a variable set to '', so the key has a password, kept beside it.
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = [IO.File]::ReadAllText(($KeyFile -replace '\.key$', '.password')).Trim()
# Native tools write progress to stderr; Windows PowerShell 5.1 turns that into a terminating
# error under 'Stop', so judge them by exit code only.
$ErrorActionPreference = 'Continue'
try {
    $overlay = Join-Path ([IO.Path]::GetTempPath()) 'slopflow-release.conf.json'
    [IO.File]::WriteAllText($overlay, '{"bundle":{"createUpdaterArtifacts":true}}', $utf8)
    bun run tauri build --bundles nsis --config $overlay
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed ($LASTEXITCODE)" }
} finally {
    Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY, Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -ErrorAction SilentlyContinue
}
$ErrorActionPreference = 'Stop'

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'src-tauri\target' }
$nsisDir = Join-Path $target 'release\bundle\nsis'
$setup = Get-ChildItem $nsisDir -Filter "*_${Version}_x64-setup.exe" | Select-Object -First 1
if (-not $setup) { throw "No NSIS installer for $Version in $nsisDir" }
$sig = Get-Item ($setup.FullName + '.sig')
$assetName = "SlopFlow_${Version}_x64-setup.exe"

# 3. latest.json for the updater endpoint (releases/latest/download/latest.json).
$manifest = [ordered]@{
    version   = $Version
    notes     = $Notes
    pub_date  = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = [ordered]@{
        'windows-x86_64' = [ordered]@{
            signature = [IO.File]::ReadAllText($sig.FullName).Trim()
            url       = "https://github.com/$Repo/releases/download/v$Version/$assetName"
        }
    }
}
$out = Join-Path $target "release\slopflow-release-$Version"
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item $setup.FullName (Join-Path $out $assetName) -Force
Copy-Item $sig.FullName (Join-Path $out "$assetName.sig") -Force
[IO.File]::WriteAllText((Join-Path $out 'latest.json'), ($manifest | ConvertTo-Json -Depth 5), $utf8)
$hash = (Get-FileHash (Join-Path $out $assetName) -Algorithm SHA256).Hash
"SHA-256 $assetName $hash" | Tee-Object -FilePath (Join-Path $out 'SHA256SUMS.txt')

if ($SkipPublish) { "Built in $out (not published)"; exit 0 }

# 4. Publish. The release must be marked latest for the updater URL to resolve.
$body = if ($Notes) { $Notes } else { "SlopFlow $Version" }
$body += "`n`nSHA-256 ``$assetName``: ``$hash``"
$ErrorActionPreference = 'Continue'
gh release create "v$Version" --repo $Repo --title "SlopFlow $Version" --notes $body --latest `
    (Join-Path $out $assetName) (Join-Path $out "$assetName.sig") (Join-Path $out 'latest.json')
if ($LASTEXITCODE -ne 0) { throw "gh release create failed ($LASTEXITCODE)" }
"Published v$Version"
