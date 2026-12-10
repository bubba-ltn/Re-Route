<#
Run INSIDE the test VM as administrator (the host script normally runs this for you).
Enables test-signing, trusts the Re-Route TEST certificate, installs the driver, lists the new audio endpoints.
Reboots are needed after test-signing is first enabled; re-run afterwards.
#>
$ErrorActionPreference = "Stop"
$pkg = "R:\"           # shared folder: the signed driver package
$tools = $PSScriptRoot

$ts = (bcdedit /enum '{current}' | Select-String "testsigning").Line
if ($ts -notmatch "Yes") {
  Write-Host "Enabling test-signing (needs a reboot) ..."
  bcdedit /set testsigning on | Out-Host
  Write-Host "REBOOT-NEEDED"
  return
}
certutil -addstore -f Root "$pkg\reroute-test.cer" | Out-Host
certutil -addstore -f TrustedPublisher "$pkg\reroute-test.cer" | Out-Host

$old = Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object { $_.HardwareID -contains "root\reroute_audio" }
if ($old) { Write-Host "Device already present; reinstalling driver"; & "$tools\devcon.exe" update "$pkg\reroute-audio.inf" "root\reroute_audio" | Out-Host }
else      { & "$tools\devcon.exe" install "$pkg\reroute-audio.inf" "root\reroute_audio" | Out-Host }
Start-Sleep 5
Write-Host "---- driver device ----"
Get-PnpDevice | Where-Object { $_.HardwareID -contains "root\reroute_audio" } | Format-List FriendlyName, Status, Problem, ProblemDescription | Out-Host
Write-Host "---- audio endpoints ----"
Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | Sort-Object FriendlyName | Format-Table FriendlyName, Status -AutoSize | Out-Host
