# Re-Route virtual audio driver

Goal: Windows playback/recording devices that apps can pick directly (System, Browser, Stream, Music, Game,
AUX, plus Stream Mic and Aux Mic) so audio can be routed per app by choosing a device, with no hidden copy.

## Design: virtual cables
Each **cable** = one playback endpoint + one recording endpoint joined by a ring buffer inside the driver
(like VB-Cable). Whatever is played into the cable's playback device can be recorded from its recording device.
The Re-Route engine needs no special driver protocol: it uses ordinary WASAPI —
* **Channel cables** (System, Browser, Stream, Music, Game, AUX): apps play into e.g. "Game"; the engine
  records "Game Out" as an input (existing `SourceSpec::Device`).
* **Mix cables** (Stream Mic, Aux Mic): the engine plays into "Stream Mic In" (existing output device
  support); OBS/Discord record "Stream Mic".

One fixed format on both sides (48 kHz, stereo, 16-bit), so the ring is a plain byte queue
(`reroute-audio/src/cable.cpp`: 10 ms prefill, silence on underrun, resync if the reader falls 80 ms behind).
The old `reroute_ioctl.h` shared-memory protocol is not needed and is kept only as a note.

## Layout
* `driver/reroute-audio/` — fork of Microsoft's SysVAD (WDM/PortCls/WaveRT, MS-PL; `LICENSE-MS-PL`).
  Stripped of Bluetooth/USB/A2DP/HDMI/SPDIF/mic-array/keyword-detector/APO/offload. Our additions:
  `cable.cpp/h` (rings), `cableformat.h`, `cablewavtable.h` (compact wave filters: one format),
  hooks in `minwavertstream.cpp` (render -> ring, capture <- ring), `CableId` on each endpoint pair.
* `driver/tools/gen-cables.mjs` — **single source of truth for the device list**; generates `cables.h`
  (endpoint table) and `reroute-audio.inf`. Edit the `CABLES` list, re-run, rebuild.
* `driver/tools/kmbuild.ps1` — builds with `cl /kernel` + `link /DRIVER` (no VS driver integration).
* `driver/build-reroute.ps1` — builds `_build/reroute-audio/reroute-audio.sys`.
* `driver/package-reroute.ps1` — stamps the INF, builds the catalog, test-signs; output `_build/package`.
* `driver/tests/cable_test.cpp` — user-mode tests of the ring logic.
* `driver/_toolchain` (WDK/SDK NuGet packages, not committed) and `driver/_upstream` (untouched SysVAD, not committed).

## Toolchain
Visual Studio 2022 Build Tools + WDK/SDK 10.0.26100.6584 NuGet packages:
`dotnet restore driver/_toolchain/restore.csproj --packages driver/_toolchain/packages`

## Status
- [x] Toolchain; stripped fork compiles and links (82 KB `.sys`); 16 endpoints generated; INF accepted by Inf2Cat;
      catalog + `.sys` test-signed; ring logic unit-tested.
- [ ] **Never loaded yet.** The audio paths (property handlers, format negotiation, timing) are untested on Windows.
- [ ] VM test (below), then fix whatever the first load shows.
- [ ] Re-Route app: default channels auto-bind to the cable devices when the driver is installed.
- [ ] Installer integration (pnputil/devgen), production signing (EV cert + Microsoft attestation).
- Known gaps: `infverif` could not run here (tool error 1000); 16-bit only; no hardware loopback pin
  (Windows' software loopback is used); two readers on one cable would split its audio (shared mode has one).

## Testing in a VM (never on the dev PC)
1. VirtualBox + a Windows 11 evaluation ISO (Microsoft Evaluation Center). Snapshot after setup.
2. In the VM (admin): `bcdedit /set testsigning on`, reboot (Secure Boot off in VM firmware settings).
3. Copy `_build/package` into the VM. Import `reroute-test.cer` into **Trusted Root** and **Trusted Publishers**:
   `certutil -addstore Root reroute-test.cer` / `certutil -addstore TrustedPublisher reroute-test.cer`.
4. Create the root device and install: `devgen /add /bus ROOT /hardwareid root\reroute_audio` (WDK tool in
   `_toolchain/.../tools/.../x64`), then `pnputil /add-driver reroute-audio.inf /install`.
5. Expect 16 new endpoints in Sound settings. Play audio into "Game", record from "Game Out"; verify with the
   Re-Route CLI (`reroute-cli route "Game Out" "Speakers"`).
6. Enable Driver Verifier for `reroute-audio.sys` and soak-test (play for an hour, sleep/resume, stop/start streams).

## Safety rules
Kernel code runs in a VM only. Never enable test-signing or load unsigned drivers on the dev PC.
