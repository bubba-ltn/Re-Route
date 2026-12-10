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
                vec![SinkSpec { device_id: k.id.clone() }],
            ).expect("engine");
            engine.send(Command::SetSinkGain { sink: sink(0), db: gain }).unwrap();
            engine.send(Command::SetCrosspoint { src: src(0), sink: sink(0), db: Some(0.0) }).unwrap_or_else(|e| { eprintln!("error: {e}"); std::process::exit(1) });
            for _ in 0..secs * 2 {
                std::thread::sleep(Duration::from_millis(500));
                println!("source peak {:.4}   sink peak {:.5}", engine.meters.take_source(0), engine.meters.take_sink(0));
            }
        }
        _ => usage(),
    }
}
