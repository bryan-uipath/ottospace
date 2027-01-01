//! What the Curtain asks of Windows: the displays, a window over one of them, the keys that would leave it, and
//! Windows Hello. Elsewhere it is never drawn.

/// Hello's answer: anything but a plain yes is no.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Yes,
    No,
}

pub(crate) const CAN: bool = cfg!(windows);

#[cfg(windows)]
pub(crate) use on_windows::{
    Keys, ask, can_ask, displays, front, handle, in_front, locked, low_battery, on_battery, place, raise,
};

#[cfg(not(windows))]
pub(crate) use elsewhere::{
    Keys, ask, can_ask, displays, front, handle, in_front, locked, low_battery, on_battery, place, raise,
};

/// Whether key `vk` leaves the Curtain: the Windows key, Alt+Tab, Alt+Esc, Alt+F4, Alt+Space, Ctrl+Esc. Task
/// Manager's (Ctrl+Shift+Esc) is left, and Ctrl+Alt+Del is Windows' own: ways out of a Curtain that hangs.
#[cfg(any(windows, test))]
fn leaves(vk: u32, alt: bool, ctrl: bool, shift: bool) -> bool {
    const TAB: u32 = 0x09;
    const ESC: u32 = 0x1B;
    const SPACE: u32 = 0x20;
    const LWIN: u32 = 0x5B;
    const RWIN: u32 = 0x5C;
    const F4: u32 = 0x73;
    match vk {
        LWIN | RWIN => true,
        TAB | F4 | SPACE => alt,
        ESC => alt || (ctrl && !shift),
        _ => false,
    }
}

/// Where a window goes for its drawn part, now at `drawn` with it at `at`, to fill `at`.
#[cfg(any(windows, test))]
fn grown(at: [i32; 4], drawn: [i32; 4]) -> [i32; 4] {
    std::array::from_fn(|side| at[side] + at[side] - drawn[side])
}

#[cfg(windows)]
mod on_windows {
    use std::sync::atomic::{AtomicBool, Ordering};

    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
    };
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{ClientToScreen, EnumDisplayMonitors, HDC, HMONITOR};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW,
        WTSSessionInfoEx,
    };
    use windows::Win32::System::Shutdown::LockWorkStation;
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_SHIFT};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GWL_STYLE, GetClientRect, GetForegroundWindow, HC_ACTION, HHOOK, HWND_BOTTOM, HWND_TOPMOST,
        KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
        WM_KEYUP, WM_SYSKEYUP, WS_POPUP, WS_VISIBLE,
    };
    use windows::core::{BOOL, HSTRING, PWSTR, factory};
    use windows_future::IAsyncOperation;

    use super::{Answer, grown, leaves};

    /// Whether the session is locked, as Windows keeps it. Not the worker's `screen_windows.rs`: that is also true on
    /// Ctrl+Alt+Del's screen, and Esc there would then count as a sign-in and lift the Curtain.
    pub(crate) fn locked() -> bool {
        let (mut info, mut bytes) = (PWSTR::null(), 0u32);
        // SAFETY: Windows' buffer, read as what was asked for if it is as large, then freed.
        unsafe {
            let session = WTS_CURRENT_SESSION;
            if WTSQuerySessionInformationW(None, session, WTSSessionInfoEx, &mut info, &mut bytes).is_err() {
                return false;
            }
            let told = info.0.cast::<WTSINFOEXW>();
            let locked = bytes as usize >= size_of::<WTSINFOEXW>()
                && (*told).Level == 1
                && (*told).Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32;
            WTSFreeMemory(info.0.cast());
            locked
        }
    }

    /// Each display's place on the desktop, in pixels, the main one first.
    pub(crate) fn displays() -> Vec<[i32; 4]> {
        unsafe extern "system" fn each(_: HMONITOR, _: HDC, at: *mut RECT, all: LPARAM) -> BOOL {
            // SAFETY: Windows' rectangle, and the `Vec` below, alive while `EnumDisplayMonitors` runs.
            unsafe { (*(all.0 as *mut Vec<[i32; 4]>)).push([(*at).left, (*at).top, (*at).right, (*at).bottom]) };
            true.into()
        }
        let mut all: Vec<[i32; 4]> = Vec::new();
        // SAFETY: as `each` says.
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut all as isize)) };
        // The main one's corner is the desktop's zero.
        all.sort_by_key(|at| (at[0], at[1]) != (0, 0));
        all
    }

    pub(crate) fn handle(window: &Window) -> isize {
        match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
            _ => 0,
        }
    }

    /// Window `window` fills the display at `at`, over every window; a test's under every one.
    pub(crate) fn place(window: isize, at: [i32; 4], over: bool) {
        let window = HWND(window as *mut _);
        // SAFETY: a window of this process, on its own thread; one gone since fails each.
        unsafe {
            // No frame.
            SetWindowLongPtrW(window, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
            let (order, how) = (if over { HWND_TOPMOST } else { HWND_BOTTOM }, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let set = |[left, top, right, bottom]: [i32; 4]| {
                let how = how | SWP_FRAMECHANGED;
                let _ = SetWindowPos(window, Some(order), left, top, right - left, bottom - top, how);
            };
            set(at);
            // GPUI keeps a frame's width of it undrawn, where what is behind may show: that goes past the edges.
            let (mut drawn, mut corner) = (RECT::default(), POINT::default());
            if GetClientRect(window, &mut drawn).is_ok() && ClientToScreen(window, &mut corner).as_bool() {
                let (wide, high) = (corner.x + drawn.right, corner.y + drawn.bottom);
                set(grown(at, [corner.x, corner.y, wide, high]));
            }
        }
    }

    /// Over any window put on top since.
    pub(crate) fn raise(window: isize) {
        let how = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
        // SAFETY: as `place` says.
        let _ = unsafe { SetWindowPos(HWND(window as *mut _), Some(HWND_TOPMOST), 0, 0, 0, 0, how) };
    }

    /// It takes the keys: what is under it gets none.
    pub(crate) fn front(window: Option<isize>) {
        if let Some(window) = window {
            // SAFETY: as `place` says.
            let _ = unsafe { SetForegroundWindow(HWND(window as *mut _)) };
        }
    }

    pub(crate) fn in_front(window: isize) -> bool {
        // SAFETY: a plain read.
        unsafe { GetForegroundWindow() }.0 as isize == window
    }

    /// On battery, under the Mac's floor.
    pub(crate) fn low_battery() -> bool {
        // 255: Windows does not know the charge.
        power().is_some_and(|(battery, charge)| battery && charge < ottospace_core::curtain::BATTERY_FLOOR)
    }

    pub(crate) fn on_battery() -> bool {
        power().is_some_and(|(battery, _)| battery)
    }

    /// Whether it runs on its battery, and that one's charge in percent.
    fn power() -> Option<(bool, u8)> {
        let mut power = SYSTEM_POWER_STATUS::default();
        // SAFETY: written by the call.
        unsafe { GetSystemPowerStatus(&mut power) }.ok()?;
        Some((power.ACLineStatus == 0, power.BatteryLifePercent))
    }

    static WIN_DOWN: AtomicBool = AtomicBool::new(false);

    /// The keys that would leave the Curtain, kept from Windows while this lives.
    pub(crate) struct Keys(HHOOK);

    impl Keys {
        /// On the window's thread, which has the message loop it is called on. None: Windows refused.
        pub(crate) fn take() -> Option<Self> {
            WIN_DOWN.store(false, Ordering::Relaxed);
            // SAFETY: `on_key` is of the type asked for and lives with the program.
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0) }.ok().map(Self)
        }
    }

    impl Drop for Keys {
        fn drop(&mut self) {
            // SAFETY: set by `take`, taken off once.
            let _ = unsafe { UnhookWindowsHookEx(self.0) };
        }
    }

    unsafe extern "system" fn on_key(code: i32, what: WPARAM, key: LPARAM) -> LRESULT {
        // SAFETY: for `HC_ACTION`, `key` is Windows' `KBDLLHOOKSTRUCT` for this call.
        unsafe {
            if code == HC_ACTION as i32 {
                let key = &*(key.0 as *const KBDLLHOOKSTRUCT);
                let up = [WM_KEYUP, WM_SYSKEYUP].contains(&(what.0 as u32));
                let held = |vk: u16| GetAsyncKeyState(i32::from(vk)) < 0;
                if matches!(key.vkCode, 0x5B | 0x5C) {
                    WIN_DOWN.store(!up, Ordering::Relaxed);
                }
                // Win+L is the user's to have: Windows did not see the Windows key, so it is done here.
                if key.vkCode == u32::from(b'L') && !up && WIN_DOWN.load(Ordering::Relaxed) {
                    let _ = LockWorkStation();
                    return LRESULT(1);
                }
                let alt = key.flags.contains(LLKHF_ALTDOWN);
                // A key let go of always passes: one pressed before the Curtain is not left down.
                if !up && leaves(key.vkCode, alt, held(VK_CONTROL.0), held(VK_SHIFT.0)) {
                    return LRESULT(1);
                }
            }
            CallNextHookEx(None, code, what, key)
        }
    }

    /// Whether Hello can ask here; else why not, for the user. Blocking.
    pub(crate) fn can_ask() -> Result<(), String> {
        let can = UserConsentVerifier::CheckAvailabilityAsync().and_then(|asked| asked.join());
        match can {
            Ok(UserConsentVerifierAvailability::Available) => Ok(()),
            Ok(UserConsentVerifierAvailability::DeviceBusy) => Err("Windows Hello is busy: try again".into()),
            _ => Err("Windows Hello lifts it, and is not set up here: Settings, Accounts, Sign-in options".into()),
        }
    }

    /// Hello asks, over window `owner`. Blocking, until the user answers.
    pub(crate) fn ask(owner: isize) -> Answer {
        let asked = || -> windows::core::Result<UserConsentVerificationResult> {
            let verifier = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
            // SAFETY: a window of this process; one gone since fails the call.
            let asked: IAsyncOperation<UserConsentVerificationResult> = unsafe {
                verifier.RequestVerificationForWindowAsync(HWND(owner as *mut _), &HSTRING::from("Lift the Curtain"))?
            };
            asked.join()
        };
        match asked() {
            Ok(UserConsentVerificationResult::Verified) => Answer::Yes,
            _ => Answer::No,
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_main_display_is_first_and_has_a_size() {
            let all = super::displays();
            // None: a session with no desktop.
            if let Some([left, top, right, bottom]) = all.first() {
                assert!((*left, *top) == (0, 0) && right > left && bottom > top, "{all:?}");
            }
        }
    }
}

#[cfg(not(windows))]
mod elsewhere {
    use super::Answer;

    pub(crate) struct Keys;

    impl Keys {
        pub(crate) fn take() -> Option<Self> {
            None
        }
    }

    pub(crate) fn displays() -> Vec<[i32; 4]> {
        Vec::new()
    }

    pub(crate) fn handle(_: &gpui::Window) -> isize {
        0
    }

    pub(crate) fn place(_: isize, _: [i32; 4], _: bool) {}

    pub(crate) fn raise(_: isize) {}

    pub(crate) fn front(_: Option<isize>) {}

    pub(crate) fn in_front(_: isize) -> bool {
        false
    }

    pub(crate) fn low_battery() -> bool {
        false
    }

    pub(crate) fn on_battery() -> bool {
        false
    }

    pub(crate) fn locked() -> bool {
        false
    }

    pub(crate) fn can_ask() -> Result<(), String> {
        Err("on a Mac the Curtain is Taloplex's own".into())
    }

    pub(crate) fn ask(_: isize) -> Answer {
        Answer::No
    }
}

#[cfg(test)]
mod tests {
    use super::{grown, leaves};

    #[test]
    fn a_frame_goes_past_the_displays_edges() {
        assert_eq!(grown([0, 0, 1920, 1200], [11, 0, 1909, 1189]), [-11, 0, 1931, 1211]);
        assert_eq!(grown([-100, 0, 0, 80], [-100, 0, 0, 80]), [-100, 0, 0, 80]);
    }

    #[test]
    fn the_keys_that_would_leave_it_are_kept_and_the_ways_out_are_not() {
        for vk in [0x5B, 0x5C] {
            assert!(leaves(vk, false, false, false));
        }
        for vk in [0x09, 0x73, 0x20, 0x1B] {
            assert!(leaves(vk, true, false, false) && !leaves(vk, false, false, false), "{vk:#x}");
        }
        assert!(leaves(0x1B, false, true, false), "Ctrl+Esc: Start");
        assert!(!leaves(0x1B, false, true, true), "Ctrl+Shift+Esc: Task Manager");
        assert!(!leaves(u32::from(b'A'), true, true, true));
    }
}
