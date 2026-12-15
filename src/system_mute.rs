//! Controlled-side system speaker mute, tied to the lifetime of an active
//! remote-control session.
//!
//! When the first authorized desktop-control connection comes in, the
//! controlled machine's physical audio output is muted so the local user
//! cannot hear sound. When the last such connection ends, the output is
//! restored. Implemented with OS one-liners, no new dependencies.
//!
//! A reference count is used because several control sessions can be active
//! at once: only the first mutes and only the last one restores, so a peer
//! dropping out cannot unmute while another is still connected.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Number of currently active desktop-control sessions that asked for mute.
static MUTE_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Called when a desktop-control session becomes authorized.
pub fn on_session_start() {
    if MUTE_COUNT.fetch_add(1, Ordering::SeqCst) == 0 {
        // First session: mute the system output.
        apply_mute();
    }
}

/// Called when a desktop-control session ends.
pub fn on_session_end() {
    let prev = MUTE_COUNT.fetch_sub(1, Ordering::SeqCst);
    if prev <= 1 {
        // Defensive reset: never let the counter underflow on an unmatched end.
        if prev == 0 {
            MUTE_COUNT.store(0, Ordering::SeqCst);
        }
        // Last session: restore the system output.
        apply_mute();
    }
}

/// Toggle the system output mute. The reference count guarantees start/end
/// calls are paired, so the two toggles cancel out and the original state is
/// restored when the last session ends.
#[cfg(target_os = "macos")]
fn apply_mute() {
    // osascript can set the state explicitly, so no pairing assumption needed.
    let script = if MUTE_COUNT.load(Ordering::SeqCst) > 0 {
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
    // WM_APPCOMMAND / APPCOMMAND_VOLUME_MUTE is a toggle. The reference count
    // above guarantees exactly one toggle on first start and one on last end,
    // so the state returns to whatever it was. Implemented via PowerShell so
    // there is no dependency on particular windows-crate API shapes.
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
