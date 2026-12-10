use reroute_engine::{sink, src, Command, Engine, SinkSpec, SourceSpec};
use reroute_wasapi::{get_app_output, set_app_output, find_pid_by_exe, list_app_sessions, list_devices, Device, Flow};
use std::time::Duration;

fn usage() -> ! {
    eprintln!("usage:\n  reroute-cli devices\n  reroute-cli route <source-substring> <sink-substring> [seconds=5] [sink_gain_db=-60]\n    source = a capture device, 'loopback:<output substring>', or 'app:<exe name>'");
    std::process::exit(2)
}

fn find<'a>(devs: &'a [Device], flow: Flow, needle: &str) -> &'a Device {
    devs.iter().find(|d| d.flow == flow && d.name.to_lowercase().contains(&needle.to_lowercase()))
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
        // (use a virtual cable's two ends to test the driver). Exits 0 on pass, 1 on fail.
        Some("loop-test") if args.len() >= 3 => {
            use reroute_wasapi::{spawn_capture, spawn_render, CaptureTarget};
            use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
            use std::sync::Arc;
            let secs: u64 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(3);
            let freq: f32 = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(440.0);
            let play = find(&devs, Flow::Render, &args[1]);
            let rec = find(&devs, Flow::Capture, &args[2]);
            println!("play {freq} Hz into  : {}
record from       : {}", play.name, rec.name);

            let peak = Arc::new(AtomicU32::new(0));
            let frames = Arc::new(AtomicU64::new(0));
            let crossings = Arc::new(AtomicU64::new(0));
            let (p2, f2, c2) = (peak.clone(), frames.clone(), crossings.clone());
            let mut prev = 0.0f32;
            let _cap = spawn_capture(CaptureTarget::Device { id: rec.id.clone(), loopback: false }, move |d| {
                for fr in d.chunks_exact(2) {
                    let x = fr[0];
                    p2.fetch_max(x.abs().to_bits(), Ordering::Relaxed);
                    if prev <= 0.0 && x > 0.0 { c2.fetch_add(1, Ordering::Relaxed); }
                    prev = x;
                }
                f2.fetch_add((d.len() / 2) as u64, Ordering::Relaxed);
            }).unwrap_or_else(|e| { eprintln!("can't record: {e}"); std::process::exit(1) });
            let mut phase = 0.0f32;
            let step = 2.0 * std::f32::consts::PI * freq / 48_000.0;
            let _play = spawn_render(play.id.clone(), move |buf| {
                for fr in buf.chunks_exact_mut(2) { let v = 0.3 * phase.sin(); fr[0] = v; fr[1] = v; phase = (phase + step) % (2.0 * std::f32::consts::PI); }
            }).unwrap_or_else(|e| { eprintln!("can't play: {e}"); std::process::exit(1) });

            // Ignore the first second (streams starting up), measure the rest.
            std::thread::sleep(Duration::from_millis(1000));
            peak.store(0, Ordering::Relaxed); let (f0, c0) = (frames.load(Ordering::Relaxed), crossings.load(Ordering::Relaxed));
            std::thread::sleep(Duration::from_secs(secs));
            let pk = f32::from_bits(peak.load(Ordering::Relaxed));
            let dur = (frames.load(Ordering::Relaxed) - f0) as f32 / 48_000.0;
            let est = if dur > 0.0 { (crossings.load(Ordering::Relaxed) - c0) as f32 / dur } else { 0.0 };
            println!("recorded {dur:.2} s, peak {pk:.3}, estimated frequency {est:.1} Hz");
            let ok = pk > 0.05 && (est - freq).abs() < freq * 0.05;
            println!("{}", if ok { "PASS: the tone came through the cable" } else if pk < 0.001 { "SILENT: nothing arrived on the recording device" } else { "FAIL: signal arrived but is not the tone we played" });
            std::process::exit(if ok { 0 } else { 1 });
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
            let play = find(&devs, Flow::Render, &args[1]);
            println!("playing {freq} Hz into {} for {secs}s", play.name);
            let mut phase = 0.0f32;
            let step = 2.0 * std::f32::consts::PI * freq / 48_000.0;
            let _p = spawn_render(play.id.clone(), move |buf| {
                for fr in buf.chunks_exact_mut(2) { let v = 0.3 * phase.sin(); fr[0] = v; fr[1] = v; phase = (phase + step) % (2.0 * std::f32::consts::PI); }
            }).unwrap_or_else(|e| { eprintln!("can't play: {e}"); std::process::exit(1) });
            std::thread::sleep(Duration::from_secs(secs));
        }
        // listen <recording device> <secs> [freq=440]: record and check for the tone. Exit 0 = tone heard.
        Some("listen") if args.len() >= 3 => {
            use reroute_wasapi::{spawn_capture, CaptureTarget};
            use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
            use std::sync::Arc;
            let secs: u64 = args[2].parse().unwrap_or(4);
            let freq: f32 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(440.0);
            let rec = find(&devs, Flow::Capture, &args[1]);
            let peak = Arc::new(AtomicU32::new(0));
            let frames = Arc::new(AtomicU64::new(0));
            let crossings = Arc::new(AtomicU64::new(0));
            let (p2, f2, c2) = (peak.clone(), frames.clone(), crossings.clone());
            let mut prev = 0.0f32;
            let _cap = spawn_capture(CaptureTarget::Device { id: rec.id.clone(), loopback: false }, move |d| {
                for fr in d.chunks_exact(2) {
                    let x = fr[0];
                    p2.fetch_max(x.abs().to_bits(), Ordering::Relaxed);
                    if prev <= 0.0 && x > 0.0 { c2.fetch_add(1, Ordering::Relaxed); }
                    prev = x;
                }
                f2.fetch_add((d.len() / 2) as u64, Ordering::Relaxed);
            }).unwrap_or_else(|e| { eprintln!("can't record: {e}"); std::process::exit(1) });
            std::thread::sleep(Duration::from_millis(1000));
            peak.store(0, Ordering::Relaxed);
            let (f0, c0) = (frames.load(Ordering::Relaxed), crossings.load(Ordering::Relaxed));
            std::thread::sleep(Duration::from_secs(secs));
            let pk = f32::from_bits(peak.load(Ordering::Relaxed));
            let dur = (frames.load(Ordering::Relaxed) - f0) as f32 / 48_000.0;
            let est = if dur > 0.0 { (crossings.load(Ordering::Relaxed) - c0) as f32 / dur } else { 0.0 };
            println!("listened to {} for {dur:.2} s: peak {pk:.3}, estimated frequency {est:.1} Hz", rec.name);
            let ok = pk > 0.05 && (est - freq).abs() < freq * 0.05;
            println!("{}", if ok { "HEARD: the tone is on this recording device" } else if pk < 0.001 { "SILENT: nothing on this recording device" } else { "OTHER: signal present but not the expected tone" });
            std::process::exit(if ok { 0 } else { 1 });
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
                vec![SinkSpec { device_id: Some(k.id.clone()) }],
            ).expect("engine");
            let ch = engine.add_channel().expect("channel");
            engine.set_members(ch, vec![0], vec![]).expect("members");
            engine.send(Command::SetSinkGain { sink: sink(0), db: gain }).unwrap();
            engine.send(Command::SetCrosspoint { src: src(ch), sink: sink(0), db: Some(0.0) }).unwrap_or_else(|e| { eprintln!("error: {e}"); std::process::exit(1) });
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
