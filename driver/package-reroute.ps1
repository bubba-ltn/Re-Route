<#
Packages and test-signs the driver: stamps the INF, builds the catalog, signs the .sys and .cat with a
self-signed TEST certificate (created once, kept in driver\_build\test-cert; never trusted on this PC).
To load it on a test machine/VM: import reroute-test.cer into Trusted Root + Trusted Publishers there and
enable test-signing (bcdedit /set testsigning on). See docs\driver.md.
#>
$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
$pk = Resolve-Path "$root\_toolchain\packages"
$find = { param($n) (Get-ChildItem $pk -Recurse -Filter $n -ErrorAction SilentlyContinue | Where-Object { $_.FullName -match "x64|x86" } | Sort-Object { $_.FullName -notmatch "x64" } | Select-Object -First 1).FullName }
$stampinf = & $find "stampinf.exe"; $inf2cat = & $find "Inf2Cat.exe"; $signtool = & $find "signtool.exe"
$pkg = "$root\_build\package"; $certDir = "$root\_build\test-cert"
Remove-Item $pkg -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $pkg, $certDir | Out-Null

node "$root\tools\gen-cables.mjs" | Out-Null
Copy-Item "$root\reroute-audio\reroute-audio.inf" $pkg
Copy-Item "$root\_build\reroute-audio\reroute-audio.sys" $pkg

& $stampinf -f "$pkg\reroute-audio.inf" -d "*" -a amd64 -k 1.33 -v "*" | Out-Host
if ($LASTEXITCODE -ne 0) { throw "stampinf failed" }
& $inf2cat "/driver:$pkg" "/os:10_x64" "/uselocaltime" | Out-Host
if ($LASTEXITCODE -ne 0) { throw "inf2cat failed" }

$pfx = "$certDir\reroute-test.pfx"; $cer = "$certDir\reroute-test.cer"; $pw = "reroute-test"
if (-not (Test-Path $pfx)) {
  $c = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=Re-Route Test Signing" -CertStoreLocation Cert:\CurrentUser\My `
        -KeyUsage DigitalSignature -KeyAlgorithm RSA -KeyLength 2048 -HashAlgorithm SHA256 -NotAfter (Get-Date).AddYears(5)
  Export-PfxCertificate -Cert $c -FilePath $pfx -Password (ConvertTo-SecureString $pw -AsPlainText -Force) | Out-Null
  Export-Certificate -Cert $c -FilePath $cer | Out-Null
  Remove-Item "Cert:\CurrentUser\My\$($c.Thumbprint)" -Force   # keep it out of this PC's certificate store
}
foreach ($f in "reroute-audio.sys", "reroute-audio.cat") {
  & $signtool sign /fd SHA256 /f $pfx /p $pw "$pkg\$f" | Out-Host
  if ($LASTEXITCODE -ne 0) { throw "signtool failed on $f" }
}
Copy-Item $cer $pkg
Write-Host "package ready: $pkg"
Get-ChildItem $pkg | Select-Object Name, Length | Format-Table | Out-Host
