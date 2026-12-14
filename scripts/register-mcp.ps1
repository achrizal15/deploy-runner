param(
    [Parameter(Mandatory=$true)][string]$Workspace,
    [string]$Runner = (Join-Path $PSScriptRoot '..\release\latest\deploy-runner.exe'),
    [string]$Name = 'deploy_runner',
    [switch]$Replace
)
$ErrorActionPreference='Stop'
$root = Get-Item -LiteralPath $Workspace
if (!$root.PSIsContainer -or !$root.Parent -or $root.FullName -notmatch '^[a-zA-Z]:\\') {
    throw 'Select a local workspace folder, not an entire drive.'
}
$exe = Get-Item -LiteralPath $Runner
$version = $exe.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$' -or [version]$version -lt [version]'0.3.5') {
    throw 'Deploy Runner 0.3.5 or later is required.'
}
$null = Get-Command codex -ErrorAction Stop
$hash = (Get-FileHash -LiteralPath $exe.FullName -Algorithm SHA256).Hash
# Pin a private copy so a long-running MCP session never locks desktop updates.
$folder = Join-Path $env:LOCALAPPDATA ("DeployRunner\mcp\v" + $version + "-" + $hash.Substring(0,12))
$bin = Join-Path $folder 'deploy-runner.exe'
$existing = & codex mcp get $Name --json 2>$null
if ($LASTEXITCODE -eq 0) {
    $entry = ($existing | ConvertFrom-Json).transport
    if ($entry.command -eq $bin -and ($entry.args -join '|') -eq "--mcp|--root|$($root.FullName)" -and (Test-Path -LiteralPath $bin) -and (Get-FileHash -LiteralPath $bin).Hash -eq $hash) {
        Write-Output 'Deploy Runner MCP is already registered.'
        return
    }
    if (!$Replace) { throw "MCP server $Name already exists. Select another -Name or use -Replace." }
}
$null = New-Item -ItemType Directory -Force -Path $folder
if (!(Test-Path -LiteralPath $bin)) { [IO.File]::Copy($exe.FullName,$bin) }
if ((Get-FileHash -LiteralPath $bin -Algorithm SHA256).Hash -ne $hash) {throw 'MCP copy differs from runner binary.'}
& codex mcp add $Name -- $bin --mcp --root $root.FullName
if ($LASTEXITCODE -ne 0) { throw 'Could not register MCP server.' }
