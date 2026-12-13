#Requires -RunAsAdministrator
$ErrorActionPreference='Stop'
$data = Join-Path $env:ProgramData 'DeployRunner'
$service = Get-CimInstance Win32_Service -Filter "Name='DeployRunner'"
if (!$service -or $service.StartName -ne 'NT SERVICE\DeployRunner' -or !(Test-Path "$data\runner-managed")) {throw 'Managed service not found'}
Stop-Service DeployRunner
& sc.exe delete DeployRunner
if ($LASTEXITCODE) {throw 'Service removal failed'}
Remove-Item -LiteralPath "$data\installed"
Write-Output "Runner stopped. Data preserved in $data."
