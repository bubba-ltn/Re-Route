<#
Builds a kernel-mode (PortCls/KMDF) driver with the WDK NuGet packages and Visual Studio Build Tools,
without the WDK Visual Studio integration. Usage:
  kmbuild.ps1 -Name reroute-audio -Sources a.cpp,b.cpp -IncludeDirs dir1,dir2 -Defines X,Y -OutDir out
Toolchain packages live in driver\_toolchain\packages (restore with driver\_toolchain\restore.csproj).
#>
param(
  [Parameter(Mandatory)] [string] $Name,
  [Parameter(Mandatory)] [string[]] $Sources,
  [string[]] $IncludeDirs = @(),
  [string[]] $Defines = @(),
  [Parameter(Mandatory)] [string] $OutDir,
  [switch] $KeepGoing
)
$ErrorActionPreference = "Stop"
$ver = "10.0.26100.6584"; $kit = "10.0.26100.0"; $kmdf = "1.33"
$pk = Join-Path $PSScriptRoot "..\_toolchain\packages" | Resolve-Path
$wdk = "$pk\microsoft.windows.wdk.x64\$ver\c"
$sdk = "$pk\microsoft.windows.sdk.cpp\$ver\c"
$msvc = (Get-ChildItem "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC" | Sort-Object Name | Select-Object -Last 1).FullName
$bin = "$msvc\bin\Hostx64\x64"
New-Item -ItemType Directory -Force $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path

$inc = @("$wdk\Include\$kit\km", "$wdk\Include\$kit\km\crt", "$wdk\Include\$kit\shared", "$wdk\Include\$kit\um",
         "$wdk\Include\wdf\kmdf\$kmdf", "$sdk\Include\$kit\shared", "$sdk\Include\$kit\um", "$msvc\include") + $IncludeDirs
$incArgs = $inc | ForEach-Object { "/I`"$_`"" }
$allDefs = @("_AMD64_","AMD64","_WIN64","WIN64","NTDDI_VERSION=0x0A000010","_WIN32_WINNT=0x0A00","WINVER=0x0A00","WINNT=1",
             "POOL_NX_OPTIN=1","UNICODE","_UNICODE","KMDF_VERSION_MAJOR=1","KMDF_VERSION_MINOR=33") + $Defines
$defArgs = $allDefs | ForEach-Object { "/D$_" }
$flags = "/nologo","/c","/kernel","/GS-","/Zp8","/Gy","/W3","/Zc:wchar_t","/Zc:forScope","/GR-","/EHs-c-","/std:c++17","/Zi","/O2","/FS"

$objs = @(); $failed = 0
foreach ($s in $Sources) {
  $obj = Join-Path $OutDir (([IO.Path]::GetFileNameWithoutExtension($s)) + "_" + ([Math]::Abs($s.GetHashCode())) + ".obj")
  Write-Host "cl  $s"
  & "$bin\cl.exe" @flags @defArgs @incArgs "/Fo$obj" "/Fd$OutDir\$Name.pdb" $s 2>&1 | Where-Object { $_ -notmatch "WARNING: operator new" } | ForEach-Object { Write-Host "    $_" }
  if ($LASTEXITCODE -ne 0) { $failed++; if (-not $KeepGoing) { throw "compile failed: $s" } } else { $objs += $obj }
}
if ($failed) { throw "$failed file(s) failed to compile" }

$lib = "$wdk\Lib\$kit\km\x64"; $wdfLib = "$wdk\Lib\wdf\kmdf\x64\$kmdf"
$libs = "ntoskrnl.lib","hal.lib","wmilib.lib","BufferOverflowFastFailK.lib","portcls.lib","stdunk.lib","libcntpr.lib","ksguid.lib","$wdfLib\WdfDriverEntry.lib","$wdfLib\WdfLdr.lib"
$sys = Join-Path $OutDir "$Name.sys"
Write-Host "link $sys"
& "$bin\link.exe" /nologo /DRIVER /SUBSYSTEM:NATIVE /ENTRY:FxDriverEntry /NODEFAULTLIB /DYNAMICBASE /NXCOMPAT /RELEASE /DEBUG "/PDB:$OutDir\$Name.pdb" `
  /MERGE:_PAGE=PAGE /MERGE:_TEXT=.text /SECTION:INIT,d /OPT:REF /OPT:ICF /INTEGRITYCHECK /Driver "/LIBPATH:$lib" "/OUT:$sys" @objs @libs 2>&1 | ForEach-Object { Write-Host "    $_" }
if ($LASTEXITCODE -ne 0) { throw "link failed" }
Write-Host "built $sys"
