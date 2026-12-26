mod command_line;
mod run;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use run::End;

const USAGE: &str = "usage: ferb run [--timeout <seconds>] -- <program> [arguments]

Runs the program on a desktop that nobody sees, and stops all that it started.
Its exit code says how the test went: 0 it passed, 77 it could not tell, anything else it failed.
ferb answers with 0, 77 or 1 for that, and with 2 when the program did not run at all.";

/// What a test answers when it could not check anything. Other test runners use this number too.
const NOT_COUNTED: u32 = 77;
const TIMEOUT: Duration = Duration::from_secs(60);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (timeout, program) = match read(&args) {
        Ok(order) => order,
        Err(wrong) => {
            eprintln!("{wrong}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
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

fn read(args: &[String]) -> Result<(Duration, &[String]), String> {
    let (command, mut rest) = args.split_first().ok_or("what should it do?")?;
    if command != "run" {
        return Err(format!("there is no command {command:?}"));
    }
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
            [flag, program @ ..] if flag == "--" && !program.is_empty() => return Ok((timeout, program)),
            _ => return Err("the program to run comes after --".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(line: &str) -> Result<(u64, String), String> {
        let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        read(&args).map(|(timeout, program)| (timeout.as_secs(), program.join(" ")))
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
        ] {
            assert!(order(line).is_err(), "{line}");
        }
    }
}
