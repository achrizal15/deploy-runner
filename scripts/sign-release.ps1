param([string]$Directory,[switch]$Initialize)
$ErrorActionPreference='Stop'
# The non-exportable signing key stays in the releasing Windows user's key store.
$params = New-Object System.Security.Cryptography.CspParameters(24)
$params.KeyContainerName = 'DeployRunner-release-v1'
$params.Flags = [Security.Cryptography.CspProviderFlags]::UseNonExportableKey
if (!$Initialize) { $params.Flags = [Security.Cryptography.CspProviderFlags]::UseExistingKey }
$rsa = New-Object Security.Cryptography.RSACryptoServiceProvider(3072,$params)
$pub = Join-Path $PSScriptRoot '..\src-tauri\release-public.xml'
if ($Initialize -and !(Test-Path $pub)) { Set-Content -Path $pub -Value $rsa.ToXmlString($false) -Encoding ASCII }
if ((Get-Content $pub -Raw).Trim() -cne $rsa.ToXmlString($false)) {throw 'Signing identity does not match release key.'}
if (!$Directory) {return}
$manifest=Join-Path $Directory 'latest.json'
$signature=$rsa.SignData([IO.File]::ReadAllBytes($manifest),'SHA256')
Set-Content "$manifest.sig" -Encoding ASCII -Value ([Convert]::ToBase64String($signature))
