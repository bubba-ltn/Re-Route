<#
End-to-end test INSIDE the VM, through the real Re-Route app:
  tone -> "Game" playback cable -> Re-Route (Game channel -> Stream Mic output) -> "Stream Mic In" cable -> "Stream Mic" recording.
Also checks that "Aux Mic" (not connected to anything) stays silent. Log: C:\reroute-e2e.log
#>
try { Stop-Transcript | Out-Null } catch {}
Start-Transcript -Path "C:\reroute-e2e.log" -Force | Out-Null
$cli = Join-Path $PSScriptRoot "reroute-cli.exe"
$app = Join-Path $PSScriptRoot "reroute-app.exe"

$devs = & $cli devices | ForEach-Object { $p = $_ -split "`t"; [pscustomobject]@{ Flow = $p[0]; Name = $p[1]; Id = $p[2] } }
$gameOut  = $devs | Where-Object { $_.Flow -eq "Capture" -and $_.Name -like "Game Out (Re-Route*" } | Select-Object -First 1
$streamIn = $devs | Where-Object { $_.Flow -eq "Render"  -and $_.Name -like "Stream Mic In (Re-Route*" } | Select-Object -First 1
Write-Host "Game Out:      $($gameOut.Name)"
Write-Host "Stream Mic In: $($streamIn.Name)"
if (-not $gameOut -or -not $streamIn) { Write-Host "ERROR: cable devices not found"; Stop-Transcript | Out-Null; return }

Get-Process reroute-app -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep 2

# A saved layout: channel "Game" (reads the Game cable) -> output "Stream Mic" (plays into the Stream Mic In cable).
$layout = [ordered]@{
  v = 3; defaultsAdded = $true; driverBound = $true
  channels = @([ordered]@{ uid = "c-game"; name = "Game"; gain = 0; mute = $false
      members = @([ordered]@{ type = "input"; kind = "mic"; key = $gameOut.Id; name = "Game cable" }) })
  mixes = @([ordered]@{ uid = "m-stream"; name = "Stream Mic"; gain = 0; mute = $false
      device = [ordered]@{ id = $streamIn.Id; name = $streamIn.Name } })
  cables = @([ordered]@{ ch = "c-game"; mix = "m-stream"; db = 0; mute = $false })
}
$dir = Join-Path $env:APPDATA "com.reroute.app"
New-Item -ItemType Directory -Force $dir | Out-Null
[IO.File]::WriteAllText((Join-Path $dir "layout.json"), ($layout | ConvertTo-Json -Depth 8), (New-Object Text.UTF8Encoding($false)))
Write-Host "layout written to $dir"

Start-Process $app
Start-Sleep 12                      # app starts, restores the layout, opens the two streams
$tone = Start-Process $cli -ArgumentList 'tone "Game (Re-Route" 16 440' -PassThru -WindowStyle Hidden
Start-Sleep 4

Write-Host ""
Write-Host "---- recording 'Stream Mic' (should hear the tone that went through Re-Route) ----"
& $cli listen "Stream Mic (Re-Route" 5 440 | Out-Host
$r1 = $LASTEXITCODE
Write-Host ""
Write-Host "---- recording 'Aux Mic' (not connected: must be silent) ----"
& $cli listen "Aux Mic (Re-Route" 2 440 | Out-Host
$r2 = $LASTEXITCODE
Write-Host ""
if ($r1 -eq 0 -and $r2 -ne 0) { Write-Host "E2E RESULT: PASS - tone went app channel -> cable -> output -> cable -> recording" }
else { Write-Host "E2E RESULT: FAIL (stream mic heard=$($r1 -eq 0), aux silent=$($r2 -ne 0))" }
Write-Host "E2E-DONE"
Stop-Transcript | Out-Null
