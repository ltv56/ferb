//! `ferb page`: the reports of several tests on one page, for someone to look through once.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TOOL: &str = env!("CARGO_BIN_EXE_ferb");

fn example(name: &str) -> String {
    let path = PathBuf::from(TOOL)
        .with_file_name("examples")
        .join(format!("{name}.exe"));
    path.to_str().unwrap().to_owned()
}

fn temporary(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("ferb-page-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&path);
    path
}

fn report(folder: &Path, options: &[&str], program: &[&str]) {
    let mut run = Command::new(TOOL);
    run.env_remove("FERB_POINTER")
        .args(["run", "--timeout", "60", "--report"])
        .arg(folder);
    run.args(options).arg("--").args(program).output().unwrap();
    assert!(folder.join("result.json").is_file());
}

fn page(folders: &[&Path], file: &Path) -> Output {
    let mut command = Command::new(TOOL);
    command
        .arg("page")
        .args(folders)
        .arg("--save")
        .arg(file)
        .output()
        .unwrap()
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn at(page: &str, what: &str) -> usize {
    page.find(what)
        .unwrap_or_else(|| panic!("{what:?} is not on the page"))
}

/// The line of the list at the top that has this outcome.
fn line<'a>(page: &'a str, outcome: &str) -> &'a str {
    let line = &page[at(page, &format!("<li class=\"{outcome}\">"))..];
    &line[..at(line, "</li>")]
}

#[test]
fn what_failed_comes_first_with_its_pictures_and_steps() {
    let (passed, failed) = (temporary("passed"), temporary("failed"));
    // What an app writes is shown as text, whatever it says.
    report(
        &passed,
        &[],
        &[&example("app"), "say", "<script>alert(1)</script>"],
    );
    let script = [
        "script",
        "wait|window|ferb-pad",
        "shot|nothing by this name|x.png",
    ];
    report(&failed, &[], &[&example("pad"), script[0], script[1], script[2]]);
    let file = temporary("page.html");
    let output = page(&[&passed, &failed], &file);
    assert!(output.status.success(), "{}", told(&output));
    let page = std::fs::read_to_string(&file).unwrap();
    assert!(page.starts_with("<!doctype html>"), "{}", &page[..100]);
    at(&page, "1 failed, 0 not counted, 1 passed");
    let (fail, pass) = (at(&page, "class=\"test FAIL\""), at(&page, "class=\"test PASS\""));
    assert!(fail < pass);
    at(&page, "data:image/png;base64,iVBOR");
    at(&page, "shot nothing by this name x.png");
    at(&page, "there is no window");
    at(&page, "&lt;script&gt;alert(1)&lt;/script&gt;");
    assert!(!page.contains("<script"));
    // The reason is in the list at the top, before anything is opened.
    assert!(
        line(&page, "FAIL").contains("there is no window"),
        "{}",
        line(&page, "FAIL")
    );
    std::fs::remove_dir_all(passed).unwrap();
    std::fs::remove_dir_all(failed).unwrap();
    std::fs::remove_file(file).unwrap();
}

#[test]
fn a_repeated_test_shows_how_often_and_each_time() {
    let folder = temporary("repeated");
    report(
        &folder,
        &["--repeat", "2"],
        &[&example("app"), "say", "again and again"],
    );
    let file = temporary("repeated.html");
    let output = page(&[&folder], &file);
    assert!(output.status.success(), "{}", told(&output));
    let page = std::fs::read_to_string(&file).unwrap();
    assert!(
        line(&page, "PASS").contains("2 of 2 passed"),
        "{}",
        line(&page, "PASS")
    );
    assert!(page.matches("again and again").count() >= 2, "{page}");
    std::fs::remove_dir_all(folder).unwrap();
    std::fs::remove_file(file).unwrap();
}

#[test]
fn a_folder_with_no_report_is_not_left_out_in_silence() {
    let empty = temporary("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let file = temporary("empty.html");
    let output = page(&[&empty], &file);
    assert_eq!(output.status.code(), Some(77), "{}", told(&output));
    assert!(
        told(&output).contains("no report") && !file.exists(),
        "{}",
        told(&output)
    );
    std::fs::remove_dir_all(empty).unwrap();
}
