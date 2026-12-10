# Re-Route

A Windows audio router in the spirit of Wave Link, Loopback and SteelSeries Sonar: route any input,
system output or individual app to any output, edited as a matrix or as cables, with per-channel
gain, mute and meters.

**Status: early.** Live routing, per-app capture, Wave Link-style matrix, VST3 effects and saved layouts work. Not yet: virtual devices (kernel driver),
per-app redirect, saved plugin state, presets. See [docs/architecture.md](docs/architecture.md).

## Install
Download the latest `Re-Route_*_x64-setup.exe` from [Releases](../../releases/latest). Installed
copies check for new releases on launch and offer a one-click update.

## Develop
Requires Rust, Node 20+ and the WebView2 runtime.
```powershell
cd app
npm install
npm run tauri dev
```
Engine tests / CLI: `cd engine; cargo test; cargo run -p reroute-cli -- devices`.

## Releasing
1. Bump `version` in `app/src-tauri/tauri.conf.json` and `app/src-tauri/Cargo.toml`.
2. `git tag vX.Y.Z; git push --tags` — GitHub Actions builds, signs and publishes the release.

Update signing uses a keypair: the public key is in `tauri.conf.json`; the private key is the repo
secret `TAURI_SIGNING_PRIVATE_KEY` (keep a backup — losing it breaks updates for installed copies).
