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
        Some("apps") => for a in list_app_sessions().expect("sessions") {
            println!("{:<24} pid {:<7} {}", a.exe, a.pid, if a.active { "playing" } else { "idle" });
        },
        Some("devices") => for d in &devs {
            println!("{:?}\t{}", d.flow, d.name);
        },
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
