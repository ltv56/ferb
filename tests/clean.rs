//! `ferb clean`: finds what builds and tests leave behind. It removes only what it is told to by name, and only what
//! it can tell is safe to lose.
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TOOL: &str = env!("CARGO_BIN_EXE_ferb");
const TAG: &str =
    "Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag created by cargo.\n";

/// A folder of its own for one test, gone when the test passes.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("ferb-clean-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("temp")).unwrap();
        Self(root)
    }

    fn file(&self, path: &str, content: &str) -> PathBuf {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path.replace('/', "\\"))
    }

    fn git(&self, folder: &str, args: &[&str]) {
        let who = [
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "core.autocrlf=false",
        ];
        let done = Command::new("git")
            .current_dir(self.at(folder))
            .args(who)
            .args(args)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
    }

    /// The temp folder that `ferb` sees is inside the fixture, so that a test can put things outside it.
    fn clean(&self, args: &[&Path]) -> Output {
        let mut command = Command::new(TOOL);
        command
            .env("TMP", self.0.join("temp"))
            .env("TEMP", self.0.join("temp"));
        command.env("FERB_QUEUE", format!("ferb-test-clean-{}", std::process::id()));
        command.arg("clean").args(args).output().unwrap()
    }

    fn list(&self) -> String {
        let output = self.clean(&[&self.0]);
        assert!(output.status.success(), "{}", told(&output));
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn delete(&self, path: &str) -> Output {
        self.clean(&[Path::new("--delete"), &self.at(path)])
    }
}

fn told(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn lists(said: &str, kind: &str, path: &Path) -> bool {
    let path = path.to_str().unwrap();
    said.lines()
        .any(|line| line.contains(kind) && line.ends_with(path))
}

fn link(from: &Path, to: &Path) {
    let done = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(from)
        .arg(to)
        .output()
        .unwrap();
    assert!(done.status.success(), "{}", told(&done));
}

#[test]
fn what_builds_and_tests_leave_is_listed_and_nothing_else() {
    let fixture = Fixture::new("list");
    fixture.file("app/target/CACHEDIR.TAG", TAG);
    fixture.file("app/target/big", &"x".repeat(3 << 20));
    fixture.file("web/package.json", "{}");
    fixture.file("web/node_modules/a/index.js", "a");
    fixture.file("temp/profile-1/Local State", "{}");
    // Look-alikes: a folder only named so, and a real profile, which is never in the temp folder.
    fixture.file("docs/target/notes.md", "keep");
    fixture.file("other/node_modules/a", "keep");
    fixture.file("browser/User Data/Local State", "{}");
    let said = fixture.list();
    assert!(lists(&said, "cargo build", &fixture.at("app/target")), "{said}");
    assert!(
        lists(&said, "node_modules", &fixture.at("web/node_modules")),
        "{said}"
    );
    assert!(
        lists(&said, "browser profile", &fixture.at("temp/profile-1")),
        "{said}"
    );
    assert!(
        said.lines()
            .any(|line| line.contains("3.0 MB") && line.contains("0 days")),
        "{said}"
    );
    for other in ["docs", "other", "User Data"] {
        assert!(!said.contains(other), "{said}");
    }
    assert!(fixture.at("app/target/big").exists());
    std::fs::remove_dir_all(&fixture.0).unwrap();
}

#[test]
fn only_what_is_named_and_listed_is_removed() {
    let fixture = Fixture::new("delete");
    fixture.file("app/target/CACHEDIR.TAG", TAG);
    fixture.file("app/src/main.rs", "keep");
    fixture.file("web/package.json", "{}");
    fixture.file("web/node_modules/a", "a");
    let refused = fixture.delete("app/src");
    assert_eq!(refused.status.code(), Some(1), "{}", told(&refused));
    assert!(fixture.at("app/src/main.rs").exists(), "{}", told(&refused));
    let done = fixture.delete("app/target");
    assert!(done.status.success(), "{}", told(&done));
    assert!(!fixture.at("app/target").exists());
    assert!(fixture.at("web/node_modules/a").exists());
    std::fs::remove_dir_all(&fixture.0).unwrap();
}

#[test]
fn links_are_not_followed() {
    let fixture = Fixture::new("link");
    fixture.file("precious/data", "keep");
    fixture.file("app/target/CACHEDIR.TAG", TAG);
    link(&fixture.at("app/target/shortcut"), &fixture.at("precious"));
    // A link that looks like a build folder, to one that is tagged.
    fixture.file("elsewhere/CACHEDIR.TAG", TAG);
    std::fs::create_dir_all(fixture.at("linked")).unwrap();
    link(&fixture.at("linked/target"), &fixture.at("elsewhere"));
    assert!(!fixture.list().contains("linked"));
    assert_eq!(fixture.delete("linked/target").status.code(), Some(1));
    assert!(fixture.at("elsewhere/CACHEDIR.TAG").exists());
    let done = fixture.delete("app/target");
    assert!(done.status.success(), "{}", told(&done));
    assert!(!fixture.at("app/target").exists() && fixture.at("precious/data").exists());
    std::fs::remove_dir(fixture.at("linked/target")).unwrap();
    std::fs::remove_dir_all(&fixture.0).unwrap();
}

#[test]
fn what_could_not_be_removed_in_one_go_can_be_removed_later() {
    let fixture = Fixture::new("held");
    fixture.file("app/target/CACHEDIR.TAG", TAG);
    fixture.file("temp/profile/EBWebView/Local State", "{}");
    for folder in ["app/target", "temp/profile"] {
        let readonly = fixture.file(&format!("{folder}/read-only"), "x");
        let mut permissions = readonly.metadata().unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&readonly, permissions).unwrap();
        // Shared with nobody, as a running program may hold its files.
        let held = fixture.file(&format!("{folder}/zz-held"), "x");
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(held)
            .unwrap();
        let refused = fixture.delete(folder);
        assert_eq!(refused.status.code(), Some(1), "{}", told(&refused));
        drop(held);
        let done = fixture.delete(folder);
        assert!(done.status.success(), "{folder}: {}", told(&done));
        assert!(!fixture.at(folder).exists());
    }
    std::fs::remove_dir_all(&fixture.0).unwrap();
}

#[test]
fn a_worktree_is_removed_only_when_nothing_would_be_lost() {
    let fixture = Fixture::new("worktree");
    fixture.file("repo/.gitignore", ".env\ntarget/\n");
    fixture.git("repo", &["init", "-q"]);
    fixture.git("repo", &["add", "."]);
    fixture.git("repo", &["commit", "-qm", "first"]);
    fixture.git("repo", &["worktree", "add", "-q", "../side", "-b", "side"]);
    let said = fixture.list();
    assert!(lists(&said, "git worktree", &fixture.at("side")), "{said}");
    assert!(!lists(&said, "git worktree", &fixture.at("repo")), "{said}");
    // Each of these is kept nowhere else.
    for name in ["side/new.txt", "side/.env"] {
        let only = fixture.file(name, "keep");
        let refused = fixture.delete("side");
        assert_eq!(refused.status.code(), Some(1), "{name}: {}", told(&refused));
        assert!(only.exists(), "{name}: {}", told(&refused));
        std::fs::remove_file(only).unwrap();
    }
    // As from a git hook, which points git at its own repository.
    let only = fixture.file("side/new.txt", "keep");
    let mut command = Command::new(TOOL);
    command
        .env("GIT_DIR", fixture.at("repo/.git"))
        .env("GIT_WORK_TREE", fixture.at("repo"));
    command
        .env("FERB_QUEUE", "ferb-test-hook")
        .args(["clean", "--delete"])
        .arg(fixture.at("side"));
    let refused = command.output().unwrap();
    assert!(told(&refused).contains("new.txt"), "{}", told(&refused));
    assert!(only.exists());
    std::fs::remove_file(only).unwrap();
    // What a build wrote may go with it.
    fixture.file("side/target/CACHEDIR.TAG", TAG);
    let done = fixture.delete("side");
    assert!(done.status.success(), "{}", told(&done));
    assert!(!fixture.at("side").exists());
    fixture.git("repo", &["rev-parse", "side"]);
    std::fs::remove_dir_all(&fixture.0).unwrap();
}
