#Requires -RunAsAdministrator
param(
    [string]$Executable = "$PSScriptRoot\..\target\release\deploy-runner.exe",
    [string]$MigrationId = '',
    [string]$Operator = [Security.Principal.WindowsIdentity]::GetCurrent().Name
)
$ErrorActionPreference = 'Stop'
$bin = Join-Path $env:ProgramFiles 'DeployRunnerService'
$data = Join-Path $env:ProgramData 'DeployRunner'
$account = 'NT SERVICE\DeployRunner'
if (Get-Service DeployRunner -ErrorAction SilentlyContinue) {throw 'Service already exists. Stop and uninstall the old service before replacing it.'}
if (!(Test-Path -LiteralPath $Executable -PathType Leaf)) {throw 'Missing release executable.'}
foreach ($folder in @($bin,$data)) {
    if (Test-Path -LiteralPath $folder) {
        if ((Get-Item -LiteralPath $folder).Attributes -band [IO.FileAttributes]::ReparsePoint) {throw "Unexpected link $folder"}
        if (!(Test-Path -LiteralPath "$folder\runner-managed")) {throw "Existing directory not managed by Deploy Runner: $folder"}
    } else {
        New-Item -ItemType Directory -Path $folder | Out-Null
        New-Item -ItemType File -Path "$folder\runner-managed" | Out-Null
    }
}
if ($MigrationId -and ($MigrationId -notmatch '^[a-f0-9]{32}$' -or (Test-Path "$data\runner.db"))) {throw 'Existing service database cannot be overwritten.'}
$exe = Join-Path $bin 'deploy-runner.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
& sc.exe create DeployRunner binPath= ('"'+$exe+'" --service') start= demand obj= $account
if ($LASTEXITCODE) {throw 'Service registration failed'}
try {
    & icacls.exe $data /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' "$($account):(OI)(CI)M" "$($Operator):(OI)(CI)M"
    if ($LASTEXITCODE) {throw 'ACL setup failed'}
    if ($MigrationId) {
        Set-Content -LiteralPath "$data\ready-$MigrationId" -Value 'ready'
        $deadline=(Get-Date).AddMinutes(15)
        while (!(Test-Path -LiteralPath "$data\done-$MigrationId")) {
            if ((Get-Date) -gt $deadline -or (Test-Path -LiteralPath "$data\abort-$MigrationId")) {throw 'Migration stopped'}
            Start-Sleep -Milliseconds 350
        }
    }
    Set-Content -LiteralPath "$data\installed" -Value 'DeployRunner'
    Set-Service DeployRunner -StartupType Automatic
    Start-Service DeployRunner
    if ($MigrationId) {
        $deadline=(Get-Date).AddMinutes(3)
        while (!(Test-Path -LiteralPath "$data\online-$MigrationId")) {
            if ((Get-Date) -gt $deadline -or (Get-Service DeployRunner).Status -ne 'Running') {throw 'Service startup failed'}
            Start-Sleep -Milliseconds 350
        }
    }
    Get-Service DeployRunner
} catch {
    Stop-Service DeployRunner -ErrorAction SilentlyContinue
    if (Test-Path "$data\installed") {Remove-Item -LiteralPath "$data\installed"}
    & sc.exe delete DeployRunner
    throw
}
