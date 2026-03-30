use crate::display;
use crate::focus;
use crate::kiosk;
use crate::network;
use crate::process;

/// Create a dev session on the hub (no exam image needed).
/// Returns the session_id. Only used in development.
#[tauri::command]
pub async fn create_dev_session(hub_url: String) -> Result<String, String> {
    network::create_dev_session(&hub_url)
        .await
        .map_err(|e| format!("Create dev session failed: {e}"))
}

/// Connect to hub, receive master_key and session config.
/// Called from frontend at startup.
#[tauri::command]
pub async fn connect_to_hub(
    hub_url: String,
    session_id: String,
    student_id: String,
) -> Result<network::JoinResponse, String> {
    network::join_session(&hub_url, &session_id, &student_id)
        .await
        .map_err(|e| format!("Hub connection failed: {e}"))
}

/// Start the capture loop: takes screenshots, sends them to the hub via WebSocket.
/// Returns immediately; the loop runs in background.
#[tauri::command]
pub async fn start_capture_loop(
    hub_url: String,
    session_id: String,
    state: tauri::State<'_, network::AppNetworkState>,
) -> Result<(), String> {
    network::start_capture_loop(&hub_url, &session_id, state.inner().clone())
        .await
        .map_err(|e| format!("Capture loop failed: {e}"))
}

/// Send a soft-signal report to the hub.
#[tauri::command]
pub async fn send_report(
    hub_url: String,
    session_id: String,
    report: network::ReportPayload,
) -> Result<(), String> {
    network::send_report(&hub_url, &session_id, &report)
        .await
        .map_err(|e| format!("Report failed: {e}"))
}

/// Get the latest detection result received from the hub.
#[tauri::command]
pub fn get_latest_detection(
    state: tauri::State<'_, network::AppNetworkState>,
) -> Option<network::DetectionFeedback> {
    state.latest_detection.blocking_lock().clone()
}

/// Generate pattern locally (for watermark overlay rendering).
/// Uses the shared panopticon-crypto crate.
#[tauri::command]
pub fn generate_pattern(master_key_hex: String, slot_index: u64) -> Result<Vec<u8>, String> {
    let key_bytes = hex::decode(&master_key_hex).map_err(|e| format!("Invalid hex: {}", e))?;
    if key_bytes.len() != 32 {
        return Err(format!("Key must be 32 bytes, got {}", key_bytes.len()));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&key_bytes);
    Ok(panopticon_crypto::generate_pattern_packed(&key, slot_index))
}

#[tauri::command]
pub fn detect_display_mode() -> display::DisplayInfo {
    display::detect_display_mode()
}

#[tauri::command]
pub fn force_mirror_mode() -> Result<(), String> {
    display::force_mirror_mode()
}

#[tauri::command]
pub fn install_kiosk_hook() -> Result<(), String> {
    kiosk::install()
}

#[tauri::command]
pub fn uninstall_kiosk_hook() -> Result<(), String> {
    kiosk::uninstall()
}

#[tauri::command]
pub fn scan_processes() -> process::ProcessScanResult {
    process::scan_processes()
}

/// Set WDA_EXCLUDEFROMCAPTURE on our window so screen capture tools
/// and DWM thumbnails show black instead of exam content.
#[tauri::command]
pub fn set_capture_protection(window: tauri::Window) -> Result<(), String> {
    #[cfg(windows)]
    {
        let hwnd = window.hwnd().map_err(|e| e.to_string())?;
        let hwnd_raw = hwnd.0 as isize;
        focus::set_exclude_from_capture(hwnd_raw);
    }
    #[cfg(not(windows))]
    {
        let _ = window;
    }
    Ok(())
}

#[tauri::command]
pub fn kill_forbidden_processes() -> u32 {
    process::kill_forbidden_processes()
}

/// Check if Ctrl+Shift+Q has been pressed (quit request pending).
#[tauri::command]
pub fn is_quit_requested() -> bool {
    kiosk::is_quit_requested()
}

/// Cancel a pending quit request (user chose "stay").
#[tauri::command]
pub fn cancel_quit() {
    kiosk::clear_quit_request();
}

/// Fetch hub time for clock synchronization.
/// Returns the offset (hub_time - local_time) in seconds.
#[tauri::command]
pub async fn sync_time(hub_url: String) -> Result<f64, String> {
    network::fetch_hub_time(&hub_url)
        .await
        .map_err(|e| format!("Time sync failed: {e}"))
}

/// Clean shutdown: restore desktop, uninstall hook, then hard-exit.
/// Called from the quit button and as DOM fallback for Ctrl+Shift+Q.
#[tauri::command]
pub fn quit_exam() {
    eprintln!("[quit_exam] Shutdown sequence starting");
    let _ = kiosk::uninstall();
    focus::switch_to_default_desktop();
    eprintln!("[quit_exam] Desktop restored, calling process::exit(0)");
    std::process::exit(0);
}
