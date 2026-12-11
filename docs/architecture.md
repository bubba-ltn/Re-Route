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

## Per-app output (Windows 11 build 26300)
- Factory `Windows.Media.Internal.AudioPolicyConfig`, IID `ab3d4648-e242-459f-b02f-541c70306324`; Get is vtable slot 26, Set is slot 25.
- The device string must start with **two** backslashes: `\\?\SWD#MMDEVAPI#{endpoint id}#{e6327cad-dcec-4949-ae8a-991e976a79d2}`.
  (The first spike used one backslash and got E_INVALIDARG for every device.)
- Windows stores the pin per executable and applies it to streams the app opens afterwards; an app that doesn't reopen its stream
  when Windows invalidates it (our test tone tool) goes quiet instead of moving.
- Process-loopback capture of an app works the same whether or not it is pinned, so Re-Route still receives the audio.
- Re-Route exposes it as "Its own sound plays on" next to each app in a channel (commands `app_output_get` / `app_output_set`).
  There is no automatic "silence the original": that needs a dead-end playback device (a spare VB cable or a driver endpoint), which this setup doesn't have.
- CLI: `reroute-cli redirect <exe> [<output>|default]`, and `reroute-cli tone default <secs>` plays through the default device like a normal app.
