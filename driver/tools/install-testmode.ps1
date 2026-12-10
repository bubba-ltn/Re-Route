<#
 Installs the TEST-SIGNED Re-Route audio driver on this PC. Run from an elevated PowerShell.
 Requires Windows Test Mode (bcdedit /set testsigning on, Secure Boot off, then reboot). Test Mode shows a watermark and some
 anti-cheat/corporate software refuses to run under it. Use only on a machine you are happy to do that on.
 Usage: install-testmode.ps1 [-Package <folder with reroute-audio.inf/.sys/.cat/reroute-test.cer>] [-Remove]
#>
param([string]$Package = "$PSScriptRoot\..\_build\package", [switch]$Remove)
$ErrorActionPreference = "Stop"
if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole("Administrator")) { throw "Run this from an elevated (Administrator) PowerShell." }
$setup = Get-ChildItem "$PSScriptRoot\..\..\engine\target*\release\reroute-driver-setup.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $setup) { throw "reroute-driver-setup.exe not found; build it: cd engine; cargo build --release -p reroute-driver" }
if ($Remove) { & $setup.FullName uninstall; exit }
if ((bcdedit /enum '{current}') -notmatch "testsigning\s+Yes") {
  Write-Host "Test Mode is OFF. To turn it on (Secure Boot must be disabled in firmware), run:  bcdedit /set testsigning on   then reboot, then rerun this script."
  exit 1
}
$Package = (Resolve-Path $Package).Path
certutil -addstore Root "$Package\reroute-test.cer" | Out-Null
certutil -addstore TrustedPublisher "$Package\reroute-test.cer" | Out-Null
& $setup.FullName install $Package
& $setup.FullName status
