use reroute_engine::{sink, src, Command, Engine, SinkSpec, SourceSpec};
use reroute_wasapi::{get_app_output, set_app_output, find_pid_by_exe, list_app_sessions, list_devices, Device, Flow};
use std::time::Duration;

fn usage() -> ! {
    eprintln!("usage:\n  reroute-cli devices\n  reroute-cli route <source-substring> <sink-substring> [seconds=5] [sink_gain_db=-60]\n    source = a capture device, 'loopback:<output substring>', or 'app:<exe name>'");
    std::process::exit(2)
}

fn find<'a>(devs: &'a [Device], flow: Flow, needle: &str) -> &'a Device {
    devs.iter().find(|d| d.flow == flow && (d.id == needle || d.name.to_lowercase().contains(&needle.to_lowercase())))
        .unwrap_or_else(|| { eprintln!("no device matching '{needle}'"); std::process::exit(1) })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let devs = list_devices().expect("enumerate devices");
    match args.first().map(String::as_str) {
        // redirect <exe> <output substring | default>   (no output arg = just show current)
        Some("redirect") if args.len() >= 2 => {
            let exe = args[1].to_lowercase();
            let pids = list_app_sessions().expect("sessions").into_iter().find(|a| a.exe == exe).map(|a| a.pids)
                .unwrap_or_else(|| { eprintln!("'{exe}' has no audio session"); std::process::exit(1) });
            let name_of = |id: &str| devs.iter().find(|d| d.id == id).map(|d| d.name.clone()).unwrap_or_else(|| id.to_string());
            let show = |tag: &str| for &pid in &pids {
                match get_app_output(pid) {
                    Ok(Some(id)) => println!("{tag} pid {pid}: pinned to {}", name_of(&id)),
                    Ok(None) => println!("{tag} pid {pid}: system default"),
                    Err(e) => println!("{tag} pid {pid}: error {e}"),
                }
            };
            show("before");
            if let Some(target) = args.get(2) {
                let id = if target == "default" { None } else { Some(find(&devs, Flow::Render, target).id.clone()) };
                for &pid in &pids {
                    if let Err(e) = set_app_output(pid, id.as_deref()) { eprintln!("set pid {pid} failed: {e}"); }
                }
                std::thread::sleep(Duration::from_millis(300));
                show("after ");
            }
        }
        Some("plugins") => for p in reroute_vst::scan_all() {
            println!("{:<32} {:<20} {:<22} {}", p.name, p.vendor, p.category, if p.is_effect { "effect" } else { "-" });
        },
        // fx-test <plugin name substring>: load a VST3 effect, push a 440 Hz tone through it, report levels.
        Some("fx-test") if args.len() >= 2 => {
            use reroute_core::Effect;
            let needle = args[1].to_lowercase();
            let info = reroute_vst::scan().into_iter().find(|p| p.name.to_lowercase().contains(&needle))
                .unwrap_or_else(|| { eprintln!("no VST3 effect matching '{}'", args[1]); std::process::exit(1) });
            println!("loading {} ({}) from {}", info.name, info.vendor, info.path.display());
            let mut fx = reroute_vst::VstEffect::load(&info, 48_000.0).unwrap_or_else(|e| { eprintln!("load failed: {e}"); std::process::exit(1) });
            let (mut in_peak, mut out_peak, mut diff, mut nonfinite) = (0f32, 0f32, 0f64, 0usize);
            let mut n = 0usize;
            for _block in 0..400 {
                let mut buf = vec![0f32; 240 * 2];
                for f in 0..240 { let v = 0.3 * (2.0 * std::f32::consts::PI * 440.0 * (n + f) as f32 / 48_000.0).sin(); buf[2 * f] = v; buf[2 * f + 1] = v; }
                let dry = buf.clone();
                fx.process(&mut buf);
                n += 240;
                for (a, b) in dry.iter().zip(&buf) {
                    in_peak = in_peak.max(a.abs()); out_peak = out_peak.max(b.abs());
                    diff += ((a - b) as f64).powi(2);
                    if !b.is_finite() { nonfinite += 1; }
                }
            }
            println!("input peak {in_peak:.3}  output peak {out_peak:.3}  changed-signal energy {diff:.3}  non-finite samples {nonfinite}");
            println!("editor: {}", match reroute_vst::Editor::open(&fx.editor_target()) { Ok(_) => "created (closing)".to_string(), Err(e) => format!("not opened: {e}") });
        }
        // loop-test <playback device> <recording device> [secs=3] [freq=440]
        // Plays a tone into a playback device and measures what arrives on a recording device
        // (use a virtual cable's two ends to test the driver). Exits 0 only if the tone is clean.
        Some("loop-test") if args.len() >= 3 => {
            use reroute_wasapi::spawn_render;
            let secs: u64 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(3);
            let freq: f32 = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(440.0);
            let play = find(&devs, Flow::Render, &args[1]);
            let rec = find(&devs, Flow::Capture, &args[2]);
            println!("play {freq} Hz into : {}", play.name);
            println!("record from      : {}", rec.name);
            let mut phase = 0.0f32;
            let step = 2.0 * std::f32::consts::PI * freq / 48_000.0;
            let _play = spawn_render(play.id.clone(), move |buf| {
                for fr in buf.chunks_exact_mut(2) { let v = 0.3 * phase.sin(); fr[0] = v; fr[1] = v; phase = (phase + step) % (2.0 * std::f32::consts::PI); }
            }).unwrap_or_else(|e| { eprintln!("can't play: {e}"); std::process::exit(1) });
            let st = record_tone(rec.id.clone(), freq, 1000, secs);
            std::process::exit(if report_tone(&st, freq) { 0 } else { 1 });
        }
        Some("apps") => for a in list_app_sessions().expect("sessions") {
            println!("{:<24} pid {:<7} {}", a.exe, a.pid, if a.active { "playing" } else { "idle" });
        },
        Some("devices") => for d in &devs {
            println!("{:?}\t{}\t{}", d.flow, d.name, d.id);
        },
        // tone <playback device> <secs> [freq=440]: just play a tone (for end-to-end tests).
        Some("tone") if args.len() >= 3 => {
            use reroute_wasapi::spawn_render;
            let secs: u64 = args[2].parse().unwrap_or(5);
            let freq: f32 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(440.0);
            let (play_id, play_name) = if args[1] == "default" { ("default".to_string(), "the default device".to_string()) } else { let d = find(&devs, Flow::Render, &args[1]); (d.id.clone(), d.name.clone()) };
            println!("playing {freq} Hz into {play_name} for {secs}s");
            let mut phase = 0.0f32;
            let step = 2.0 * std::f32::consts::PI * freq / 48_000.0;
            let _p = spawn_render(play_id, move |buf| {
                for fr in buf.chunks_exact_mut(2) { let v = 0.3 * phase.sin(); fr[0] = v; fr[1] = v; phase = (phase + step) % (2.0 * std::f32::consts::PI); }
            }).unwrap_or_else(|e| { eprintln!("can't play: {e}"); std::process::exit(1) });
            std::thread::sleep(Duration::from_secs(secs));
        }
        // listen <recording device> <secs> [freq=440]: record and check for a clean tone. Exit 0 = clean tone heard.
        // volume <render|capture> <device name or id> [percent] [mute|unmute]: read or set a device's Windows volume
        Some("volume") if args.len() >= 3 => {
            let flow = if args[1].eq_ignore_ascii_case("capture") { Flow::Capture } else { Flow::Render };
            let d = find(&devs, flow, &args[2]);
            for a in &args[3..] {
                let r = match a.as_str() {
                    "mute" => reroute_wasapi::set_endpoint_mute(&d.id, true),
                    "unmute" => reroute_wasapi::set_endpoint_mute(&d.id, false),
                    p => reroute_wasapi::set_endpoint_volume(&d.id, p.parse::<f32>().unwrap_or(100.0) / 100.0),
                };
                if let Err(e) = r { eprintln!("failed: {e}"); std::process::exit(1) }
            }
            let (v, m) = reroute_wasapi::get_endpoint_volume(&d.id).unwrap_or((0.0, false));
            println!("{}: volume {:.0}%{}", d.name, v * 100.0, if m { ", muted" } else { "" });
        }
        // rename <render|capture> <device name or id> <new name>: rename an endpoint in Windows (run as administrator)
        Some("rename") if args.len() >= 4 => {
            let flow = if args[1].eq_ignore_ascii_case("capture") { Flow::Capture } else { Flow::Render };
            let d = find(&devs, flow, &args[2]);
            match reroute_wasapi::set_endpoint_name(&d.id, &args[3]) {
                Ok(now) => println!("{}  ->  {now}", d.name),
                Err(e) => { eprintln!("rename failed: {e}"); std::process::exit(1) }
            }
        }
        Some("listen") if args.len() >= 3 => {
            let secs: u64 = args[2].parse().unwrap_or(4);
            let freq: f32 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(440.0);
            let rec = find(&devs, Flow::Capture, &args[1]);
            println!("listening to {}", rec.name);
            let st = record_tone(rec.id.clone(), freq, 1000, secs);
            std::process::exit(if report_tone(&st, freq) { 0 } else { 1 });
        }
        Some("route") if args.len() >= 3 => {
            let secs: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5);
            let gain: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(-60.0);
            let k = find(&devs, Flow::Render, &args[2]);
            let (label, spec) = if let Some(app) = args[1].strip_prefix("app:") {
                let pid = find_pid_by_exe(app).unwrap_or_else(|| { eprintln!("no running process named '{app}'"); std::process::exit(1) });
                (format!("app {app} (pid {pid})"), SourceSpec::App { exe: app.to_lowercase(), pid })
            } else {
                let (loopback, sname) = match args[1].strip_prefix("loopback:") { Some(n) => (true, n), None => (false, args[1].as_str()) };
                let s = find(&devs, if loopback { Flow::Render } else { Flow::Capture }, sname);
                (format!("{} {}", if loopback { "loopback" } else { "capture" }, s.name), SourceSpec::Device { device_id: s.id.clone(), loopback })
            };
            println!("{label} -> {}  (sink gain {gain} dB, {secs}s)", k.name);

            let engine = Engine::new(
                vec![spec],
                vec![SinkSpec::one(k.id.clone())],
            ).expect("engine");
            let ch = engine.add_channel().expect("channel");
            engine.set_members(ch, vec![0], vec![]).expect("members");
            engine.send(Command::SetSinkGain { sink: sink(0), db: gain }).unwrap();
            if let Some(w) = engine.send(Command::SetCrosspoint { src: src(ch), sink: sink(0), db: Some(0.0) }).unwrap_or_else(|e| { eprintln!("error: {e}"); std::process::exit(1) }) { eprintln!("warning: {w}"); }
            for _ in 0..secs * 2 {
                std::thread::sleep(Duration::from_millis(500));
                println!("source peak {:.4}   sink peak {:.5}", engine.meters.take_source(ch as usize), engine.meters.take_sink(0));
            }
            let st = engine.stats();
            println!("mixer: {} blocks, {} late (worst {} periods behind), slowest block {} us (budget 5000)", st.ticks, st.late_ticks, st.max_behind, st.max_work_us);
            for r in &st.sources { println!("source ring: {} underruns, {} drift corrections, {} trims, {} dropped packets", r.underruns, r.corrections, r.trims, r.drops); }
            for r in &st.sinks { println!("sink ring:   {} underruns, {} drift corrections, {} trims, {} dropped packets", r.underruns, r.corrections, r.trims, r.drops); }
        }
        _ => usage(),
    }
}


/// Continuity statistics of a recorded pure tone (left channel).
#[derive(Default, Clone)]
struct ToneStats { frames: u64, peak: f32, crossings: u64, jumps: u64, max_jump: f32, dropouts: u64, run: u32, prev: f32, seen_signal: bool, jump_limit: f32 }

impl ToneStats {
    fn feed(&mut self, d: &[f32]) {
        for fr in d.chunks_exact(2) {
            let x = fr[0];
            self.peak = self.peak.max(x.abs());
            if self.prev <= 0.0 && x > 0.0 { self.crossings += 1; }
            let j = (x - self.prev).abs();
            if self.frames > 0 {
                if j > self.jump_limit { self.jumps += 1; }
                if j > self.max_jump { self.max_jump = j; }
            }
            // 16 samples (0.33 ms) of near-silence in the middle of a tone = a dropout
            if x.abs() < 0.0005 {
                self.run += 1;
                if self.run == 16 && self.seen_signal { self.dropouts += 1; }
            } else {
                self.run = 0;
                if x.abs() > 0.05 { self.seen_signal = true; }
            }
            self.prev = x;
            self.frames += 1;
        }
    }
}

/// Record `secs` seconds from a capture device (after a warm-up) and return continuity statistics for a 0.3-amplitude tone.
fn record_tone(rec_id: String, freq: f32, warm_ms: u64, secs: u64) -> ToneStats {
    use reroute_wasapi::{spawn_capture, CaptureTarget};
    use std::sync::{Arc, Mutex};
    // a clean 0.3-amplitude sine never moves more than this between samples; allow 2.5x + slack
    let limit = 2.5 * 0.3 * 2.0 * std::f32::consts::PI * freq / 48_000.0 + 0.005;
    let stats = Arc::new(Mutex::new(ToneStats { jump_limit: limit, ..Default::default() }));
    let s2 = stats.clone();
    let _cap = spawn_capture(CaptureTarget::Device { id: rec_id, loopback: false }, move |d| { s2.lock().unwrap().feed(d); })
        .unwrap_or_else(|e| { eprintln!("can't record: {e}"); std::process::exit(1) });
    std::thread::sleep(Duration::from_millis(warm_ms));
    *stats.lock().unwrap() = ToneStats { jump_limit: limit, ..Default::default() };
    std::thread::sleep(Duration::from_secs(secs));
    let r = stats.lock().unwrap().clone();
    r
}

/// Print the result; true only for a clean tone (right pitch, no dropouts, no sudden jumps).
fn report_tone(s: &ToneStats, freq: f32) -> bool {
    let dur = s.frames as f32 / 48_000.0;
    let est = if dur > 0.0 { s.crossings as f32 / dur } else { 0.0 };
    println!("recorded {dur:.2} s: peak {:.3}, frequency {est:.1} Hz, dropouts {}, jumps {} (largest {:.3})", s.peak, s.dropouts, s.jumps, s.max_jump);
    let pitch_ok = (est - freq).abs() < freq * 0.02;
    if s.peak < 0.001 { println!("SILENT: nothing arrived"); false }
    else if s.peak > 0.05 && pitch_ok && s.dropouts == 0 && s.jumps == 0 { println!("CLEAN: an unbroken tone arrived"); true }
    else if s.peak > 0.05 { println!("GLITCHY: the tone arrived but with {} dropouts and {} jumps", s.dropouts, s.jumps); false }
    else { println!("WRONG: signal present but not the expected tone"); false }
}
