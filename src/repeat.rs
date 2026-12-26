//! `ferb run --repeat`: the same test again and again, to find one that only passes sometimes. Each time is a `ferb
//! run` of its own, so that nothing is left over from the time before, and all of it ends with this one.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::order::RunOptions;
use crate::{report, run};

/// What a run may take besides its test: to start, to take pictures and to write its report.
const AROUND: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Counts {
    pub passed: u32,
    pub failed: u32,
    pub not_counted: u32,
}

impl Counts {
    /// It fails if it failed once. It is not counted if it never failed, but could not always be told.
    pub fn outcome(&self) -> (&'static str, u8) {
        match (self.failed, self.not_counted) {
            (0, 0) => ("PASS", 0),
            (0, _) => ("NOT COUNTED", 77),
            _ => ("FAIL", 1),
        }
    }
}

pub fn repeat(options: &RunOptions, program: &[String]) -> Result<u8, String> {
    let tool = std::env::current_exe().map_err(|error| format!("cannot run again: {error}"))?;
    let cannot = |error: std::io::Error| format!("cannot write the report: {error}");
    let folder = options.report.map(Path::new);
    if let Some(folder) = folder {
        std::fs::create_dir_all(folder).map_err(cannot)?;
        report::clear(folder).map_err(cannot)?;
    }
    let (start, started) = (Instant::now(), report::now());
    let mut counts = Counts::default();
    let times = options.repeat;
    for number in 1..=times {
        eprintln!("{number} of {times}:");
        let mut again = vec![tool.to_string_lossy().into_owned(), "run".to_owned()];
        again.extend(["--timeout".to_owned(), options.timeout.as_secs().to_string()]);
        if options.expect_fail {
            again.push("--expect-fail".to_owned());
        }
        if let Some(folder) = folder {
            let one = folder.join(number.to_string());
            again.extend(["--report".to_owned(), one.to_string_lossy().into_owned()]);
        }
        again.push("--".to_owned());
        again.extend_from_slice(program);
        let done = run::beside(&again, options.timeout + AROUND)
            .map_err(|error| format!("cannot run again: {}", error.message()))?;
        match done.code {
            Some(0) => counts.passed += 1,
            Some(77) => counts.not_counted += 1,
            Some(1) | None => counts.failed += 1,
            // It said why. It would say the same every time.
            Some(_) => return Ok(2),
        }
    }
    let (outcome, exit) = counts.outcome();
    let took = start.elapsed();
    let Counts {
        passed,
        failed,
        not_counted,
    } = counts;
    eprintln!(
        "{outcome} {passed} of {times} passed, {failed} failed, {not_counted} not counted ({:.1} s)",
        took.as_secs_f32()
    );
    if let Some(folder) = folder {
        let json = format!(
            "{{\"outcome\":{},\"exit\":{exit},\"seconds\":{:.1},\"started\":{started},\"runs\":{times},\
             \"passed\":{passed},\"failed\":{failed},\"not_counted\":{not_counted},\"program\":[{}]}}\n",
            report::quoted(outcome),
            took.as_secs_f32(),
            report::list(program),
        );
        std::fs::write(folder.join("result.json"), json).map_err(cannot)?;
    }
    Ok(exit)
}
