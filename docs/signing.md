# Signing and shipping the Re-Route audio driver

The driver loads on any normal Windows 10/11 PC only if Microsoft signed it. A self-signed test certificate only
works with `bcdedit /set testsigning on` (what the VM uses). Everything below needs accounts/purchases only a person can do.

## One-time setup
1. **Buy an EV code-signing certificate** (DigiCert, Sectigo, SSL.com...). Microsoft requires an EV cert to open a
   Hardware Dashboard account. It ships on a hardware token.
2. **Register at Partner Center** (partner.microsoft.com/dashboard) -> *Hardware* program; sign in with an Entra ID account,
   pay the verification, and upload your EV certificate's public part when asked to prove ownership.

## Each driver release
1. Build the unsigned-for-release package: `driver\build-reroute.ps1`, then `driver\tools\make-submission.ps1`
   (makes `driver\_build\reroute-audio-submission.cab` holding the .inf and .sys).
2. Sign the CAB with the EV cert:
   `signtool sign /fd sha256 /sha1 <thumbprint> /tr http://timestamp.digicert.com /td sha256 reroute-audio-submission.cab`
3. In Partner Center: *Hardware -> New hardware submission*, upload the CAB, tick **Windows 10/11 x64**, choose
   *attestation signing* (no HLK tests needed for audio drivers on Windows 10+ client), submit.
4. Download the signed package from the submission (a `.zip` with `reroute-audio.inf/.sys/.cat`).
5. Stage it and build the installer:
   ```
   powershell -File driver\tools\stage-driver-package.ps1 -From C:\path\to\signed
   cd app; npx tauri build
   ```
   For CI, commit the signed files as release assets or a repository secret artifact and add a step that runs the stage
   script before `tauri-action` (the release workflow already tolerates an empty `driver-package`).
6. Test on a clean VM **without** Test Mode: install, check Sound settings lists the 16 Re-Route devices.

## How the app installs it
The NSIS installer ships `driver-package\` and asks "Install the Re-Route virtual audio devices?" (UAC prompt). The app
also shows an Install banner whenever the devices are missing. Both run `reroute-app.exe --driver install <dir>` elevated
(SetupAPI: create root device `root\reroute_audio`, `UpdateDriverForPlugAndPlayDevices`). Uninstalling the app offers to
remove the devices (`--driver uninstall`: remove device + `pnputil /delete-driver`). Logs: `%TEMP%\reroute-driver-setup.log`.
Builds without a driver package (like CI today) simply don't show the prompt/banner.
