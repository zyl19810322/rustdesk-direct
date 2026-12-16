//! Controlled-side system speaker mute, tied to whether a desktop-control
//! session is currently active on this machine.
//!
//! Rather than keeping a private session counter, this module is driven by the
//! already-existing `AUTHED_CONNS` remote-control count -- the same state the
//! keep-awake feature uses. `check_wake_lock()` calls `sync_mute_state()` with
//! that count on both connection open and close, so there is a single source
//! of truth: one or more control sessions -> muted, none -> restored.
//!
//! The feature is gated by the `allow-mute-when-controlled` option (Security
//! tab, off by default). When it is off the caller passes `false` and the OS
//! audio state is never touched, so the client behaves exactly like stock
//! RustDesk.
//!
//! The OS state is set explicitly (not toggled): macOS uses osascript's
//! "with/without output muted"; Windows uses CoreAudio's IAudioEndpointVolume::
//! SetMute(TRUE/FALSE). Both are idempotent set operations, so redundant calls
//! can never flip the state back. `AtomicBool::swap` collapses concurrent syncs
//! into a single OS write.

use std::sync::atomic::{AtomicBool, Ordering};

/// The last state we requested from the OS.
static MUTED: AtomicBool = AtomicBool::new(false);

/// Set the OS output mute state to `should_mute`. Cheap no-op if unchanged.
pub fn sync_mute_state(should_mute: bool) {
    // Atomic swap: only the thread that observes a real change drives the OS.
    // This also prevents concurrent connection channels from issuing duplicate
    // writes (which, with a toggle command, caused the mute to flicker).
    if MUTED.swap(should_mute, Ordering::SeqCst) == should_mute {
        return;
    }
    apply_mute(should_mute);
}

#[cfg(target_os = "macos")]
fn apply_mute(mute: bool) {
    let script = if mute {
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
fn apply_mute(mute: bool) {
    // Use CoreAudio's IAudioEndpointVolume::SetMute -- an explicit set, unlike
    // the old WM_APPCOMMAND/APPCOMMAND_VOLUME_MUTE broadcast which is a toggle
    // (multiple/concurrent deliveries flipped the state back and forth).
    // winapi is already a dependency; no subprocess, no PowerShell, no C#.
    use winapi::shared::minwindef::BOOL;
    use winapi::um::combaseapi::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL};
    use winapi::um::endpointvolume::IAudioEndpointVolume;
    use winapi::um::mmdeviceapi::{
        eMultimedia, eRender, CLSID_MMDeviceEnumerator, IMMDevice, IMMDeviceEnumerator,
    };
    use winapi::um::objbase::COINIT_APARTMENTTHREADED;
    use winapi::Interface;

    unsafe {
        let hr_init = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
        // S_OK (0) / S_FALSE (1) mean we initialized COM here and must undo it.
        // RPC_E_CHANGED_MODE means another lib already initialized this thread.

        let mut enumerator: *mut IMMDeviceEnumerator = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_MMDeviceEnumerator,
            std::ptr::null_mut(),
            CLSCTX_ALL,
            &IMMDeviceEnumerator::uuidof(),
            &mut enumerator as *mut *mut IMMDeviceEnumerator as *mut *mut _,
        );
        if hr < 0 {
            if hr_init == 0 || hr_init == 1 {
                CoUninitialize();
            }
            hbb_common::log::error!("mute system audio: CoCreateInstance failed: {}", hr);
            return;
        }

        // Default render (output) endpoint, multimedia role = the speakers.
        let mut device: *mut IMMDevice = std::ptr::null_mut();
        let hr = ((*enumerator).lpVtbl.as_ref().unwrap().GetDefaultAudioEndpoint)(
            enumerator,
            eRender,
            eMultimedia,
            &mut device,
        );

        let mut endpoint: *mut IAudioEndpointVolume = std::ptr::null_mut();
        let hr2 = if hr >= 0 && !device.is_null() {
            ((*device).lpVtbl.as_ref().unwrap().Activate)(
                device,
                &IAudioEndpointVolume::uuidof(),
                CLSCTX_ALL,
                std::ptr::null_mut(),
                &mut endpoint as *mut *mut IAudioEndpointVolume as *mut *mut _,
            )
        } else {
            hr
        };

        if hr2 >= 0 && !endpoint.is_null() {
            let b: BOOL = if mute { 1 } else { 0 };
            let hr3 = ((*endpoint).lpVtbl.as_ref().unwrap().SetMute)(endpoint, b, std::ptr::null());
            if hr3 < 0 {
                hbb_common::log::error!("mute system audio: SetMute failed: {}", hr3);
            }
            ((*endpoint).lpVtbl.as_ref().unwrap().parent.Release)(endpoint as *mut _);
        } else {
            hbb_common::log::error!("mute system audio: get endpoint failed: {}", hr2);
        }

        if !device.is_null() {
            ((*device).lpVtbl.as_ref().unwrap().parent.Release)(device as *mut _);
        }
        ((*enumerator).lpVtbl.as_ref().unwrap().parent.Release)(enumerator as *mut _);
        if hr_init == 0 || hr_init == 1 {
            CoUninitialize();
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn apply_mute(_mute: bool) {}
