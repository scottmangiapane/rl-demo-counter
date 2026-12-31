//! Window details that Tauri doesn't cover.

use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

/// Puts the overlay back above the window in front, and says whether it had
/// to. A window can keep its always-on-top flag and still end up underneath
/// the game, and Tauri ignores the request when the flag is already set.
pub fn keep_above(overlay: HWND, below: HWND) -> bool {
    // SAFETY: queries and a move on window handles; stale ones make them fail.
    unsafe {
        let mut above = below;
        // Bounded, because the order can change while it is being walked.
        for _ in 0..1000 {
            above = GetWindow(above, GW_HWNDPREV);
            if above == overlay {
                return false;
            }
            if above.is_null() {
                break;
            }
        }
        SetWindowPos(overlay, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) != 0
    }
}

pub fn in_front() -> HWND {
    // SAFETY: no arguments, may return null.
    unsafe { GetForegroundWindow() }
}

/// Sets the large icon, which the taskbar and Alt+Tab use. Tauri only sets the
/// small one in the title bar.
pub fn set_large_icon(window: HWND) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    /// The id tauri-build gives the app icon.
    const APP_ICON: usize = 32512;
    // SAFETY: loads our own resource; a shared icon is never freed.
    unsafe {
        let size = GetSystemMetrics(SM_CXICON);
        let icon =
            LoadImageW(GetModuleHandleW(std::ptr::null()), APP_ICON as *const u16, IMAGE_ICON, size, size, LR_SHARED);
        if !icon.is_null() {
            SendMessageW(window, WM_SETICON, ICON_BIG as usize, icon as isize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null;

    #[test]
    fn raises_the_overlay_only_when_it_is_underneath() {
        // SAFETY: two small windows off screen, never activated.
        unsafe {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let make = || {
                let style = WS_POPUP | WS_VISIBLE;
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    class.as_ptr(),
                    null(),
                    style,
                    -30_000,
                    -30_000,
                    10,
                    10,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    null(),
                )
            };
            let (overlay, game) = (make(), make());
            assert!(!overlay.is_null() && !game.is_null());
            // The newer window starts on top, though both are always-on-top.
            assert!(keep_above(overlay, game));
            assert!(!keep_above(overlay, game));
            DestroyWindow(overlay);
            DestroyWindow(game);
        }
    }
}
