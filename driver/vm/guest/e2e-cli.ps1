<#
INSIDE the VM: same chain as e2e.ps1 but routed by reroute-cli (no app) so the engine prints its health counters.
tone -> "Game" cable -> cli route (Game Out -> Stream Mic In) -> "Stream Mic" recording. Log: C:\reroute-e2e-cli.log
#>
try { Stop-Transcript | Out-Null } catch {}
Start-Transcript -Path "C:\reroute-e2e-cli.log" -Force | Out-Null
$cli = Join-Path $PSScriptRoot "reroute-cli.exe"
Get-Process reroute-app, reroute-cli -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 2
$tone  = Start-Process $cli -ArgumentList 'tone "Game (Re-Route" 20 440' -PassThru -WindowStyle Hidden
$route = Start-Process $cli -ArgumentList 'route "Game Out (Re-Route" "Stream Mic In (Re-Route" 12 0' -PassThru -WindowStyle Hidden -RedirectStandardOutput "C:\route-out.txt"
Start-Sleep 4
Write-Host "---- recording 'Stream Mic' ----"
& $cli listen "Stream Mic (Re-Route" 5 440 | Out-Host
$route | Wait-Process -Timeout 30 -ErrorAction SilentlyContinue
Write-Host ""
Write-Host "---- engine health during the run ----"
Get-Content "C:\route-out.txt" | Select-Object -Last 6 | Out-Host
Write-Host "E2E-CLI-DONE"
Stop-Transcript | Out-Null
