//! `ferb page`: the reports of several tests on one page that needs nothing else, for someone to look through once.
//! What a test wrote is not to be trusted, so all of it is put in as text.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;
use windows::Win32::Security::Cryptography::{
    CRYPT_STRING, CRYPT_STRING_BASE64, CRYPT_STRING_NOCRLF, CryptBinaryToStringA,
};
use windows::core::PSTR;

use crate::{Stop, report};

/// The end of a log is what tells why, and a page of megabytes does not open.
const LOG_LINES: usize = 200;
const LOG_BYTES: usize = 64 * 1024;
const STYLE: &str = "body{font:15px/1.5 system-ui,sans-serif;max-width:60em;margin:auto;padding:1em;\
color:#111;background:#fff}@media(prefers-color-scheme:dark){body{color:#ddd;background:#16171a}}\
section{border-left:4px solid #888;padding-left:1em;margin:2em 0}.FAIL{border-color:#c62828}\
.PASS{border-color:#2e7d32}.NOT{border-color:#b7791f}h2 b,li b{margin-right:.5em}.FAIL>h2 b,li.FAIL b\
{color:#c62828}.PASS>h2 b,li.PASS b{color:#2e7d32}.NOT>h2 b,li.NOT b{color:#b7791f}img{max-width:100%;\
border:1px solid #888;display:block;margin:.5em 0}pre{overflow-x:auto;background:#8881;padding:.5em}\
table{border-collapse:collapse}td{border-top:1px solid #8884;padding:.2em .8em .2em 0;vertical-align:top}\
td:nth-child(2),td:nth-child(3){white-space:nowrap}code{overflow-wrap:anywhere}a{color:inherit}";

struct Test {
    folder: PathBuf,
    result: Value,
    /// Each time, if it was repeated.
    runs: Vec<Test>,
}

impl Test {
    fn read(folder: &Path) -> Result<Self, Stop> {
        let file = folder.join("result.json");
        let cannot =
            |why: String| Stop::not_counted(format!("there is no report in {}: {why}", folder.display()));
        let text = std::fs::read_to_string(&file).map_err(|error| cannot(error.to_string()))?;
        let result: Value = serde_json::from_str(&text).map_err(|error| cannot(error.to_string()))?;
        let times = result["runs"].as_u64().unwrap_or(0).min(10_000);
        let runs = (1..=times)
            .map(|number| Self::read(&folder.join(number.to_string())))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            folder: folder.to_owned(),
            result,
            runs,
        })
    }

    fn outcome(&self) -> &str {
        self.result["outcome"].as_str().unwrap_or("?")
    }

    /// The first word of the outcome, which names its colour.
    fn kind(&self) -> &str {
        match self.outcome() {
            "PASS" => "PASS",
            "NOT COUNTED" => "NOT",
            _ => "FAIL",
        }
    }

    /// What needs looking at comes first.
    fn rank(&self) -> u8 {
        match self.kind() {
            "FAIL" => 0,
            "NOT" => 1,
            _ => 2,
        }
    }

    /// Why, in one line: how often it passed, or what the run and the last step that went wrong say.
    fn reason(&self) -> String {
        if !self.runs.is_empty() {
            let count = |name: &str| self.result[name].as_u64().unwrap_or(0);
            return format!(
                "{} of {} passed, {} failed, {} not counted",
                count("passed"),
                count("runs"),
                count("failed"),
                count("not_counted")
            );
        }
        let steps = self.result["steps"].as_array().into_iter().flatten();
        let wrong = steps.rev().find(|step| step["exit"].as_u64() != Some(0));
        let step = wrong
            .filter(|_| self.kind() != "PASS")
            .and_then(|step| step["why"].as_str());
        let why = [self.result["why"].as_str(), step];
        let why: Vec<&str> = why.into_iter().flatten().filter(|why| !why.is_empty()).collect();
        why.join(": ")
    }

    fn name(&self) -> String {
        let name = self
            .folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        name.unwrap_or_else(|| self.folder.display().to_string())
    }
}

/// As text in a page, whatever is in it.
fn text(raw: &str) -> String {
    let mut safe = String::with_capacity(raw.len());
    for each in raw.chars() {
        match each {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            each => safe.push(each),
        }
    }
    safe
}

pub fn base64(bytes: &[u8]) -> Option<String> {
    let flags = CRYPT_STRING(CRYPT_STRING_BASE64.0 | CRYPT_STRING_NOCRLF);
    let mut length = 0;
    if !unsafe { CryptBinaryToStringA(bytes, flags, None, &mut length) }.as_bool() {
        return None;
    }
    let mut out = vec![0u8; length as usize];
    if !unsafe { CryptBinaryToStringA(bytes, flags, Some(PSTR(out.as_mut_ptr())), &mut length) }.as_bool() {
        return None;
    }
    out.truncate(length as usize);
    String::from_utf8(out).ok()
}

/// The last lines that the test and its app wrote.
fn log(folder: &Path) -> String {
    let bytes = std::fs::read(folder.join("output.log")).unwrap_or_default();
    let end = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(LOG_BYTES)..]).into_owned();
    let lines: Vec<&str> = end.lines().collect();
    lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
}

/// How long before the page the test ran, to notice an old one.
fn age(started: u64) -> String {
    let minutes = report::now().saturating_sub(u128::from(started)) / 60_000;
    match minutes {
        0..120 => format!("{minutes} min ago"),
        120..2880 => format!("{} hours ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

/// One run: what it was, its pictures, its steps and the end of its log.
fn body(page: &mut String, test: &Test) {
    let result = &test.result;
    let mut facts = vec![format!("{:.1} s", result["seconds"].as_f64().unwrap_or(0.0))];
    facts.extend(result["started"].as_u64().map(age));
    facts.extend(
        result["commit"]
            .as_str()
            .map(|commit| format!("commit {}", &commit[..commit.len().min(12)])),
    );
    facts.splice(0..0, Some(text(&test.reason())).filter(|why| !why.is_empty()));
    let program: Vec<&str> = result["program"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let _ = write!(
        page,
        "<p>{}</p><p><code>{}</code></p>",
        facts.join(" · "),
        text(&program.join(" "))
    );
    for picture in result["pictures"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        // Only a file of the report itself.
        let inside = Path::new(picture).file_name().is_some_and(|name| name == picture);
        let data = inside
            .then(|| std::fs::read(test.folder.join(picture)).ok())
            .flatten();
        match data.and_then(|data| base64(&data)) {
            Some(data) => {
                let _ = write!(
                    page,
                    "<img alt=\"{}\" src=\"data:image/png;base64,{data}\">",
                    text(picture)
                );
            }
            None => {
                let _ = write!(page, "<p>The picture {} is gone.</p>", text(picture));
            }
        }
    }
    let steps = result["steps"].as_array().map_or(&[][..], Vec::as_slice);
    if !steps.is_empty() {
        page.push_str("<table>");
        for step in steps {
            let exit = step["exit"].as_u64().unwrap_or(0);
            let _ = write!(
                page,
                "<tr><td><code>{}</code></td><td>{}</td><td>{} ms</td><td>{}</td></tr>",
                text(step["command"].as_str().unwrap_or("")),
                if exit == 0 {
                    "ok".to_owned()
                } else {
                    format!("exit {exit}")
                },
                step["took_ms"].as_u64().unwrap_or(0),
                text(step["why"].as_str().unwrap_or("")),
            );
        }
        page.push_str("</table>");
    }
    let log = log(&test.folder);
    if !log.is_empty() {
        let open = if test.kind() == "PASS" { "" } else { " open" };
        let _ = write!(
            page,
            "<details{open}><summary>output</summary><pre>{}</pre></details>",
            text(&log)
        );
    }
}

fn section(page: &mut String, test: &Test, number: usize) {
    let kind = test.kind();
    let _ = write!(
        page,
        "<section class=\"test {kind}\" id=\"t{number}\"><h2><b>{}</b>{}</h2>",
        text(test.outcome()),
        text(&test.name())
    );
    if test.runs.is_empty() {
        body(page, test);
    } else {
        let _ = write!(page, "<p>{}</p>", text(&test.reason()));
        for run in &test.runs {
            let open = if run.kind() == "PASS" { "" } else { " open" };
            let _ = write!(
                page,
                "<details{open}><summary>{}: {}</summary>",
                text(&run.name()),
                text(run.outcome())
            );
            body(page, run);
            page.push_str("</details>");
        }
    }
    page.push_str("</section>");
}

pub fn run(folders: &[String], save: &str) -> Result<(), Stop> {
    let mut tests = folders
        .iter()
        .map(|folder| {
            let folder = std::path::absolute(folder).map_err(|error| format!("{folder}: {error}"))?;
            Test::read(&folder)
        })
        .collect::<Result<Vec<_>, _>>()?;
    tests.sort_by_key(Test::rank);
    let count = |rank: u8| tests.iter().filter(|test| test.rank() == rank).count();
    let mut page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" \
         content=\"width=device-width\"><title>ferb report</title><style>{STYLE}</style>\
         <body><h1>{} failed, {} not counted, {} passed</h1><ul>",
        count(0),
        count(1),
        count(2)
    );
    for (number, test) in tests.iter().enumerate() {
        let _ = write!(
            page,
            "<li class=\"{}\"><b>{}</b><a href=\"#t{number}\">{}</a> {}</li>",
            test.kind(),
            text(test.outcome()),
            text(&test.name()),
            text(&test.reason())
        );
    }
    page.push_str("</ul>");
    for (number, test) in tests.iter().enumerate() {
        section(&mut page, test, number);
    }
    std::fs::write(save, page).map_err(|error| Stop::not_counted(format!("cannot write {save}: {error}")))?;
    Ok(())
}
