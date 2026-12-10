# Re-Route architecture
See the approved plan for the full design. Status:

- [x] `reroute-core` — routing model + real-time mixer (gain, mute, crosspoints, meters), tested.
- [x] `reroute-wasapi` — device enumeration; event-driven shared-mode capture/render (48 kHz stereo f32, Windows converts), loopback capture, high-res ticker.
- [x] `reroute-engine` — timer-driven (5 ms) mixer; lazy stream open/close per cable; drift-adaptive rings; feedback guard (a device's loopback can't feed that same device).
- [x] `reroute-cli` — `devices`, and `route <source> <sink> [secs] [sink_gain_db]` (source may be `loopback:<output name>`).
- [x] Tauri app — `init_engine` lists devices (all inputs + loopback of all outputs as sources, all outputs as sinks), commands go to the engine, meters stream at ~30 Hz.
- [x] `driver/include/reroute_ioctl.h` — draft driver <-> engine protocol.
- [ ] Driver implementation (needs Visual Studio + WDK, VM for testing).
- [x] Per-app capture (process loopback, tree mode): `reroute-cli apps`, `route app:<exe> ...`; app sources are added at runtime via the "+ App" picker. This is a *tap*: the app still plays to its own device.
- [ ] Per-app *redirect* (move the app off its device), effects, VST3, presets, installer.

Known v1 limits: end-to-end latency roughly 40-60 ms (shared mode + rings); device hot-plug not tracked;
drift compensation is a 1-frame linear stretch (swap for `rubato` later); UI lists every device as a strip.

Note: this machine already has Elgato Wave Link virtual devices; they appear as ordinary devices.

## Per-app redirect spike (Windows 11 build 26300)
- Factory `Windows.Media.Internal.AudioPolicyConfig` activates with IID `ab3d4648-e242-459f-b02f-541c70306324` (the `...632d` spelling gives E_NOINTERFACE).
- `GetPersistedDefaultAudioEndpoint` (vtable slot 26) works: returns empty = system default.
- `SetPersistedDefaultAudioEndpoint` (slot 25) returns E_INVALIDARG for every device-id string tried
  (`\?\SWD#MMDEVAPI#{id}#{e6327cad-...}`, upper-case, no suffix, bare id) and several apps/outputs.
- Next step: pin one app to an output in Windows Settings > System > Sound > Volume mixer, then run
  `reroute-cli redirect <exe>` to read back the exact string Windows stores, and match it.
- CLI: `reroute-cli redirect <exe> [<output>|default]` (code: `reroute-wasapi/src/policy.rs`).
