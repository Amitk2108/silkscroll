//! "Start with Windows": a value under the current user's Run key.

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};

use crate::win::{exe_path, from_wide, wide};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager's Startup tab records an entry it disabled.
const APPROVED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE_NAME: &str = "SilkScroll";

/// Adds or removes the Run entry so it matches `enabled`, and keeps it
/// pointing at the exe that is running now. An entry that points at another
/// copy (say, the installed one) is never removed. Debug builds leave the
/// registry alone, so `cargo run` can't change how the installed copy starts.
pub fn sync(enabled: bool) {
    if cfg!(debug_assertions) {
        return;
    }
    let wanted = format!("\"{}\"", exe_path().display());
    // Paths can be spelled with any case, depending on how the exe was started.
    let ours = read().is_some_and(|current| current.eq_ignore_ascii_case(&wanted));
    if enabled {
        if !ours {
            write(&wanted);
            // A "Disabled" mark from Task Manager would keep it from starting.
            delete(APPROVED_KEY);
        }
    } else if ours {
        delete(RUN_KEY);
    }
}

/// Whether some copy of SilkScroll is set to start with Windows.
pub fn registered() -> bool {
    read().is_some()
}

fn delete(key: &str) {
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(VALUE_NAME).as_ptr()) };
}

fn read() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide(VALUE_NAME).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then(|| from_wide(&buf))
}

fn write(command: &str) {
    let data = wide(command);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide(VALUE_NAME).as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        );
    }
}
