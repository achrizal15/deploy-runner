param([string]$Exe="$PSScriptRoot\..\target\release\deploy-runner.exe")
$ErrorActionPreference='Stop'
$dir=New-Item -ItemType Directory -Path (Join-Path $env:TEMP ("runner-upgrade-"+[guid]::NewGuid().ToString('N')))
$env:DEPLOY_RUNNER_DATA=$dir.FullName
$env:DR_TEST='1'
$env:DR_NEW="$dir\asset.exe"
$env:DR_EXE="$dir\deploy-runner.exe"
Copy-Item -LiteralPath $Exe -Destination $env:DR_NEW
Copy-Item -LiteralPath $Exe -Destination $env:DR_EXE
$env:DR_HASH=(Get-FileHash $Exe).Hash
$testProcess=Start-Process -FilePath $env:DR_EXE -ArgumentList '--worker' -PassThru -WindowStyle Hidden
try {
 for($i=0;$i -lt 80 -and !(Test-Path "$dir\worker.lock");$i++){Start-Sleep -Milliseconds 100}
 if (!(Test-Path "$dir\worker.lock")) {throw 'Test worker did not start'}
} finally {if (!$testProcess.HasExited){$testProcess.Kill();$testProcess.WaitForExit()}}
$script=Get-Content "$PSScriptRoot\apply-update.ps1" -Raw
# Do not invoke service management or elevation in this test.
$mock={function Invoke-ServiceUpdate([string]$Action){
  if ($env:TEST_FAILURE -eq 'yes'){ throw 'simulated failure' }
  Set-Content -LiteralPath "$dir\service.txt" -Value $Action
}}
$script=$script.Substring(0,$script.IndexOf('$helper={'))+$mock.ToString()+[Environment]::NewLine+$script.Substring($script.IndexOf('function Invoke-RunnerCheck'))
if ($script.Contains('RunAs')){ throw 'Test isolation failed' }
foreach($case in @('portable','installed','service','rollback','bad-digest')){
 $env:DR_SERVICE=if($case -in @('service','rollback')){'yes'}else{'no'}
 $env:TEST_FAILURE=if($case -eq 'rollback'){'yes'}else{'no'}
 if($case -eq 'bad-digest'){$env:DR_HASH='invalid'}
 & ([scriptblock]::Create($script))
 $result=Get-Content "$dir\result.txt" -Raw
 if ($case -eq 'service' -and !(Test-Path "$dir\service.txt")){throw 'Missing service call'}
 if ($case -eq 'rollback') {if ($result -notmatch 'simulated failure'){throw $result}}
 elseif ($case -eq 'bad-digest') {if ($result -notmatch 'Download changed'){throw $result}}
 elseif ($result.Trim() -ne 'Success'){throw $result}
 if ((Get-FileHash $env:DR_EXE).Hash -ne (Get-FileHash $Exe).Hash){throw 'Unexpected executable'}
 Write-Output "$case OK"
}

