mod commands;
mod display;
mod focus;
mod kiosk;
pub mod network;
mod process;

// Note: crypto is now provided by the shared `panopticon-crypto` crate.
// The local crypto.rs is kept only as a backup reference but is NOT compiled.
// All crypto calls go through `panopticon_crypto::*`.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(windows)]
    {
        if std::env::var("DEV_MODE").unwrap_or_default() == "1" {
            // DEV_MODE: skip secure desktop entirely, run on normal user desktop
            // so we can overlay windows to test anomaly detection.
            eprintln!("[lockdown] DEV_MODE: secure desktop SKIPPED (running on user desktop)");
            run_app();
        } else if std::env::args().any(|a| a == "--secure-desktop") {
            // Child process: we are natively on the secure desktop.
            // All threads and child processes (WebView2) inherit this desktop.
            run_app();
            // Normal exit path: switch back to default desktop before exiting.
            focus::switch_to_default_desktop();
        } else {
            // Parent process: create secure desktop, relaunch on it, wait, restore.
            focus::launch_on_secure_desktop();
        }
    }
    #[cfg(not(windows))]
    {
        run_app();
    }
}

fn run_app() {
    // Install kiosk hook early so emergency exit (Ctrl+Shift+Q) works
    // even if WebView2 fails to render.
    // In dev mode, skip the hook so Alt+Tab works (needed to test anomaly detection
    // by placing a window on top of the app).
    if std::env::var("DEV_MODE").unwrap_or_default() != "1" {
        if let Err(e) = kiosk::install() {
            eprintln!("[lockdown] Failed to install kiosk hook: {e}");
        }
    } else {
        eprintln!("[lockdown] DEV_MODE: kiosk hook SKIPPED (Alt+Tab enabled)");
    }

    // Create shared network state
    let network_state = network::AppNetworkState::new();

    tauri::Builder::default()
        .manage(network_state)
        .setup(|app| {
            #[cfg(windows)]
            {
                use tauri::Manager;
                if let Some(window) = app.get_webview_window("main") {
                    match window.hwnd() {
                        Ok(hwnd) => {
                            let hwnd_raw = hwnd.0 as isize;
                            // In dev mode (DEV_MODE=1), skip capture protection so GDI
                            // screen capture sees our window + watermark overlay.
                            // In production, this hides the window from screen capture tools.
                            if std::env::var("DEV_MODE").unwrap_or_default() != "1" {
                                focus::set_exclude_from_capture(hwnd_raw);
                                eprintln!("[lockdown] Capture protection enabled");
                            } else {
                                eprintln!("[lockdown] DEV_MODE: capture protection SKIPPED (window visible to GDI)");
                                // Remove TOPMOST flag via Win32 so other windows can appear above us
                                focus::remove_topmost(hwnd_raw);
                                eprintln!("[lockdown] DEV_MODE: alwaysOnTop DISABLED (HWND_NOTOPMOST)");
                            }
                            // Hide language indicator and other system windows
                            // Skip in dev mode so other windows remain accessible
                            if std::env::var("DEV_MODE").unwrap_or_default() != "1" {
                                focus::hide_other_windows(hwnd_raw);
                                eprintln!("[lockdown] Window cleanup done");
                            } else {
                                eprintln!("[lockdown] DEV_MODE: hide_other_windows SKIPPED");
                            }
                        }
                        Err(e) => eprintln!("[lockdown] Failed to get HWND: {e}"),
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let _ = app;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Hub communication
            commands::create_dev_session,
            commands::connect_to_hub,
            commands::start_capture_loop,
            commands::send_report,
            commands::get_latest_detection,
            // Local crypto (for watermark overlay rendering)
            commands::generate_pattern,
            // Display & process monitoring
            commands::detect_display_mode,
            commands::force_mirror_mode,
            commands::install_kiosk_hook,
            commands::uninstall_kiosk_hook,
            commands::scan_processes,
            commands::set_capture_protection,
            commands::kill_forbidden_processes,
            commands::quit_exam,
            commands::sync_time,
            commands::is_quit_requested,
            commands::cancel_quit,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
