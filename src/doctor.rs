//! `ferb doctor`: what on this PC could spoil a test or a measurement. It changes nothing.

use std::path::Path;

use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

use crate::machine::{self, Screen};

/// Programs against cheating in games, by the names of their services and drivers. Some ban for tools that hook
/// into other programs. ferb does not, and this is a reason to keep it so.
const ANTI_CHEAT: [(&str, &str); 6] = [
    ("vgk", "Vanguard"),
    ("vgc", "Vanguard"),
    ("EasyAntiCheat", "Easy Anti-Cheat"),
    ("EasyAntiCheat_EOS", "Easy Anti-Cheat"),
    ("BEService", "BattlEye"),
    ("FACEIT", "FACEIT"),
];

pub fn run() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut cheat: Vec<&str> = ANTI_CHEAT
        .iter()
        .filter(|(service, _)| machine::service_runs(service))
        .map(|(_, name)| *name)
        .collect();
    cheat.dedup();
    line(
        cheat.is_empty(),
        "anti-cheat",
        &if cheat.is_empty() {
            "none of those known runs".to_owned()
        } else {
            format!(
                "{} runs. Do not put code into other programs on this PC.",
                cheat.join(", ")
            )
        },
    );
    let defender = machine::service_runs("WinDefend");
    let held = "Defender is on: it may hold back or remove a build that nobody has signed";
    line(
        !defender,
        "antivirus",
        if defender { held } else { "Defender is off" },
    );
    match machine::memory() {
        Ok(memory) => {
            let (free, to_commit) = (gb(memory.free), gb(memory.to_commit));
            line(
                to_commit >= 4.0,
                "memory",
                &format!("{free:.1} GB of RAM free, {to_commit:.1} GB to commit"),
            );
        }
        Err(error) => line(false, "memory", &error.message()),
    }
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned()) + "\\";
    let here = std::env::current_dir().unwrap_or_default();
    for folder in [Path::new(&system), &here] {
        match machine::disk_free(folder) {
            Ok(free) => {
                let free = gb(free);
                line(
                    free >= 5.0,
                    "disk",
                    &format!("{free:.1} GB free for {}", folder.display()),
                );
            }
            Err(error) => line(false, "disk", &error.message()),
        }
    }
    let screen = machine::screen();
    let text = match screen {
        Screen::On => "on",
        Screen::Off => "off: do not measure now",
        Screen::Locked => "locked: do not measure now",
    };
    line(screen == Screen::On, "screen", text);
    for (place, dpi) in machine::monitors() {
        let size = format!("{}x{}", place.right - place.left, place.bottom - place.top);
        let text = format!(
            "{size} at {},{}, scale {} %",
            place.left,
            place.top,
            dpi * 100 / 96
        );
        line(true, "monitor", &text);
    }
}

/// Cut, not rounded: a number must not read as enough when it is just below.
fn gb(bytes: u64) -> f64 {
    (bytes as f64 / f64::from(1 << 30) * 10.0).floor() / 10.0
}

fn line(fine: bool, topic: &str, text: &str) {
    println!("{} {topic}: {text}", if fine { "ok  " } else { "warn" });
}
