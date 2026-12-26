//! `ferb diff`: what changed between two pictures, and only that.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TOOL: &str = env!("CARGO_BIN_EXE_ferb");

fn file(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("ferb-diff-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

/// A grey picture as a BMP, with these points in another colour.
fn picture(name: &str, (width, height): (u32, u32), changed: &[(u32, u32)]) -> PathBuf {
    let mut bytes = Vec::from(*b"BM");
    let length = 54 + width * height * 4;
    for number in [length, 0, 54, 40, width, height.wrapping_neg()] {
        bytes.extend(number.to_le_bytes());
    }
    // One plane, 32 bits to a point, not packed.
    bytes.extend([1, 0, 32, 0]);
    bytes.extend([0; 24]);
    for y in 0..height {
        for x in 0..width {
            let grey = if changed.contains(&(x, y)) { 40 } else { 128 };
            bytes.extend([grey, grey, grey, 255]);
        }
    }
    let path = file(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn diff(before: &Path, after: &Path, save: Option<&Path>) -> Output {
    let mut command = Command::new(TOOL);
    command.arg("diff").arg(before).arg(after);
    if let Some(save) = save {
        command.arg("--save").arg(save);
    }
    command.output().unwrap()
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The width and height that a PNG file says it has.
fn png_size(path: &Path) -> (u32, u32) {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[1..4], b"PNG");
    let number = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (number(16), number(20))
}

#[test]
fn the_same_picture_is_the_same() {
    let before = picture("same-a", (40, 30), &[]);
    let after = picture("same-b", (40, 30), &[]);
    let changes = file("same-changes.png");
    let output = diff(&before, &after, Some(&changes));
    assert!(output.status.success(), "{}", said(&output));
    assert!(
        said(&output).contains("the same") && !changes.exists(),
        "{}",
        said(&output)
    );
    std::fs::remove_file(before).unwrap();
    std::fs::remove_file(after).unwrap();
}

#[test]
fn a_change_is_placed_and_cut_out() {
    let before = picture("change-a", (40, 30), &[]);
    let block: Vec<(u32, u32)> = (10..13).flat_map(|x| [(x, 5), (x, 6)]).collect();
    let after = picture("change-b", (40, 30), &block);
    let changes = file("change.png");
    let output = diff(&before, &after, Some(&changes));
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    let said = said(&output);
    assert!(
        said.contains("6 pixels") && said.contains("10,5 to 12,6") && said.contains("by up to 88"),
        "{said}"
    );
    // Both cut out with 4 pixels around, side by side, with a line of 4 between.
    assert_eq!(png_size(&changes), (2 * (3 + 8) + 4, 2 + 8));
    // What was saved can be read again.
    assert!(diff(&changes, &changes, None).status.success());
    for path in [before, after, changes] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn the_rectangle_holds_every_change() {
    // The first one found is at the top, and the one furthest left is below it.
    let before = picture("apart-a", (40, 30), &[]);
    let after = picture("apart-b", (40, 30), &[(10, 5), (3, 8), (20, 7)]);
    let output = diff(&before, &after, None);
    assert!(
        said(&output).contains("3 pixels") && said(&output).contains("3,5 to 20,8"),
        "{}",
        said(&output)
    );
    std::fs::remove_file(before).unwrap();
    std::fs::remove_file(after).unwrap();
}

#[test]
fn a_change_at_the_edge_is_cut_out_as_far_as_the_picture_goes() {
    let before = picture("edge-a", (8, 8), &[]);
    let after = picture("edge-b", (8, 8), &[(7, 0)]);
    let changes = file("edge.png");
    let output = diff(&before, &after, Some(&changes));
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    assert_eq!(png_size(&changes), (2 * 5 + 4, 5));
    for path in [before, after, changes] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn another_size_differs_and_no_picture_is_not_counted() {
    let small = picture("size-a", (10, 10), &[]);
    let large = picture("size-b", (10, 11), &[]);
    let output = diff(&small, &large, None);
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    assert!(
        said(&output).contains("10x10") && said(&output).contains("10x11"),
        "{}",
        said(&output)
    );
    let text = file("text.png");
    std::fs::write(&text, "not a picture").unwrap();
    for wrong in [file("missing.png"), text.clone()] {
        let output = diff(&small, &wrong, None);
        assert_eq!(output.status.code(), Some(77), "{}", said(&output));
    }
    for path in [small, large, text] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn pictures_of_a_window_are_read_back() {
    let pictures = ["a", "b", "c"].map(|name| file(&format!("shot-{name}.png")));
    let shots = pictures
        .each_ref()
        .map(|path| format!("shot|ferb-pad|{}", path.display()));
    let example = PathBuf::from(TOOL).with_file_name("examples").join("pad.exe");
    let mut run = Command::new(TOOL);
    run.env_remove("FERB_POINTER")
        .args(["run", "--timeout", "60", "--"])
        .arg(example);
    run.args(["script", "wait|pixel|ferb-pad|10|10|008000", &shots[0], &shots[1]]);
    run.args([
        "mouse|move|60|60|0",
        "mouse|down",
        "wait|pixel|ferb-pad|10|10|ff0000",
        &shots[2],
    ]);
    let output = run.output().unwrap();
    assert!(output.status.success(), "{}", said(&output));
    let [a, b, c] = &pictures;
    assert!(diff(a, b, None).status.success());
    let output = diff(a, c, None);
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    assert!(said(&output).contains("60000 pixels"), "{}", said(&output));
    pictures
        .iter()
        .for_each(|path| std::fs::remove_file(path).unwrap());
}
