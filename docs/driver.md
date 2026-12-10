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
(`reroute-audio/src/cable.cpp`: 30 ms prefill, 12 ms re-prime after an underrun, last frame held and faded out over 1 ms
across a gap, 1 ms fade-in when audio resumes, resync to 60 ms if the reader falls 200 ms behind).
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
- [x] **Loads and starts in a Windows 11 VM** (VirtualBox, test-signing): device "Re-Route Virtual Audio" is OK
      (CM_PROB_NONE) and Windows shows all 16 endpoints (8 Speakers + 8 Microphone), all status OK.
- [x] Endpoint names: System, Browser, Stream, Music, Game, AUX (+ "Out"), Stream Mic / Stream Mic In, Aux Mic / Aux Mic In
      (`HKR,EP,PKEY_Device_DeviceDesc` per topology interface).
- [x] **Audio flows through every cable** (VM, 2026-12-09): `reroute-cli loop-test` plays a 440 Hz tone into each
      playback endpoint and records the paired endpoint: 8 of 8 cables pass (peak 0.300 = full level, frequency
      within 5%); playing into Game and recording System Out is silent (cables are isolated).
- [x] **App end to end** (VM, real Re-Route app): with the driver installed the app attaches the cables on first launch
      (default channels read "<Name> Out"; outputs "Stream Mic"/"Aux Mic" play into "<Name> In"). Test: tone into "Game",
      app routes Game channel -> Stream Mic output, recording "Stream Mic" hears 440 Hz at full level; "Aux Mic" is silent.
      (`vm/guest/e2e.ps1`; `e2e-cli.ps1` does the same through the CLI and prints engine health.)
- [x] Quality tuning (VM, 6 s tone per cable, counting dropouts = 16+ samples of silence and jumps = steps >2.5x a clean sine's):
      baseline 5/8 cables clean (Music: 7 dropouts, 22 jumps) -> after bigger cushion + quick re-prime + hold-last-frame
      7/8 and 6/8 -> after 1 ms fades at every start/stop and a 30 ms cushion: 7/8 then 8/8, no dropouts. The VM's timer
      stalls up to ~20 ms, so real hardware should be at least as good. Cost: the cable adds ~30 ms of latency.
- [x] Installer integration: `reroute-driver` crate (SetupAPI install/uninstall/status), `reroute-app.exe --driver ...` elevated mode,
      in-app install banner, NSIS hooks that offer to install/remove the devices. Verified in the VM: real NSIS installer -> prompt ->
      UAC -> 16 endpoints, audio CLEAN on Game and Stream Mic. Details in `docs/signing.md`.
- [ ] Production signing (needs a purchased EV cert + Partner Center account; scripts and steps are ready in `docs/signing.md`).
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

## VM notes
VirtualBox on a Windows host with the Hyper-V platform active has a coarse guest timer: the engine reports a few
"late" mixer ticks and the odd underrun in the VM (host runs showed none). Guest Additions only partly installed, so the VM
is driven with keystrokes (`VBoxManage controlvm ... keyboardputscancode/keyboardputstring`) and files arrive on a virtual
DVD (`_vm/dropN.viso`, list every file explicitly, single-quoted forward-slash paths).
