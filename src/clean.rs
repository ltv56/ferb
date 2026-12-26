//! `ferb clean`: lists what builds and tests leave behind, and removes what it is told to by name. It never follows a
//! link, so nothing outside a folder goes with it.

use std::io::Read;
use std::os::windows::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use crate::{Stop, queue};

/// The first line of the file that marks a folder as a cache, which can be made again.
/// <https://bford.info/cachedir/>
const CACHE_TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55";
const GIT_TIME: Duration = Duration::from_secs(600);
const BUILD_WAIT: Duration = Duration::from_secs(3600);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    CargoBuild,
    Cache,
    NodeModules,
    BrowserProfile,
    Worktree,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::CargoBuild => "cargo build",
            Self::Cache => "cache",
            Self::NodeModules => "node_modules",
            Self::BrowserProfile => "browser profile",
            Self::Worktree => "git worktree",
        }
    }
}

/// What this folder is, if it is something that `clean` knows to be safe to lose. A link is none of these.
fn kind(folder: &Path) -> Option<Kind> {
    let found = folder.symlink_metadata().ok()?;
    if !found.is_dir() || found.file_type().is_symlink() {
        return None;
    }
    if let Ok(tag) = std::fs::read_to_string(folder.join("CACHEDIR.TAG"))
        && tag.starts_with(CACHE_TAG)
    {
        return Some(if tag.contains("cargo") {
            Kind::CargoBuild
        } else {
            Kind::Cache
        });
    }
    let named = |name: &str| {
        folder
            .file_name()
            .is_some_and(|own| own.eq_ignore_ascii_case(name))
    };
    if named("node_modules") && folder.parent()?.join("package.json").is_file() {
        return Some(Kind::NodeModules);
    }
    // Only in the temp folder: elsewhere it may well be the profile that someone browses with.
    let profile = ["Local State", r"EBWebView\Local State"]
        .iter()
        .any(|file| folder.join(file).is_file());
    if profile && in_temp(folder) {
        return Some(Kind::BrowserProfile);
    }
    // A linked worktree has a file in the place of the .git folder.
    let git = std::fs::read_to_string(folder.join(".git")).ok()?;
    (git.starts_with("gitdir:") && git.replace('\\', "/").contains("/worktrees/")).then_some(Kind::Worktree)
}

fn in_temp(folder: &Path) -> bool {
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    match (real(folder), real(&std::env::temp_dir())) {
        (Some(folder), Some(temp)) => folder != temp && folder.starts_with(temp),
        _ => false,
    }
}

fn find(folder: &Path, found: &mut Vec<(PathBuf, Kind)>) {
    if let Some(kind) = kind(folder) {
        found.push((folder.to_owned(), kind));
        return;
    }
    // A folder that cannot be read holds nothing that we could list.
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let real = entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink());
        if real && entry.file_name() != ".git" {
            find(&entry.path(), found);
        }
    }
}

/// The bytes in a folder, and when something in it was last written.
fn measure(folder: &Path, size: &mut u64, newest: &mut SystemTime) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let (Ok(kind), Ok(about)) = (entry.file_type(), entry.metadata()) else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        *newest = (*newest).max(about.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        if kind.is_dir() {
            measure(&entry.path(), size, newest);
        } else {
            *size += about.len();
        }
    }
}

fn told(bytes: u64) -> String {
    let (unit, one) = match bytes {
        0..0x10_0000 => ("KB", 1 << 10),
        0x10_0000..0x4000_0000 => ("MB", 1 << 20),
        _ => ("GB", 1 << 30),
    };
    format!("{:.1} {unit}", bytes as f64 / f64::from(one))
}

/// Lists what is under these folders, the largest first. With `older`, only what was last written that many days ago.
pub fn list(folders: &[String], older: u64) -> Result<(), Stop> {
    let mut found = Vec::new();
    for folder in folders {
        let folder = std::path::absolute(folder).map_err(|error| format!("{folder}: {error}"))?;
        if !folder.is_dir() {
            return Err(format!("there is no folder {}", folder.display()).into());
        }
        find(&folder, &mut found);
    }
    let mut measured: Vec<_> = found
        .into_iter()
        .filter_map(|(folder, kind)| {
            let (mut size, mut newest) = (0, SystemTime::UNIX_EPOCH);
            measure(&folder, &mut size, &mut newest);
            let days = newest.elapsed().map_or(0, |since| since.as_secs() / 86400);
            (days >= older).then_some((size, days, kind, folder))
        })
        .collect();
    measured.sort_by_key(|found| std::cmp::Reverse(found.0));
    for (size, days, kind, folder) in &measured {
        println!(
            "{:>9}  {days:>3} days  {:<15}  {}",
            told(*size),
            kind.name(),
            folder.display()
        );
    }
    let total = measured.iter().map(|found| found.0).sum();
    println!(
        "{} in {} folders. Nothing is removed until you name it with --delete.",
        told(total),
        measured.len()
    );
    Ok(())
}

/// Removes each of these, if `list` would show it. One that cannot go does not stop the rest.
pub fn delete(folders: &[String]) -> Result<(), Stop> {
    // Not while a build may be writing into one of them.
    let _turn = queue::turn(BUILD_WAIT)?;
    let mut kept = 0;
    for folder in folders {
        match remove(folder) {
            Ok(size) => println!("removed {folder} ({})", told(size)),
            Err(why) => {
                eprintln!("not removed: {folder}: {why}");
                kept += 1;
            }
        }
    }
    if kept > 0 {
        return Err(Stop::failed(format!("{kept} of {} not removed", folders.len())));
    }
    Ok(())
}

fn remove(folder: &str) -> Result<u64, String> {
    let folder = std::path::absolute(folder).map_err(|error| error.to_string())?;
    let kind = kind(&folder).ok_or("it is not something that `ferb clean` lists")?;
    let (mut size, mut newest) = (0, SystemTime::UNIX_EPOCH);
    measure(&folder, &mut size, &mut newest);
    if kind == Kind::Worktree {
        remove_worktree(&folder)?;
    } else {
        remove_keeping_last(&folder, marker(&folder, kind)).map_err(|error| error.to_string())?;
    }
    Ok(size)
}

/// The names that lead from the folder to the file by which we know what it is, if that file is in it.
fn marker(folder: &Path, kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::CargoBuild | Kind::Cache => &["CACHEDIR.TAG"],
        Kind::BrowserProfile if folder.join("Local State").is_file() => &["Local State"],
        Kind::BrowserProfile => &["EBWebView", "Local State"],
        Kind::NodeModules | Kind::Worktree => &[],
    }
}

/// Removes a folder, its marker last: if something in it is in use, what is left is still listed, and can be removed
/// later.
fn remove_keeping_last(folder: &Path, marker: &[&str]) -> std::io::Result<()> {
    let [name, deeper @ ..] = marker else {
        return std::fs::remove_dir_all(folder);
    };
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name().eq_ignore_ascii_case(name) {
            continue;
        }
        // For a link this removes the link, not what it leads to.
        let kind = entry.file_type()?;
        if kind.is_dir() || kind.is_symlink_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    let next = folder.join(name);
    if deeper.is_empty() {
        std::fs::remove_file(next)?;
    } else {
        remove_keeping_last(&next, deeper)?;
    }
    std::fs::remove_dir(folder)
}

/// Removes a worktree of which git keeps everything: its commits stay in the repository.
fn remove_worktree(folder: &Path) -> Result<(), String> {
    let status = git(folder, &["status", "--porcelain", "--ignored", "-z"])?;
    for entry in status.split_terminator('\0') {
        let rebuilt = entry.strip_prefix("!! ").is_some_and(|path| {
            let kind = kind(&folder.join(path.trim_end_matches('/').replace('/', "\\")));
            matches!(kind, Some(Kind::CargoBuild | Kind::Cache | Kind::NodeModules))
        });
        if !rebuilt {
            return Err(format!("it holds `{entry}`, which git does not keep"));
        }
    }
    if git(folder, &["symbolic-ref", "-q", "HEAD"]).is_err()
        && git(folder, &["branch", "--all", "--contains", "HEAD", "--format=x"])?
            .trim()
            .is_empty()
    {
        return Err("it has commits that no branch holds".to_owned());
    }
    let repository = git(
        folder,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    let repository = PathBuf::from(repository.trim());
    let text = folder.to_str().ok_or("its name is not text")?;
    git(&repository, &["worktree", "remove", text]).map(drop)
}

/// Runs git in this folder, and gives what it said.
fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    let mut git = Command::new("git");
    git.current_dir(folder)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // As a hook sets them, they would point git at another repository than the one of this folder.
    for variable in ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE"] {
        git.env_remove(variable);
    }
    let mut git = git.spawn().map_err(|error| format!("cannot run git: {error}"))?;
    let read = |mut from: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut said = String::new();
            let _ = from.read_to_string(&mut said);
            said
        })
    };
    let said = git.stdout.take().map(|pipe| read(Box::new(pipe)));
    let complaint = git.stderr.take().map(|pipe| read(Box::new(pipe)));
    let end = Instant::now() + GIT_TIME;
    let status = loop {
        if let Some(status) = git.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if Instant::now() > end {
            let _ = git.kill();
            return Err("git did not answer".to_owned());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let [said, complaint] =
        [said, complaint].map(|read| read.and_then(|read| read.join().ok()).unwrap_or_default());
    if !status.success() {
        return Err(format!("git {}: {}", args[0], complaint.trim()));
    }
    Ok(said)
}
