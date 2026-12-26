//! `ferb diff`: whether two pictures differ, where, and a picture of only that part, so that whoever looks does not
//! have to search two whole windows.

use crate::Stop;
use crate::shot::Picture;

/// Around the part that changed, so that one can see where it is.
const AROUND: u32 = 4;
/// Between the old and the new part, in a colour that no window is likely to end with.
const BETWEEN: u32 = 4;
const LINE: [u8; 4] = [255, 0, 255, 255];

/// The part of the pictures where they differ.
struct Change {
    pixels: u64,
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
    /// In the colour that changed the most.
    most: u8,
}

fn change(before: &Picture, after: &Picture) -> Option<Change> {
    let mut change: Option<Change> = None;
    let pairs = before
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.pixels.as_chunks::<4>().0);
    for (at, (old, new)) in pairs.enumerate() {
        if old == new {
            continue;
        }
        let at = at as u32;
        let (x, y) = (at % before.width, at / before.width);
        let most = old
            .iter()
            .zip(new)
            .map(|(old, new)| old.abs_diff(*new))
            .max()
            .unwrap_or(0);
        let found = change.get_or_insert(Change {
            pixels: 0,
            left: x,
            top: y,
            right: x,
            bottom: y,
            most,
        });
        found.pixels += 1;
        found.left = found.left.min(x);
        found.right = found.right.max(x);
        found.bottom = y;
        found.most = found.most.max(most);
    }
    change
}

/// The changed part of the old picture, a line, and the same part of the new one.
fn cut(before: &Picture, after: &Picture, change: &Change) -> Picture {
    let left = change.left.saturating_sub(AROUND);
    let top = change.top.saturating_sub(AROUND);
    let width = (change.right + AROUND + 1).min(before.width) - left;
    let height = (change.bottom + AROUND + 1).min(before.height) - top;
    let mut pixels = Vec::new();
    for y in top..top + height {
        let row = |picture: &Picture| {
            let from = (y as usize * picture.width as usize + left as usize) * 4;
            picture.pixels[from..from + width as usize * 4].to_vec()
        };
        pixels.extend(row(before));
        pixels.extend(LINE.repeat(BETWEEN as usize));
        pixels.extend(row(after));
    }
    Picture {
        width: 2 * width + BETWEEN,
        height,
        pixels,
    }
}

pub fn run(before: &str, after: &str, save: Option<&str>) -> Result<(), Stop> {
    let read = |file: &str| {
        Picture::open(file)
            .map_err(|error| Stop::not_counted(format!("cannot read {file}: {}", error.message())))
    };
    let (old, new) = (read(before)?, read(after)?);
    if (old.width, old.height) != (new.width, new.height) {
        let why = format!(
            "not the same size: {}x{} and {}x{}",
            old.width, old.height, new.width, new.height
        );
        return Err(Stop::failed(why));
    }
    let Some(change) = change(&old, &new) else {
        println!("the same");
        return Ok(());
    };
    if let Some(file) = save {
        cut(&old, &new, &change)
            .save(file)
            .map_err(|error| Stop::not_counted(format!("cannot write {file}: {}", error.message())))?;
    }
    let Change {
        pixels,
        left,
        top,
        right,
        bottom,
        most,
    } = change;
    Err(Stop::failed(format!(
        "{pixels} pixels differ, from {left},{top} to {right},{bottom}, by up to {most} of 255"
    )))
}
