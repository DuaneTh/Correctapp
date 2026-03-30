/// Secure desktop isolation for exam lockdown (re-launch approach).
///
/// The parent process creates a new Windows Desktop via CreateDesktopW,
/// then re-launches itself with --secure-desktop targeting that desktop.
/// The child process is natively on the secure desktop from startup —
/// all threads, windows, and child processes (including WebView2's
/// browser/renderer/GPU processes) are on the isolated desktop.
///
/// Same approach as Safe Exam Browser (SEB).

#[cfg(windows)]
mod desktop {
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, GetThreadDesktop, OpenDesktopW,
        SwitchDesktop, DESKTOP_CONTROL_FLAGS, HDESK,
    };
    use windows::Win32::System::Threading::{
        CreateProcessW, GetCurrentThreadId, TerminateProcess,
        WaitForSingleObject, PROCESS_CREATION_FLAGS,
        PROCESS_INFORMATION, STARTUPINFOW,
    };
    use windows::core::{PCWSTR, PWSTR};

    const DESKTOP_NAME: &str = "PanopticonExam";

    // Statics for console ctrl handler (Ctrl+C from terminal)
    static ORIGINAL_DESKTOP_HANDLE: AtomicIsize = AtomicIsize::new(0);
    static CHILD_PROCESS_HANDLE: AtomicIsize = AtomicIsize::new(0);

    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    /// Console ctrl handler: restore desktop if parent is killed (Ctrl+C).
    unsafe extern "system" fn ctrl_handler(_ctrl_type: u32) -> i32 {
        let original_raw = ORIGINAL_DESKTOP_HANDLE.load(Ordering::SeqCst);
        if original_raw != 0 {
            let original = HDESK(original_raw as *mut core::ffi::c_void);
            let _ = SwitchDesktop(original);
        }
        let child_raw = CHILD_PROCESS_HANDLE.load(Ordering::SeqCst);
        if child_raw != 0 {
            let child = HANDLE(child_raw as *mut core::ffi::c_void);
            let _ = TerminateProcess(child, 1);
        }
        0 // let default handler terminate our process
    }

    /// Parent process: create secure desktop, launch child on it, wait, restore.
    pub fn launch_on_secure_desktop() {
        unsafe {
            let tid = GetCurrentThreadId();
            let original = match GetThreadDesktop(tid) {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("[launcher] GetThreadDesktop failed: {e}");
                    return;
                }
            };

            let name_w: Vec<u16> = format!("{DESKTOP_NAME}\0").encode_utf16().collect();
            let secure = match CreateDesktopW(
                PCWSTR(name_w.as_ptr()),
                PCWSTR(std::ptr::null()),
                None,
                DESKTOP_CONTROL_FLAGS(0),
                0x01FFu32.into(), // GENERIC_ALL
                None,
            ) {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("[launcher] CreateDesktopW failed: {e}");
                    return;
                }
            };

            if SwitchDesktop(secure).is_err() {
                eprintln!("[launcher] SwitchDesktop(secure) failed");
                let _ = CloseDesktop(secure);
                return;
            }
            eprintln!("[launcher] Switched to secure desktop");

            let exe = match std::env::current_exe() {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("[launcher] current_exe failed: {e}");
                    let _ = SwitchDesktop(original);
                    let _ = CloseDesktop(secure);
                    return;
                }
            };

            let cmd = format!("\"{}\" --secure-desktop\0", exe.display());
            let mut cmd_w: Vec<u16> = cmd.encode_utf16().collect();

            let mut desktop_w: Vec<u16> = format!("{DESKTOP_NAME}\0").encode_utf16().collect();
            let mut si = STARTUPINFOW::default();
            si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            si.lpDesktop = PWSTR(desktop_w.as_mut_ptr());

            let mut pi = PROCESS_INFORMATION::default();

            if CreateProcessW(
                None,
                PWSTR(cmd_w.as_mut_ptr()),
                None,
                None,
                false,
                PROCESS_CREATION_FLAGS(0),
                None,
                None,
                &si,
                &mut pi,
            )
            .is_err()
            {
                eprintln!("[launcher] CreateProcessW failed");
                let _ = SwitchDesktop(original);
                let _ = CloseDesktop(secure);
                return;
            }

            let _ = CloseHandle(pi.hThread);
            eprintln!("[launcher] Child launched (pid={})", pi.dwProcessId);

            // Store handles for Ctrl+C handler
            ORIGINAL_DESKTOP_HANDLE.store(original.0 as isize, Ordering::SeqCst);
            CHILD_PROCESS_HANDLE.store(pi.hProcess.0 as isize, Ordering::SeqCst);
            SetConsoleCtrlHandler(Some(ctrl_handler), 1);

            // Block until child exits
            let _ = WaitForSingleObject(pi.hProcess, u32::MAX);
            let _ = CloseHandle(pi.hProcess);
            eprintln!("[launcher] Child exited, restoring desktop...");

            // Restore original desktop
            match SwitchDesktop(original) {
                Ok(_) => eprintln!("[launcher] SwitchDesktop(original) OK"),
                Err(e) => eprintln!("[launcher] SwitchDesktop(original) FAILED: {e}"),
            }
            let _ = CloseDesktop(secure);
            eprintln!("[launcher] Restored original desktop");
        }
    }

    /// Child process: switch visible desktop back to "Default" before exit.
    pub fn switch_to_default_desktop() {
        unsafe {
            let name_w: Vec<u16> = "Default\0".encode_utf16().collect();
            match OpenDesktopW(
                PCWSTR(name_w.as_ptr()),
                DESKTOP_CONTROL_FLAGS(0),
                false,
                0x0100u32.into(), // DESKTOP_SWITCHDESKTOP
            ) {
                Ok(desk) => {
                    match SwitchDesktop(desk) {
                        Ok(_) => eprintln!("[lockdown] SwitchDesktop(Default) OK"),
                        Err(e) => eprintln!("[lockdown] SwitchDesktop(Default) FAILED: {e}"),
                    }
                    let _ = CloseDesktop(desk);
                }
                Err(e) => eprintln!("[lockdown] OpenDesktopW(Default) failed: {e}"),
            }
        }
    }

    /// Hide all top-level windows on the secure desktop that aren't ours.
    /// This removes the language indicator (FRA/ENG) and any other system artifacts.
    pub fn hide_other_windows(our_hwnd: isize) {
        use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, IsWindowVisible, ShowWindow, SW_HIDE,
        };

        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let our = HWND(lparam.0 as *mut core::ffi::c_void);
            if hwnd != our && IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            BOOL(1) // continue enumeration
        }

        unsafe {
            let _ = EnumWindows(
                Some(enum_cb),
                LPARAM(our_hwnd as isize),
            );
        }
    }

    /// Remove the TOPMOST (always-on-top) flag from our window.
    /// Uses SetWindowPos with HWND_NOTOPMOST — the window keeps its size/position
    /// but other windows can now appear above it.
    pub fn remove_topmost(hwnd_raw: isize) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_NOTOPMOST, SWP_NOMOVE, SWP_NOSIZE, SWP_NOACTIVATE,
            SET_WINDOW_POS_FLAGS,
        };

        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        unsafe {
            let flags = SET_WINDOW_POS_FLAGS(SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0);
            let _ = SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
        }
    }

    /// WDA_EXCLUDEFROMCAPTURE — window appears black in screen captures.
    pub fn set_exclude_from_capture(hwnd_raw: isize) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowDisplayAffinity, WINDOW_DISPLAY_AFFINITY,
        };

        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        unsafe {
            let _ = SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(0x11));
        }
    }
}

// ---- Public API ----

pub fn launch_on_secure_desktop() {
    #[cfg(windows)]
    {
        desktop::launch_on_secure_desktop();
    }
}

pub fn switch_to_default_desktop() {
    #[cfg(windows)]
    {
        desktop::switch_to_default_desktop();
    }
}

pub fn hide_other_windows(our_hwnd: isize) {
    #[cfg(windows)]
    {
        desktop::hide_other_windows(our_hwnd);
    }
    #[cfg(not(windows))]
    {
        let _ = our_hwnd;
    }
}

pub fn remove_topmost(hwnd_raw: isize) {
    #[cfg(windows)]
    {
        desktop::remove_topmost(hwnd_raw);
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd_raw;
    }
}

pub fn set_exclude_from_capture(hwnd_raw: isize) {
    #[cfg(windows)]
    {
        desktop::set_exclude_from_capture(hwnd_raw);
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd_raw;
    }
}
