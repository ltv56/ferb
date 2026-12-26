mod command_line;
mod mouse;
mod run;
mod turn;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use mouse::Action;
use run::End;

const USAGE: &str = "usage: ferb run [--timeout <seconds>] -- <program> [arguments]
       ferb mouse move <x> <y> [ms] | down [ms] | up

run: runs the program on a desktop that nobody sees, and stops all that it started.
Its exit code says how the test went: 0 it passed, 77 it could not tell, anything else it failed.
ferb answers with 0, 77 or 1 for that, and with 2 when the program did not run at all.

mouse: only inside a run. Moves a pointer that only the apps under test see, and its left button. Only one run at a
time has a button down, so `down` waits up to 30 s for its turn, or the time given, and then exits with 77.
0 means that the news was sent, if there was a window to send it to, not that the app acted on it.
Wait for what it does.";

/// What a test answers when it could not check anything. Other test runners use this number too.
const NOT_COUNTED: u32 = 77;
const TIMEOUT: Duration = Duration::from_secs(60);
const MOVE_TIME: Duration = Duration::from_millis(100);
/// How long `down` waits for the other runs that have a button down.
const TURN_WAIT: Duration = Duration::from_secs(30);

/// Why a command did not do what it was asked, and what to exit with.
pub struct Stop {
    code: u8,
    why: String,
}

impl Stop {
    /// It could not tell. The app is not to blame.
    fn not_counted(why: &str) -> Self {
        Self {
            code: 77,
            why: why.to_owned(),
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

enum Order<'a> {
    Run(Duration, &'a [String]),
    Mouse(Action),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match read(&args) {
        Ok(Order::Run(timeout, program)) => test(timeout, program),
        Ok(Order::Mouse(action)) => match mouse::run(&action) {
            Ok(()) => ExitCode::SUCCESS,
            Err(stop) => {
                eprintln!("{}", stop.why);
                ExitCode::from(stop.code)
            }
        },
        Err(wrong) => {
            eprintln!("{wrong}\n\n{USAGE}");
            ExitCode::from(2)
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

fn read(args: &[String]) -> Result<Order<'_>, String> {
    let (command, rest) = args.split_first().ok_or("what should it do?")?;
    match command.as_str() {
        "run" => read_run(rest),
        "mouse" => read_mouse(rest).map(Order::Mouse),
        _ => Err(format!("there is no command {command:?}")),
    }
}

fn read_run(mut rest: &[String]) -> Result<Order<'_>, String> {
    let mut timeout = TIMEOUT;
    loop {
        match rest {
            [flag, seconds, more @ ..] if flag == "--timeout" => {
                let seconds: u32 = seconds
                    .parse()
                    .map_err(|_| format!("{seconds:?} is no number of seconds"))?;
                timeout = Duration::from_secs(seconds.into());
                rest = more;
            }
            [flag, program @ ..] if flag == "--" && !program.is_empty() => {
                return Ok(Order::Run(timeout, program));
            }
            _ => return Err("the program to run comes after --".to_owned()),
        }
    }
}

fn millis(word: &str) -> Result<Duration, String> {
    let ms: u32 = word
        .parse()
        .map_err(|_| format!("{word:?} is no number of milliseconds"))?;
    Ok(Duration::from_millis(ms.into()))
}

fn read_mouse(words: &[String]) -> Result<Action, String> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let side = |word: &str| {
        word.parse::<i16>()
            .map_err(|_| format!("{word:?} is no place on a screen"))
    };
    match words[..] {
        ["down"] => Ok(Action::Down { wait: TURN_WAIT }),
        ["down", ms] => Ok(Action::Down { wait: millis(ms)? }),
        ["up"] => Ok(Action::Up),
        ["move", x, y, ref time @ ..] if time.len() <= 1 => {
            let time = time
                .first()
                .map(|ms| millis(ms))
                .transpose()?
                .unwrap_or(MOVE_TIME);
            Ok(Action::Move {
                to: (side(x)?, side(y)?),
                time,
            })
        }
        _ => Err("the mouse can move <x> <y> [ms], go down or go up".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn order(line: &str) -> Result<(u64, String), String> {
        match read(&words(line))? {
            Order::Run(timeout, program) => Ok((timeout.as_secs(), program.join(" "))),
            Order::Mouse(action) => Err(format!("{action:?}")),
        }
    }

    #[test]
    fn the_mouse_moves_in_a_tenth_of_a_second_if_not_told_otherwise() {
        let action = |line| match read(&words(line)) {
            Ok(Order::Mouse(action)) => Some(action),
            _ => None,
        };
        let moves = |to, ms| {
            Some(Action::Move {
                to,
                time: Duration::from_millis(ms),
            })
        };
        assert_eq!(action("mouse move 5 -6"), moves((5, -6), 100));
        assert_eq!(action("mouse move 5 6 0"), moves((5, 6), 0));
        let down = |ms| {
            Some(Action::Down {
                wait: Duration::from_millis(ms),
            })
        };
        assert_eq!(action("mouse down"), down(30_000));
        assert_eq!(action("mouse down 200"), down(200));
        assert_eq!(action("mouse up"), Some(Action::Up));
    }

    #[test]
    fn options_come_before_the_program_and_its_own_come_after() {
        assert_eq!(order("run -- app"), Ok((60, "app".to_owned())));
        assert_eq!(
            order("run --timeout 5 -- app --timeout 9"),
            Ok((5, "app --timeout 9".to_owned()))
        );
    }

    #[test]
    fn a_wrong_line_is_refused() {
        for line in [
            "",
            "walk -- app",
            "run",
            "run --",
            "run app",
            "run --timeout -- app",
            "run --timeout -1 -- app",
            "mouse",
            "mouse click",
            "mouse down 1 2",
            "mouse down now",
            "mouse move 1",
            "mouse move a 1",
            "mouse move 1 40000",
            "mouse move 1 1 -5",
            "mouse move 1 1 5 6",
        ] {
            assert!(read(&words(line)).is_err(), "{line}");
        }
    }
}
