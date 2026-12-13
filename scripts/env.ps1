$env:Path="$HOME\.cargo\bin;$env:Path"
$kit="$PSScriptRoot\..\.tools\c"
if(Test-Path "$kit\um\x64\kernel32.lib"){
 $vs=& "\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
 $vc=(Get-ChildItem "$vs\VC\Tools\MSVC" | Sort-Object Name -Descending | Select-Object -First 1).FullName
 $inc="$kit\Include\10.0.26100.0"
 $env:Path="$kit\bin\10.0.26100.0\x64;$vc\bin\Hostx64\x64;$env:Path"
 $env:LIB="$kit\um\x64;$kit\ucrt\x64;$vc\lib\x64"
 $env:INCLUDE="$vc\include;$inc\ucrt;$inc\um;$inc\shared;$inc\winrt"
 $env:RC="$kit\bin\10.0.26100.0\x64\rc.exe"
}
