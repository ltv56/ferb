//! `ferb who`: which program holds a port or a file.
use std::net::TcpListener;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::thread::sleep;
use std::time::{Duration, Instant};

fn who(things: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferb"));
    command.arg("who").args(things).output().unwrap()
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Whether there is a line that names this program.
fn names(output: &Output, pid: u32, exe: &str) -> bool {
    let start = format!("pid {pid}  ");
    said(output)
        .lines()
        .any(|line| line.starts_with(&start) && line.to_lowercase().contains(exe))
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ferb-who-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The name that this test itself runs under.
fn test_exe() -> String {
    let exe = std::env::current_exe().unwrap();
    exe.file_name().unwrap().to_str().unwrap().to_lowercase()
}

#[test]
fn the_program_that_listens_on_a_port_is_named() {
    for address in ["127.0.0.1:0", "[::1]:0"] {
        let listener = TcpListener::bind(address).unwrap();
        let port = listener.local_addr().unwrap().port().to_string();
        let output = who(&[&port]);
        assert!(output.status.success(), "{output:?}");
        assert!(
            names(&output, std::process::id(), &test_exe()),
            "{address}: {output:?}"
        );
    }
}

#[test]
fn the_program_that_has_a_file_open_is_named() {
    let folder = folder("open");
    let file = folder.join("held");
    std::fs::write(&file, "x").unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&file)
        .unwrap();
    let output = who(&[file.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    assert!(names(&output, std::process::id(), &test_exe()), "{output:?}");
    drop(held);
    // Open as most programs open a file: others may read and write it too.
    let held = std::fs::File::open(&file).unwrap();
    let output = who(&[file.to_str().unwrap()]);
    assert!(names(&output, std::process::id(), &test_exe()), "{output:?}");
    drop(held);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_program_that_runs_holds_its_exe() {
    let folder = folder("runs");
    let copy = folder.join("held-app.exe");
    let example = PathBuf::from(env!("CARGO_BIN_EXE_ferb")).with_file_name("examples");
    std::fs::copy(example.join("app.exe"), &copy).unwrap();
    let mut app = Command::new(&copy).arg("sleep").spawn().unwrap();
    let output = who(&[copy.to_str().unwrap()]);
    app.kill().unwrap();
    app.wait().unwrap();
    assert!(names(&output, app.id(), "held-app.exe"), "{output:?}");
    // Windows may hold the exe for a moment after its process has ended.
    let by = Instant::now() + Duration::from_secs(10);
    while let Err(error) = std::fs::remove_dir_all(&folder) {
        assert!(Instant::now() < by, "{error}");
        sleep(Duration::from_millis(50));
    }
}

#[test]
fn what_nobody_holds_is_said_to_be_free() {
    let folder = folder("free");
    let file = folder.join("free");
    std::fs::write(&file, "x").unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
        .to_string();
    let output = who(&[&port, file.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(said(&output).matches("nobody").count(), 2, "{output:?}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_is_neither_a_port_nor_a_file_is_not_said_to_be_free() {
    let folder = folder("wrong");
    let missing = folder.join("missing");
    for thing in [missing.to_str().unwrap(), folder.to_str().unwrap(), "70000"] {
        let output = who(&[thing]);
        assert!(
            !output.status.success() && !said(&output).contains("nobody"),
            "{thing}: {output:?}"
        );
    }
    std::fs::remove_dir_all(folder).unwrap();
}
