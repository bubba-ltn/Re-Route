<#
Run INSIDE the test VM as administrator. The package and tools arrive on a virtual DVD (\pkg and \tools).
Enables test-signing, trusts the Re-Route TEST certificate, installs the driver, lists the new audio endpoints.
If test-signing was just enabled it asks for a reboot: reboot, then run this script again.
Everything is also logged to C:\reroute-setup.log.
#>
$ErrorActionPreference = "Stop"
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
certutil -addstore -f Root "$pkg\reroute-test.cer" | Out-Host
certutil -addstore -f TrustedPublisher "$pkg\reroute-test.cer" | Out-Host

# Copy to a local folder first: devcon/pnputil work best from a writable, normal path.
$work = "C:\reroute-pkg"; Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue; Copy-Item $pkg $work -Recurse

$old = Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object { $_.HardwareID -contains "root\reroute_audio" }
if ($old) { Write-Host "Device already present; updating driver"; & "$tools\devcon.exe" update "$work\reroute-audio.inf" "root\reroute_audio" | Out-Host }
else      { & "$tools\devcon.exe" install "$work\reroute-audio.inf" "root\reroute_audio" | Out-Host }
Start-Sleep 6
Write-Host "---- driver device ----"
Get-PnpDevice | Where-Object { $_.HardwareID -contains "root\reroute_audio" } | Format-List FriendlyName, Status, Problem, ProblemDescription | Out-Host
Write-Host "---- audio endpoints ----"
Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | Sort-Object FriendlyName | Format-Table FriendlyName, Status -AutoSize | Out-Host
Write-Host "SETUP-DONE"
Stop-Transcript | Out-Null
