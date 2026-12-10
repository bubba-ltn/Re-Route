<#
Installs Windows 11 into the ReRouteTest VM unattended (VirtualBox). Usage:
  install-windows.ps1 -Iso D:\Re-Route\driver\_vm\downloads\Win11_x64.iso
The VM account/password are throwaway and are written to driver\_vm\vm-credentials.txt (not committed).
#>
param([Parameter(Mandatory)] [string] $Iso)
$ErrorActionPreference = "Stop"
$vbm = "C:\Program Files\Oracle\VirtualBox\VBoxManage.exe"; $name = "ReRouteTest"
$credFile = Join-Path $PSScriptRoot "..\_vm\vm-credentials.txt"
if (-not (Test-Path $credFile)) {
  $pw = -join ((48..57) + (65..90) + (97..122) | Get-Random -Count 16 | ForEach-Object { [char]$_ })
  "user=tester`npassword=$pw" | Set-Content $credFile
}
$cred = Get-Content $credFile | ConvertFrom-StringData
# second shared folder: guest-side scripts + devcon
$ErrorActionPreference = "Continue"
& $vbm sharedfolder remove $name --name ReRouteTools 2>$null | Out-Null
& $vbm sharedfolder add $name --name ReRouteTools --hostpath ((Resolve-Path "$PSScriptRootguest").Path) --readonly --automount --auto-mount-point T: 2>&1 | Out-Null
$ErrorActionPreference = "Stop"
$isoPath = (Resolve-Path $Iso).Path
$user = $cred.user; $pass = $cred.password
& $vbm unattended install $name "--iso=$isoPath" "--user=$user" "--password=$pass" "--full-user-name=Re-Route Tester" `
      --install-additions "--locale=en_US" "--time-zone=UTC" "--post-install-command=bcdedit /set testsigning on" "--start-vm=gui" | Out-Host
Write-Host "Windows is installing in the VM window (about 15-25 minutes, with several reboots)."
