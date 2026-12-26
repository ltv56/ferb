//! `ferb find`: the place of a button or a box by its name, asked through UI Automation, as a screen reader asks.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationTreeWalker, TreeScope_Descendants,
    UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId, UIA_IsOffscreenPropertyId,
    UIA_NamePropertyId, UIA_TextControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{GA_PARENT, GetAncestor, GetDesktopWindow};
use windows::core::Result;

use crate::{Stop, inside};

/// For one question to the app. Without a limit, an app that hangs holds the test.
const ANSWER_MS: u32 = 10_000;
/// How many names to give when the one asked for is not there, and how much of each: a box that holds a document can
/// be named by all of it.
const NAMES: usize = 40;
const NAME: usize = 60;

/// Whether a click there can reach this. What is shown is cut off at the edge of everything around it that scrolls or
/// holds it, and neither Windows nor every app counts what is cut off so as off the screen.
unsafe fn in_reach(
    walker: &IUIAutomationTreeWalker,
    element: &IUIAutomationElement,
    (x, y): (i32, i32),
) -> Result<bool> {
    unsafe {
        let desktop = GetDesktopWindow();
        let mut around = element.clone();
        loop {
            let area = around.CurrentBoundingRectangle()?;
            // Some of what holds others has no place of its own.
            let placed = area.right > area.left && area.bottom > area.top;
            if placed && !((area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)) {
                return Ok(false);
            }
            // Up to the window that is in no other: a menu or a list that drops down may hang out of the app.
            let window = around.CurrentNativeWindowHandle()?;
            if !window.is_invalid() && GetAncestor(window, GA_PARENT) == desktop {
                return Ok(true);
            }
            around = walker.GetParentElement(&around)?;
        }
    }
}

#[derive(Default)]
struct Seen {
    /// Where each thing of the name asked for is.
    places: Vec<(i32, i32)>,
    /// How many of that name there are that no click can reach.
    cut_off: usize,
    /// What else there is, to tell when there is none.
    names: Vec<String>,
}

/// What is shown in this window.
fn look(window: &str, name: &str) -> Result<Option<Seen>> {
    let Some(window) = inside::window(window) else {
        return Ok(None);
    };
    unsafe {
        // It may have been done already, which is as good.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        automation.SetConnectionTimeout(ANSWER_MS)?;
        automation.SetTransactionTimeout(ANSWER_MS)?;
        // All that is needed of each is fetched in one go, as each question crosses to the app.
        let wanted = automation.CreateCacheRequest()?;
        wanted.AddProperty(UIA_NamePropertyId)?;
        wanted.AddProperty(UIA_BoundingRectanglePropertyId)?;
        wanted.AddProperty(UIA_IsOffscreenPropertyId)?;
        wanted.AddProperty(UIA_ControlTypePropertyId)?;
        let all = automation.ElementFromHandle(window)?.FindAllBuildCache(
            TreeScope_Descendants,
            &automation.CreateTrueCondition()?,
            &wanted,
        )?;
        let walker = automation.RawViewWalker()?;
        let mut seen = Seen::default();
        for at in 0..all.Length()? {
            let element = all.GetElement(at)?;
            let has = String::from_utf16_lossy(&element.CachedName()?);
            let place = element.CachedBoundingRectangle()?;
            // What is scrolled away in an app that draws itself is only known to the app, which says so here.
            let on_screen = !element.CachedIsOffscreen()?.as_bool();
            if has.is_empty() || !on_screen || place.right <= place.left || place.bottom <= place.top {
                continue;
            }
            let middle = (
                i32::midpoint(place.left, place.right),
                i32::midpoint(place.top, place.bottom),
            );
            if has != name {
                seen.names.push(has);
                continue;
            }
            // What is written on a button or the like is told a second time, as a text inside it.
            if element.CachedControlType()? == UIA_TextControlTypeId
                && walker.GetParentElement(&element)?.CurrentName()? == has.as_str()
            {
                continue;
            }
            if in_reach(&walker, &element, middle)? {
                seen.places.push(middle);
            } else {
                seen.cut_off += 1;
            }
        }
        Ok(Some(seen))
    }
}

/// Prints `x y` for each thing of this name, once there is one.
pub fn run(window: &str, name: &str, time: Duration) -> std::result::Result<(), Stop> {
    inside::run_pointer()?;
    let by = Instant::now() + time;
    loop {
        let seen = look(window, name).map_err(|error| {
            Stop::not_counted(format!("cannot read what is in {window:?}: {}", error.message()))
        })?;
        let places = seen.as_ref().map_or(&[][..], |seen| &seen.places);
        if !places.is_empty() {
            for (x, y) in places {
                println!("{x} {y}");
            }
            if places.len() > 1 {
                eprintln!("{} things are named {name:?}, each on a line", places.len());
            }
            return Ok(());
        }
        if Instant::now() >= by {
            let Some(seen) = seen else {
                return Err(Stop::failed(format!("there is no window {window:?}")));
            };
            if seen.cut_off > 0 {
                return Err(Stop::failed(format!(
                    "{name:?} is in {window:?} but cut off where it is: scroll to it or make the window larger"
                )));
            }
            let names: Vec<String> = seen
                .names
                .iter()
                .take(NAMES)
                .map(|name| format!("{:?}", name.chars().take(NAME).collect::<String>()))
                .collect();
            let has = if names.is_empty() {
                "nothing else in it has a name".to_owned()
            } else {
                format!("it has {}", names.join(", "))
            };
            return Err(Stop::failed(format!(
                "nothing shown in {window:?} is named {name:?}: {has}"
            )));
        }
        sleep(Duration::from_millis(50));
    }
}
