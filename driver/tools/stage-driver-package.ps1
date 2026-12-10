<#
 Copies a driver package into app/src-tauri/driver-package so the next `tauri build` bundles it into the installer.
 Usage:
   stage-driver-package.ps1                    # the local test-signed build (_build/package); only loads in Test Mode
   stage-driver-package.ps1 -From C:\signed    # a package Microsoft signed (reroute-audio.inf/.sys/.cat), loads everywhere
#>
param([string]$From = "$PSScriptRoot\..\_build\package")
$dest = "$PSScriptRoot\..\..\app\src-tauri\driver-package"
foreach ($f in "reroute-audio.inf", "reroute-audio.sys", "reroute-audio.cat") {
  if (-not (Test-Path "$From\$f")) { throw "missing $From\$f" }
}
New-Item -ItemType Directory -Force $dest | Out-Null
Get-ChildItem $dest -File | Where-Object Name -ne "README.txt" | Remove-Item
Copy-Item "$From\reroute-audio.inf", "$From\reroute-audio.sys", "$From\reroute-audio.cat" $dest
Write-Host "staged driver package into $dest"
