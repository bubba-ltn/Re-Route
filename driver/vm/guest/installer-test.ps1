<# INSIDE the VM (admin PowerShell): exercises reroute-driver-setup: status -> uninstall -> status -> install -> status -> audio check. #>
try { Stop-Transcript | Out-Null } catch {}
Start-Transcript -Path "C:\reroute-installer-test.log" -Force | Out-Null
$setup = Join-Path $PSScriptRoot "reroute-driver-setup.exe"
$cli   = Join-Path $PSScriptRoot "reroute-cli.exe"
$pkg   = Get-PSDrive -PSProvider FileSystem | ForEach-Object { Join-Path $_.Root "pkg" } | Where-Object { Test-Path "$_\reroute-audio.inf" } | Select-Object -First 1
$count = { (Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | Where-Object { $_.FriendlyName -like "*Re-Route Virtual Audio*" }).Count }

Write-Host "1. status before:          " -NoNewline; & $setup status
Write-Host "2. uninstall:              " -NoNewline; & $setup uninstall
Start-Sleep 3
Write-Host "3. status after uninstall: " -NoNewline; & $setup status
Write-Host "   Re-Route endpoints now: $(& $count)"
Write-Host "4. install from $pkg :"
Copy-Item $pkg "C:\reroute-pkg2" -Recurse -Force
& $setup install "C:\reroute-pkg2"
Start-Sleep 8
Write-Host "5. status after install:   " -NoNewline; & $setup status
Write-Host "   Re-Route endpoints now: $(& $count)"
Write-Host "6. install again (must be harmless): " -NoNewline; & $setup install "C:\reroute-pkg2"
Start-Sleep 3
Write-Host "   status: " -NoNewline; & $setup status
Write-Host "   Re-Route endpoints: $(& $count)"
Write-Host "7. audio check Game -> Game Out:"
& $cli loop-test "Game (Re-Route" "Game Out (Re-Route" 3 440 | Out-Host
Write-Host "INSTALLER-TEST-DONE"
Stop-Transcript | Out-Null
