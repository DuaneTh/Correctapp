//! Kiosk mode: low-level keyboard hook to block Alt+Tab, Win key, etc.
//! Windows-only; other platforms get no-op stubs.

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
    use std::time::Duration;

    static HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);
    static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);

    // Track modifier key state directly from hook events.
    // GetAsyncKeyState can be unreliable on a secure desktop,
    // so we track Ctrl/Shift state ourselves.
    static CTRL_HELD: AtomicBool = AtomicBool::new(false);
    static SHIFT_HELD: AtomicBool = AtomicBool::new(false);

    /// Set to true when Ctrl+Shift+Q is pressed.
    /// The frontend polls this to show a confirmation dialog.
    /// If the WebView is unresponsive, a fallback timer in the hook
    /// thread performs the hard exit after 5 seconds.
    static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);
    /// Counter: incremented each time Ctrl+Shift+Q fires.
    static QUIT_REQUEST_COUNT: AtomicU32 = AtomicU32::new(0);

    const WH_KEYBOARD_LL: i32 = 13;
    const WM_QUIT: u32 = 0x0012;
    const HC_ACTION: i32 = 0;
    const VK_TAB: u32 = 0x09;
    const VK_SHIFT: u32 = 0x10;
    const VK_CONTROL: u32 = 0x11;
    const VK_ESCAPE: u32 = 0x1B;
    const VK_Q: u32 = 0x51;
    const VK_F4: u32 = 0x73;
    const VK_LWIN: u32 = 0x5B;
    const VK_RWIN: u32 = 0x5C;
    const VK_LSHIFT: u32 = 0xA0;
    const VK_RSHIFT: u32 = 0xA1;
    const VK_LCONTROL: u32 = 0xA2;
    const VK_RCONTROL: u32 = 0xA3;
    const LLKHF_ALTDOWN: u32 = 0x20;
    const LLKHF_UP: u32 = 0x80;

    #[repr(C)]
    struct KBDLLHOOKSTRUCT {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct MSG {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowsHookExW(
            id_hook: i32,
            lpfn: unsafe extern "system" fn(i32, usize, isize) -> isize,
            hmod: isize,
            dw_thread_id: u32,
        ) -> isize;
        fn CallNextHookEx(
            hhk: isize,
            n_code: i32,
            w_param: usize,
            l_param: isize,
        ) -> isize;
        fn UnhookWindowsHookEx(hhk: isize) -> i32;
        fn GetMessageW(
            lp_msg: *mut MSG,
            hwnd: isize,
            msg_filter_min: u32,
            msg_filter_max: u32,
        ) -> i32;
        fn PostThreadMessageW(
            id_thread: u32,
            msg: u32,
            w_param: usize,
            l_param: isize,
        ) -> i32;
        fn GetCurrentThreadId() -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
        fn GetLastError() -> u32;
    }

    unsafe extern "system" fn keyboard_proc(
        n_code: i32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        if n_code == HC_ACTION {
            let kb = &*(l_param as *const KBDLLHOOKSTRUCT);
            let vk = kb.vk_code;
            let is_down = (kb.flags & LLKHF_UP) == 0;

            // Track Ctrl/Shift state from hook events (covers both L/R and generic VK codes)
            match vk {
                VK_CONTROL | VK_LCONTROL | VK_RCONTROL => {
                    CTRL_HELD.store(is_down, Ordering::SeqCst);
                }
                VK_SHIFT | VK_LSHIFT | VK_RSHIFT => {
                    SHIFT_HELD.store(is_down, Ordering::SeqCst);
                }
                _ => {}
            }

            // Block Win keys on both key down and key up (Start menu triggers on release)
            if vk == VK_LWIN || vk == VK_RWIN {
                return 1;
            }

            if is_down {
                let alt_down = (kb.flags & LLKHF_ALTDOWN) != 0;
                let ctrl_down = CTRL_HELD.load(Ordering::SeqCst);

                // Emergency exit: Ctrl+Shift+Q — signal quit request.
                // The frontend has 5 seconds to handle it (show confirmation).
                // If no response, the fallback timer performs a hard exit.
                if vk == VK_Q {
                    let shift_down = SHIFT_HELD.load(Ordering::SeqCst);
                    eprintln!("[kiosk] Q key down: ctrl={} shift={}", ctrl_down, shift_down);
                    if ctrl_down && shift_down {
                        let prev = QUIT_REQUESTED.swap(true, Ordering::SeqCst);
                        QUIT_REQUEST_COUNT.fetch_add(1, Ordering::SeqCst);
                        eprintln!("[kiosk] Ctrl+Shift+Q: quit requested (was_pending={})", prev);

                        if !prev {
                            // First press: start a 5-second fallback timer.
                            // If the frontend doesn't call quit_exam() in time,
                            // we do it ourselves (WebView may be unresponsive).
                            std::thread::spawn(|| {
                                std::thread::sleep(Duration::from_secs(5));
                                if QUIT_REQUESTED.load(Ordering::SeqCst) {
                                    eprintln!("[kiosk] Fallback exit: frontend did not respond in 5s");
                                    crate::focus::switch_to_default_desktop();
                                    std::process::exit(0);
                                }
                            });
                        }
                    }
                }

                // Block Alt+Tab (task switcher)
                if vk == VK_TAB && alt_down {
                    return 1;
                }
                // Block Ctrl+Esc (Start menu alternative)
                if vk == VK_ESCAPE && ctrl_down {
                    return 1;
                }
                // Block Alt+Esc (cycle windows)
                if vk == VK_ESCAPE && alt_down {
                    return 1;
                }
                // Block Alt+F4 (close — use the quit button instead)
                if vk == VK_F4 && alt_down {
                    return 1;
                }
            }
        }
        CallNextHookEx(0, n_code, w_param, l_param)
    }

    pub fn install() -> Result<(), String> {
        if HOOK_HANDLE.load(Ordering::SeqCst) != 0 {
            return Ok(());
        }

        let (tx, rx) = std::sync::mpsc::channel();

        std::thread::spawn(move || unsafe {
            // In the relaunch approach, this thread inherits the secure desktop
            // from the parent thread (which was started on it via CreateProcessW).

            let tid = GetCurrentThreadId();
            HOOK_THREAD_ID.store(tid, Ordering::SeqCst);

            let hmod = GetModuleHandleW(std::ptr::null());
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, keyboard_proc, hmod, 0);
            if hook == 0 {
                let err = GetLastError();
                eprintln!("[kiosk] SetWindowsHookExW failed (GetLastError={})", err);
                let _ = tx.send(false);
                return;
            }

            HOOK_HANDLE.store(hook, Ordering::SeqCst);
            eprintln!("[kiosk] Hook installed (handle={})", hook);
            let _ = tx.send(true);

            // Message loop — required for low-level hooks to receive callbacks
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {}

            // Thread exiting, clean up hook if still active
            let h = HOOK_HANDLE.swap(0, Ordering::SeqCst);
            if h != 0 {
                UnhookWindowsHookEx(h);
            }
            eprintln!("[kiosk] Hook thread exiting");
        });

        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(true) => Ok(()),
            _ => Err("Failed to install keyboard hook".to_string()),
        }
    }

    pub fn uninstall() -> Result<(), String> {
        let hook = HOOK_HANDLE.swap(0, Ordering::SeqCst);
        let tid = HOOK_THREAD_ID.swap(0, Ordering::SeqCst);

        if hook != 0 {
            unsafe {
                UnhookWindowsHookEx(hook);
            }
            eprintln!("[kiosk] Hook removed");
        }
        if tid != 0 {
            unsafe {
                PostThreadMessageW(tid, WM_QUIT, 0, 0);
            }
        }

        Ok(())
    }
}

#[cfg(windows)]
pub use imp::{install, uninstall};

/// Check if a quit has been requested via Ctrl+Shift+Q.
/// Returns true if a quit request is pending.
#[cfg(windows)]
pub fn is_quit_requested() -> bool {
    imp::QUIT_REQUESTED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Clear the quit request flag (e.g., user cancelled).
#[cfg(windows)]
pub fn clear_quit_request() {
    imp::QUIT_REQUESTED.store(false, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(not(windows))]
pub fn install() -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn uninstall() -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn is_quit_requested() -> bool {
    false
}

#[cfg(not(windows))]
pub fn clear_quit_request() {}
