param([switch]$SkipBuild)
$ErrorActionPreference='Stop'
Set-Location (Join-Path $PSScriptRoot '..')
. .\scripts\env.ps1
if (!$SkipBuild) {
 $env:CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/builder"+[char]31+"--remap-path-prefix=$((Get-Location).Path)=/deploy-runner"
 npm.cmd run tauri -- build --bundles nsis
 if ($LASTEXITCODE) {throw 'Build failed'}
}
$exe=Get-Item target\release\deploy-runner.exe
$version=$exe.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid product version' }
$target=New-Item -ItemType Directory -Force -Path "release\versions\v$version"
$setup="DeployRunner-$version-Setup.exe"
$zip="DeployRunner-$version-Portable.zip"
Copy-Item -LiteralPath "target\release\bundle\nsis\Deploy Runner_$($version)_x64-setup.exe" -Destination "$target\$setup" -Force
Copy-Item -LiteralPath $exe.FullName -Destination "$target\deploy-runner.exe" -Force
Compress-Archive -LiteralPath "$target\deploy-runner.exe" -DestinationPath "$target\$zip" -Force
$manifest=[ordered]@{version=$version;sha256=(Get-FileHash "$target\deploy-runner.exe").Hash.ToLowerInvariant();installer=(Get-FileHash "$target\$setup").Hash.ToLowerInvariant();portable=(Get-FileHash "$target\$zip").Hash.ToLowerInvariant()}
$manifest | ConvertTo-Json | Set-Content "$target\latest.json" -Encoding ASCII
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/sign-release.ps1 -Directory $target.FullName
if ($LASTEXITCODE) {throw 'Signing failed'}
$latest=New-Item -ItemType Directory -Force -Path release\latest
Copy-Item "$target\deploy-runner.exe" "$latest\deploy-runner.exe" -Force
Copy-Item "$target\$setup" "$latest\DeployRunner-Setup.exe" -Force
Copy-Item "$target\latest.json" "$latest\latest.json" -Force
Copy-Item "$target\latest.json.sig" "$latest\latest.json.sig" -Force
Write-Host "Packaged v$version in $target"

