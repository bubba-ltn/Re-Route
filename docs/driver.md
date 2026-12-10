# Re-Route virtual audio driver

Goal: Windows playback/recording devices that apps can pick directly — System, Browser, Stream, Music,
Game, AUX (playback) and Stream Mic, Aux Mic (recording) — whose audio is exchanged with the Re-Route
engine through shared memory. Without this, channels can only be fed by capturing apps (a copy).

## Approach
Fork Microsoft's SysVAD sample (WDM/PortCls, WaveRT; MS-PL) rather than writing a miniport from scratch,
strip it to a fixed set of endpoints, and replace its fake audio path with ring buffers shared with the engine.
Protocol draft: `driver/include/reroute_ioctl.h`.

## Toolchain (no Visual Studio driver integration needed)
* Visual Studio 2022 Build Tools (MSVC 14.44) — already present.
* WDK/SDK as NuGet packages (10.0.26100.6584), restored into `driver/_toolchain/packages`:
  `dotnet restore driver/_toolchain/restore.csproj --packages driver/_toolchain/packages`
* `driver/tools/kmbuild.ps1` compiles with `cl /kernel` and links with `link /DRIVER` directly.
* Upstream sample (untouched) lives in `driver/_upstream/wds/audio/sysvad` (sparse clone of
  microsoft/Windows-driver-samples; not committed).

## Status
- [x] Toolchain works: the unmodified SysVAD sample (34 files) compiles and links to a 249 KB `.sys`.
- [ ] Fork into `driver/reroute-audio`: keep adapter/common/hw/basetopo/kshelper + mintopo/minwavert*/speaker/micin;
      drop Bluetooth, USB, A2DP, HDMI, SPDIF, keyword detector, APOs, tone generator.
- [ ] INF (stampinf), catalog (inf2cat), test certificate + signtool.
- [ ] 6 render + 2 capture endpoints with friendly names; shared-memory rings + events; IOCTL control device.
- [ ] Engine driver client (`reroute-driver-client`): new input/output kinds backed by the rings.
- [ ] Test in a VM (never on the dev PC): test-signing on, Secure Boot off, Driver Verifier.
- [ ] Production: EV code-signing certificate + Microsoft attestation signing.

## Safety rules
Kernel code runs in a VM only. Don't enable test-signing or load unsigned drivers on the dev PC.
