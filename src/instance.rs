//! One copy per user session. Two would write over each other's settings, so a
//! second one passes its wish to the first and ends.

use std::{ptr, thread};

use async_channel::Sender;
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForMultipleObjects},
    UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
};

use crate::files;

/// What a second copy asks of the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Show,
    /// Start the selected preset; `--start`.
    Start,
}

const WISHES: [Wish; 2] = [Wish::Show, Wish::Start];

fn named(what: &str) -> Vec<u16> {
    // A test run beside the real app is its own first copy.
    let test = if files::is_test_run() { ".Test" } else { "" };
    format!(r"Local\ModelLauncher{test}.{what}")
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

/// Opens the event, or creates it. Each resets by itself once it is seen.
fn event(wish: Wish) -> HANDLE {
    let name = named(&format!("{wish:?}"));
    // SAFETY: a NUL-terminated name and default security.
    unsafe { CreateEventW(ptr::null(), 0, 0, name.as_ptr()) }
}

/// Whether this is the first copy. It stays so until the process ends.
pub fn claim() -> bool {
    let name = named("Instance");
    // SAFETY: a NUL-terminated name. The handle is kept open on purpose, so
    // the mutex lives as long as the process.
    unsafe {
        let mutex = CreateMutexW(ptr::null(), 0, name.as_ptr());
        !mutex.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// Pass `wish` to the first copy.
pub fn ask_first(wish: Wish) {
    // SAFETY: plain calls; a null event is only refused. The first copy may
    // then take the foreground, which only this one has.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
        SetEvent(event(wish));
    }
}

/// Send on every wish of a later copy.
pub fn listen(wishes: Sender<Wish>) {
    // As numbers, since handles are pointers and do not cross threads.
    let events = WISHES.map(|wish| event(wish) as isize);
    thread::spawn(move || {
        let events = events.map(|event| event as HANDLE);
        loop {
            // SAFETY: the events stay open for the life of the process.
            let hit = unsafe {
                WaitForMultipleObjects(events.len() as u32, events.as_ptr(), 0, INFINITE)
            };
            let Some(wish) = WISHES.get(hit.wrapping_sub(WAIT_OBJECT_0) as usize) else {
                return;
            };
            if wishes.send_blocking(*wish).is_err() {
                return;
            }
        }
    });
}
