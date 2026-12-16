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
    // APPCOMMAND_VOLUME_MUTE is a toggle. The AtomicBool above guarantees the
    // command is issued exactly once per state change, keeping it in sync with
    // the desired state. PowerShell avoids depending on windows-crate API shapes.
    const PS: &str = concat!(
        "Add-Type -Namespace W -Name N -MemberDefinition ",
        "'[DllImport(\"user32.dll\", SetLastError=true)] public static extern ",
        "IntPtr SendMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);';",
        "[W.N]::SendMessage([IntPtr]0xffff, 0x0319, [IntPtr]::Zero, [IntPtr]0x80000) | Out-Null",
    );
    if let Err(e) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", PS])
        .status()
    {
        hbb_common::log::error!("mute system audio: failed to run powershell: {}", e);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn apply_mute() {}
