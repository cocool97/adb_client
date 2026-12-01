#![cfg(windows)]

use std::io::{stdin, stdout};

use winapi_util::console::{mode, set_mode};
use windows_sys::Win32::System::Console::{
    ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING,
};

/// Windows equivalent of `ADBTermios`: puts the console in raw mode for an interactive shell, and restores
/// its previous state when dropped.
pub struct ADBConsole {
    previous_input_mode: Option<u32>,
    previous_output_mode: Option<u32>,
}

impl ADBConsole {
    /// Set console in raw mode.
    pub fn set_raw() -> Self {
        // Forward input byte-per-byte to the remote PTY, which handles echo, line editing and Ctrl-C.
        // Virtual terminal input makes special keys (arrows...) sent as escape sequences, but is only available
        // from Windows 10.
        let raw_input =
            |mode: u32| mode & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT);
        let previous_input_mode = update_mode(&stdin(), |mode| {
            raw_input(mode) | ENABLE_VIRTUAL_TERMINAL_INPUT
        })
        .or_else(|| update_mode(&stdin(), raw_input));

        // Interpret escape sequences (colors, cursor moves...) sent by the remote PTY
        let previous_output_mode =
            update_mode(&stdout(), |mode| mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);

        Self {
            previous_input_mode,
            previous_output_mode,
        }
    }
}

/// Apply `new_mode` to the console mode of `handle`, returning its previous mode on success.
///
/// Handles that are not consoles (e.g. redirected) are left untouched.
fn update_mode<H: winapi_util::AsHandleRef>(
    handle: &H,
    new_mode: impl Fn(u32) -> u32,
) -> Option<u32> {
    let previous = mode(handle)
        .inspect_err(|e| log::debug!("cannot get console mode, keeping it as is: {e}"))
        .ok()?;

    set_mode(handle, new_mode(previous))
        .inspect_err(|e| log::debug!("cannot set console mode: {e}"))
        .ok()?;

    Some(previous)
}

impl Drop for ADBConsole {
    fn drop(&mut self) {
        let restored = [
            self.previous_input_mode.map(|mode| set_mode(stdin(), mode)),
            self.previous_output_mode
                .map(|mode| set_mode(stdout(), mode)),
        ];

        for result in restored.into_iter().flatten() {
            if let Err(e) = result {
                log::error!("Error while restoring console mode: {e}");
            }
        }
    }
}
