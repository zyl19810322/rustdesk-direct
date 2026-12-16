//! Controlled-side system speaker mute, tied to whether a desktop-control
//! session is currently active on this machine.
//!
//! Rather than keeping a private session counter, this module is driven by the
//! already-existing `AUTHED_CONNS` remote-control count -- the same state the
//! keep-awake feature uses. `check_wake_lock()` calls `sync_mute_state()` with
//! that count on both connection open and close, so there is a single source
//! of truth: one or more control sessions -> muted, none -> restored.
//!
//! A small AtomicBool remembers the state actually applied to the OS so that
//! repeated syncs never re-issue the OS command (important on Windows, where
//! the command is a toggle). No new dependencies.

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether we have currently applied the muted state to the OS.
static MUTED: AtomicBool = AtomicBool::new(false);

/// Sync the OS output mute state to `should_mute`. Cheap no-op if unchanged.
pub fn sync_mute_state(should_mute: bool) {
    if MUTED.load(Ordering::SeqCst) == should_mute {
        return;
    }
    MUTED.store(should_mute, Ordering::SeqCst);
    apply_mute();
}

#[cfg(target_os = "macos")]
fn apply_mute() {
    let script = if MUTED.load(Ordering::SeqCst) {
        "set volume with output muted"
    } else {
        "set volume without output muted"
    };
    if let Err(e) = std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .status()
    {
        hbb_common::log::error!("mute system audio: failed to run osascript: {}", e);
    }
}

#[cfg(target_os = "windows")]
fn apply_mute() {
    // Broadcast WM_APPCOMMAND / APPCOMMAND_VOLUME_MUTE to all top-level windows:
    // the same system-wide mute as pressing the keyboard mute key. This is a
    // toggle; the AtomicBool above guarantees it fires once per state change.
    // Use winapi (already a dependency, loosely-typed) rather than the strict
    // windows crate newtypes, matching the existing SendMessageW call in
    // src/platform/windows.rs -- no subprocess, no PowerShell, no C# compile.
    use winapi::shared::minwindef::LPARAM;
    use winapi::um::winuser::{SendMessageW, APPCOMMAND_VOLUME_MUTE, WM_APPCOMMAND};
    const HWND_BROADCAST: usize = 0xffff;
    // lParam packs the app command in the high word: APPCOMMAND << 16.
    let lparam: LPARAM = (APPCOMMAND_VOLUME_MUTE as LPARAM) << 16;
    unsafe {
        SendMessageW(HWND_BROADCAST as *mut _, WM_APPCOMMAND, 0, lparam);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn apply_mute() {}
