<#
Run INSIDE the test VM as administrator. The package and tools arrive on a virtual DVD (\pkg and \tools).
Enables test-signing, trusts the Re-Route TEST certificate, installs the driver (fresh device node each time),
lists the new audio endpoints. If test-signing was just enabled it asks for a reboot: reboot, then run again.
Everything is also logged to C:\reroute-setup.log.
#>
$ErrorActionPreference = "Stop"
try { Stop-Transcript | Out-Null } catch {}   # a crashed earlier run can leave one open
Start-Transcript -Path "C:\reroute-setup.log" -Force | Out-Null
$pkg = Get-PSDrive -PSProvider FileSystem | ForEach-Object { Join-Path $_.Root "pkg" } | Where-Object { Test-Path "$_\reroute-audio.inf" } | Select-Object -First 1
if (-not $pkg) { Write-Host "ERROR: package folder not found on any drive"; Stop-Transcript | Out-Null; return }
$tools = $PSScriptRoot
Write-Host "package: $pkg   tools: $tools"

$ts = (bcdedit /enum '{current}' | Select-String "testsigning").Line
if ($ts -notmatch "Yes") {
  Write-Host "Enabling test-signing ..."
  bcdedit /set testsigning on | Out-Host
  Write-Host "REBOOT-NEEDED: restart the VM, then run this script again."
  Stop-Transcript | Out-Null
  return
}
Write-Host "test-signing is ON"
certutil -addstore -f Root "$pkg\reroute-test.cer" | Out-Null
certutil -addstore -f TrustedPublisher "$pkg\reroute-test.cer" | Out-Null

# Copy to a local folder first: devcon/pnputil work best from a writable, normal path.
$work = "C:\reroute-pkg"
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item $pkg $work -Recurse

# Always start from a fresh device node so changed endpoint names/properties are re-read by Windows.
$hwid = "root\reroute_audio"
$old = Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object { $_.HardwareID -contains $hwid }
if ($old) {
  Write-Host "Removing existing device first"
  & "$tools\devcon.exe" remove $hwid | Out-Host
  Start-Sleep 3
}
& "$tools\devcon.exe" install "$work\reroute-audio.inf" $hwid | Out-Host
Start-Sleep 8
Write-Host "---- driver device ----"
Get-PnpDevice | Where-Object { $_.HardwareID -contains $hwid } | Format-List FriendlyName, Status, Problem, ProblemDescription | Out-Host
Write-Host "---- audio endpoints ----"
Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | Sort-Object FriendlyName | Format-Table FriendlyName, Status -AutoSize | Out-Host
Write-Host "SETUP-DONE"
Stop-Transcript | Out-Null
