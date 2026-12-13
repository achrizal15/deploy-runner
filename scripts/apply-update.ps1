$ErrorActionPreference='Stop'
$exe=$env:DR_EXE
$new=$env:DR_NEW
$hash=$env:DR_HASH
$dir=Split-Path $new
$bak="$exe.previous"
$service=$env:DR_SERVICE -eq 'yes'
$helper={
 param([string]$Source,[string]$Expected,[string]$Action)
 $ErrorActionPreference='Stop'
 $bin=Join-Path $env:ProgramFiles 'DeployRunnerService'
 $svc=Join-Path $bin 'deploy-runner.exe'
 if (!(Test-Path "$bin\runner-managed") -or (Get-Item $bin).Attributes -band [IO.FileAttributes]::ReparsePoint) {throw 'Unmanaged service'}
 if ($Action -eq 'install') {
   Copy-Item -LiteralPath $Source -Destination "$svc.next" -Force
   if ((Get-FileHash -LiteralPath "$svc.next").Hash -ne $Expected) {throw 'Service digest mismatch'}
   Stop-Service DeployRunner
   try {
     [IO.File]::Replace("$svc.next",$svc,"$svc.previous")
     Start-Service DeployRunner
   } catch {
     if ((Test-Path "$svc.previous") -and (Get-FileHash $svc).Hash -eq $Expected) {[IO.File]::Copy("$svc.previous",$svc,$true)}
     Start-Service DeployRunner
     throw
   }
 } else {
   Stop-Service DeployRunner
   [IO.File]::Copy("$svc.previous",$svc,$true)
   Start-Service DeployRunner
 }
}
function Invoke-ServiceUpdate([string]$Action){
 $code="& { $helper } '"+$new.Replace("'","''")+"' '$hash' '$Action'"
 $arg=[Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
 $proc=Start-Process "$PSHOME\powershell.exe" -ArgumentList "-NoProfile -NonInteractive -EncodedCommand $arg" -PassThru -Wait -Verb RunAs -WindowStyle Hidden
 if ($proc.ExitCode -ne 0){throw 'Service update cancelled or failed'}
}
function Invoke-RunnerCheck([string]$File,[string]$Arg){
 $p=Start-Process -FilePath $File -ArgumentList $Arg -WindowStyle Hidden -Wait -PassThru
 if ($p.ExitCode -ne 0){throw "Check failed $Arg"}
}
$switched=$false
$replaced=$false
try {
 if ($env:DR_PID) {Wait-Process -Id ([int]$env:DR_PID) -Timeout 60 -ErrorAction SilentlyContinue}
 if ((Get-FileHash -LiteralPath $new).Hash -ne $hash) {throw 'Download changed'}
 $next="$exe.next"
 Copy-Item -LiteralPath $new -Destination $next -Force
 if ((Get-FileHash -LiteralPath $next).Hash -ne $hash) {throw 'Incorrect staged version'}
 [IO.File]::Replace($next,$exe,$bak)
 $replaced=$true
 Invoke-RunnerCheck $exe '--verify-update'
 if ($service) {Invoke-ServiceUpdate 'install';$switched=$true}
 Invoke-RunnerCheck $exe '--complete-update'
 Set-Content -LiteralPath "$dir\result.txt" -Value 'Success'
} catch {
 $message=$_.Exception.Message
 if ($replaced) {[IO.File]::Copy($bak,$exe,$true)}
 if ($switched) {Invoke-ServiceUpdate 'restore'}
 Set-Content -LiteralPath "$dir\result.txt" -Value $message
 Invoke-RunnerCheck $exe '--complete-update'
}
if (!$env:DR_TEST) {Start-Process -FilePath $exe -WindowStyle Normal}

