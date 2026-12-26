mod check;
mod command_line;
mod drop;
mod inside;
mod mouse;
mod order;
mod run;
mod shot;
mod turn;
mod wait;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use order::Order;
use run::End;

const USAGE: &str = "usage: ferb run [--timeout <seconds>] -- <program> [arguments]
       ferb mouse move <x> <y> [ms] | down [ms] | up
       ferb shot <window> <file.png>
       ferb wait window <window> [ms]
       ferb wait pixel <window> <x> <y> <rrggbb | changed> [ms]
       ferb wait line <file> <text> [ms]
       ferb check <window> <exe> [source folder]
       ferb drop <file> <x> <y>

run: runs the program on a desktop that nobody sees, and stops all that it started.
Its exit code says how the test went: 0 it passed, 77 it could not tell, anything else it failed.
ferb answers with 0, 77 or 1 for that, and with 2 when the program did not run at all.

mouse: only inside a run. Moves a pointer that only the apps under test see, and its left button. Only one run at a
time has a button down, so `down` waits up to 30 s for its turn, or the time given, and then exits with 77.
0 means that the news was sent, if there was a window to send it to, not that the app acted on it.
Wait for what it does.

shot, wait window, wait pixel: only inside a run. A window is named by its title or its class. x and y are counted
from its top left corner. wait gives up after 10 s, or the time given, and exits with 1.

check: only inside a run. Exits with 77 if the window is not of that program, or if the program is older than a file
under the source folder. drop: only inside a run. Drags the file to that place, and exits with 1 if it is not taken.";

/// What a test answers when it could not check anything. Other test runners use this number too.
const NOT_COUNTED: u32 = 77;

/// Why a command did not do what it was asked, and what to exit with.
pub struct Stop {
    code: u8,
    why: String,
}

impl Stop {
    /// What was asked for did not come.
    fn failed(why: String) -> Self {
        Self { code: 1, why }
    }

    /// It could not tell. The app is not to blame.
    fn not_counted(why: impl Into<String>) -> Self {
        Self {
            code: 77,
            why: why.into(),
        }
    }
}

impl<T: Into<String>> From<T> for Stop {
    fn from(why: T) -> Self {
        Self {
            code: 2,
            why: why.into(),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match order::read(&args) {
        Ok(Order::Run(timeout, program)) => return test(timeout, program),
        Ok(Order::Mouse(action)) => mouse::run(&action),
        Ok(Order::Shot(window, file)) => shot::run(window, file),
        Ok(Order::Wait(until, time)) => wait::run(&until, time),
        Ok(Order::Check(window, exe, sources)) => check::run(window, exe, sources),
        Ok(Order::Drop(file, to)) => drop::run(file, to),
        Err(wrong) => Err(format!("{wrong}\n\n{USAGE}").into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(stop) => {
            eprintln!("{}", stop.why);
            ExitCode::from(stop.code)
        }
    }
}

fn test(timeout: Duration, program: &[String]) -> ExitCode {
    let start = Instant::now();
    let end = match run::run(program, timeout) {
        Ok(end) => end,
        Err(error) => {
            eprintln!("could not run {}: {}", program[0], error.message());
            return ExitCode::from(2);
        }
    };
    let (outcome, answer) = match end {
        End::Exit(0) => ("PASS".to_owned(), 0),
        End::Exit(NOT_COUNTED) => ("NOT COUNTED".to_owned(), 77),
        End::Exit(code) => (format!("FAIL exit code {}", code.cast_signed()), 1),
        End::Late => (format!("FAIL still running after {} s", timeout.as_secs()), 1),
    };
    eprintln!("{outcome} ({:.1} s)", start.elapsed().as_secs_f32());
    ExitCode::from(answer)
}
