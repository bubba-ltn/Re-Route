<# Run INSIDE the VM (any PowerShell). Plays a tone into each cable's playback device and checks the matching recording device. #>
try { Stop-Transcript | Out-Null } catch {}
Start-Transcript -Path "C:\reroute-tests.log" -Force | Out-Null
$cli = Join-Path $PSScriptRoot "reroute-cli.exe"
Write-Host "==== devices ===="
& $cli devices
$cables = @(
  @("System","System Out"), @("Browser","Browser Out"), @("Stream","Stream Out"),
  @("Music","Music Out"), @("Game","Game Out"), @("AUX","AUX Out"),
  @("Stream Mic In","Stream Mic"), @("Aux Mic In","Aux Mic"))
$pass = 0; $fail = 0
foreach ($c in $cables) {
  $play = "$($c[0]) (Re-Route"; $rec = "$($c[1]) (Re-Route"
  Write-Host ""
  Write-Host "---- $($c[0]) -> $($c[1]) ----"
  & $cli loop-test $play $rec 3 440 | Out-Host
  if ($LASTEXITCODE -eq 0) { $pass++ } else { $fail++ }
}
Write-Host ""
Write-Host "---- isolation: play Game, record System Out (must be silent) ----"
& $cli loop-test "Game (Re-Route" "System Out (Re-Route" 2 440 | Out-Host
Write-Host ""
Write-Host "SUMMARY: $pass of $($cables.Count) cables passed, $fail failed"
Write-Host "TESTS-DONE"
Stop-Transcript | Out-Null
