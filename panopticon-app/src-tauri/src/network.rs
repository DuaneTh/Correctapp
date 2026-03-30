//! Network module: handles all communication between the app and the hub.
//!
//! Three channels:
//! 1. HTTP POST /sessions/{id}/join — handshake, receives master_key + config
//! 2. WebSocket /ws/capture/{session_id} — sends JPEG frames, receives detection results
//! 3. HTTP POST /sessions/{id}/report — periodic soft-signal reports

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

// ---------------------------------------------------------------------------
// Types shared with the frontend (via Tauri commands)
// ---------------------------------------------------------------------------

/// Response from POST /sessions/{id}/join
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinResponse {
    pub session_id: String,
    pub master_key_hex: String,
    pub session_epoch: f64,
    pub exam_url: String,
    pub hub_time: f64,
    pub capture_interval_ms: u64,
    pub slot_duration_ms: u64,
}

/// Payload for POST /sessions/{id}/report
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportPayload {
    pub forbidden_processes: Vec<String>,
    pub display_mode: String,
    pub monitor_count: u32,
    pub vm_detected: bool,
    pub rdp_session: bool,
}

/// Detection result received from the hub via WebSocket
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectionFeedback {
    pub raw_score: f64,
    pub perfect_score: f64,
    pub ratio: f64,
    pub threshold: f64,
    pub detected: bool,
    pub slot_index: u64,
    /// Adaptive capture mode set by hub: "normal" (Q80, 1fps) or "alert" (Q95, 2fps).
    #[serde(default = "default_capture_mode")]
    pub capture_mode: String,
}

fn default_capture_mode() -> String {
    "normal".to_string()
}

/// Shared state for network operations, managed by Tauri
#[derive(Debug, Clone)]
pub struct AppNetworkState {
    pub latest_detection: Arc<Mutex<Option<DetectionFeedback>>>,
    pub capture_running: Arc<Mutex<bool>>,
    /// Current capture mode, updated by the reader task from hub feedback.
    /// The sender task reads this to adjust JPEG quality and frame interval.
    pub capture_mode: Arc<Mutex<String>>,
}

impl AppNetworkState {
    pub fn new() -> Self {
        Self {
            latest_detection: Arc::new(Mutex::new(None)),
            capture_running: Arc::new(Mutex::new(false)),
            capture_mode: Arc::new(Mutex::new("normal".to_string())),
        }
    }
}

// ---------------------------------------------------------------------------
// Join request body
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct JoinRequest {
    student_id: String,
    app_version: String,
    os: String,
}

// ---------------------------------------------------------------------------
// 0. Dev helper: POST /sessions/dev (create a test session on the hub)
// ---------------------------------------------------------------------------

pub async fn create_dev_session(
    hub_url: &str,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("{}/sessions/dev", hub_url.trim_end_matches('/'));

    let client = reqwest::Client::new();
    let resp = client
        .post(&url)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Create dev session failed {status}: {body}").into());
    }

    #[derive(serde::Deserialize)]
    struct CreateResp {
        session_id: String,
    }

    let created: CreateResp = resp.json().await?;
    Ok(created.session_id)
}

// ---------------------------------------------------------------------------
// 1. Handshake: POST /sessions/{id}/join
// ---------------------------------------------------------------------------

pub async fn join_session(
    hub_url: &str,
    session_id: &str,
    student_id: &str,
) -> Result<JoinResponse, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("{}/sessions/{}/join", hub_url.trim_end_matches('/'), session_id);

    let body = JoinRequest {
        student_id: student_id.to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
    };

    let client = reqwest::Client::new();
    let resp = client
        .post(&url)
        .json(&body)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Hub returned {status}: {body}").into());
    }

    let join_resp: JoinResponse = resp.json().await?;
    Ok(join_resp)
}

// ---------------------------------------------------------------------------
// 2. Capture loop: WebSocket binary frames
// ---------------------------------------------------------------------------

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

pub async fn start_capture_loop(
    hub_url: &str,
    session_id: &str,
    state: AppNetworkState,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Check if already running
    {
        let mut running = state.capture_running.lock().await;
        if *running {
            return Err("Capture loop already running".into());
        }
        *running = true;
    }

    // Convert http:// to ws://
    let ws_url = hub_url
        .trim_end_matches('/')
        .replace("http://", "ws://")
        .replace("https://", "wss://");
    let ws_url = format!("{}/ws/capture/{}", ws_url, session_id);

    let ws_url_owned = ws_url.clone();
    let state_clone = state.clone();

    // Outer loop: reconnect on disconnect with exponential backoff
    tokio::spawn(async move {
        let mut backoff_ms = 1000u64;
        const MAX_BACKOFF_MS: u64 = 30_000;

        loop {
            tracing::info!("Connecting WebSocket to {}", ws_url_owned);
            let ws_result = tokio_tungstenite::connect_async(&ws_url_owned).await;

            let (ws_stream, _) = match ws_result {
                Ok(s) => {
                    backoff_ms = 1000; // Reset backoff on successful connect
                    s
                }
                Err(e) => {
                    tracing::warn!("WebSocket connect failed: {e}, retrying in {backoff_ms}ms");
                    tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                    backoff_ms = (backoff_ms * 2).min(MAX_BACKOFF_MS);
                    continue;
                }
            };

            let (mut write, mut read) = ws_stream.split();

            // Reader: processes detection results from the hub
            let state_for_reader = state_clone.clone();
            let reader_handle = tokio::spawn(async move {
                while let Some(msg) = read.next().await {
                    match msg {
                        Ok(Message::Text(text)) => {
                            if let Ok(feedback) =
                                serde_json::from_str::<DetectionFeedback>(&text)
                            {
                                *state_for_reader.capture_mode.lock().await =
                                    feedback.capture_mode.clone();
                                *state_for_reader.latest_detection.lock().await =
                                    Some(feedback);
                            }
                        }
                        Ok(Message::Close(_)) => {
                            tracing::info!("WebSocket closed by hub");
                            break;
                        }
                        Err(e) => {
                            tracing::warn!("WebSocket error: {e}");
                            break;
                        }
                        _ => {}
                    }
                }
            });

            // Sender: capture screen → JPEG → send, adapts quality/rate
            let state_for_sender = state_clone.clone();
            loop {
                let mode = state_for_sender.capture_mode.lock().await.clone();
                let (jpeg_quality, sleep_ms) = if mode == "alert" {
                    (95u8, 300u64)
                } else {
                    (80u8, 800u64)
                };

                match tokio::task::spawn_blocking(move || capture_screen_jpeg(jpeg_quality)).await
                {
                    Ok(Ok(jpeg_data)) => {
                        if write.send(Message::Binary(jpeg_data.into())).await.is_err() {
                            tracing::warn!("WebSocket send failed");
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(sleep_ms)).await;
                    }
                    Ok(Err(e)) => {
                        tracing::warn!("Screenshot failed: {e}");
                        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    }
                    Err(e) => {
                        tracing::warn!("Capture task panicked: {e}");
                        break;
                    }
                }
            }

            // Connection lost — cleanup and retry
            reader_handle.abort();
            tracing::info!("WebSocket disconnected, reconnecting in {backoff_ms}ms");
            tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            backoff_ms = (backoff_ms * 2).min(MAX_BACKOFF_MS);
        }

        // Only reached if the outer loop somehow exits (shouldn't happen)
        #[allow(unreachable_code)]
        {
            *state_clone.capture_running.lock().await = false;
            tracing::info!("Capture loop stopped");
        }
    });

    Ok(())
}

/// Captures the primary screen as JPEG 960×540.
///
/// On Windows, uses the Win32 GDI API (StretchBlt for capture + downscale in one pass).
/// On other platforms, returns a dummy gray image (for compilation only).
///
/// In dev mode (DEV_MODE=1), WDA_EXCLUDEFROMCAPTURE is disabled so GDI sees our
/// Tauri window with the watermark overlay. The hub detects the watermark in
/// these captures — this tests the full pipeline end-to-end.
#[cfg(windows)]
fn capture_screen_jpeg(jpeg_quality: u8) -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    const TARGET_W: i32 = 960;
    const TARGET_H: i32 = 540;

    unsafe {
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        if screen_w == 0 || screen_h == 0 {
            return Err("GetSystemMetrics returned 0".into());
        }

        let screen_dc = GetDC(HWND::default());
        if screen_dc.is_invalid() {
            return Err("GetDC(NULL) failed".into());
        }

        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            ReleaseDC(HWND::default(), screen_dc);
            return Err("CreateCompatibleDC failed".into());
        }

        let bmp = CreateCompatibleBitmap(screen_dc, TARGET_W, TARGET_H);
        if bmp.is_invalid() {
            let _ = DeleteDC(mem_dc);
            ReleaseDC(HWND::default(), screen_dc);
            return Err("CreateCompatibleBitmap failed".into());
        }

        let bmp_gdi = HGDIOBJ(bmp.0 as *mut _);
        let old_obj = SelectObject(mem_dc, bmp_gdi);

        SetStretchBltMode(mem_dc, HALFTONE);
        let _ = SetBrushOrgEx(mem_dc, 0, 0, None);

        let blt_ok = StretchBlt(
            mem_dc, 0, 0, TARGET_W, TARGET_H,
            screen_dc, 0, 0, screen_w, screen_h,
            SRCCOPY,
        );

        SelectObject(mem_dc, old_obj);

        if !blt_ok.as_bool() {
            let _ = DeleteObject(HGDIOBJ(bmp.0 as *mut _));
            let _ = DeleteDC(mem_dc);
            ReleaseDC(HWND::default(), screen_dc);
            return Err("StretchBlt failed".into());
        }

        let bmi_header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: TARGET_W,
            biHeight: -TARGET_H, // negative = top-down row order
            biPlanes: 1,
            biBitCount: 24,      // BGR, no alpha → 25% less data than BGRA
            biCompression: 0,    // BI_RGB
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = bmi_header;

        let buf_size = (TARGET_W * TARGET_H * 3) as usize;
        let mut pixels = vec![0u8; buf_size];

        let lines = GetDIBits(
            mem_dc,
            bmp,
            0,
            TARGET_H as u32,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        );

        let _ = DeleteObject(HGDIOBJ(bmp.0 as *mut _));
        let _ = DeleteDC(mem_dc);
        ReleaseDC(HWND::default(), screen_dc);

        if lines == 0 {
            return Err("GetDIBits returned 0 lines".into());
        }

        // BGR → RGB: swap R and B in-place (single buffer, no allocation)
        for bgr in pixels.chunks_exact_mut(3) {
            bgr.swap(0, 2);
        }

        let img = image::RgbImage::from_raw(TARGET_W as u32, TARGET_H as u32, pixels)
            .ok_or("Failed to create RgbImage from raw buffer")?;

        let mut jpeg_buf = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_buf, jpeg_quality);
        encoder.encode_image(&img)?;

        Ok(jpeg_buf)
    }
}

/// Fallback for non-Windows: dummy gray image (compilation only).
#[cfg(not(windows))]
fn capture_screen_jpeg(jpeg_quality: u8) -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
    let img = image::RgbImage::from_fn(960, 540, |x, y| {
        let v = (128 + (x * 7 + y * 3) % 30) as u8;
        image::Rgb([v, v, v])
    });
    let mut buf = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, jpeg_quality);
    enc.encode_image(&image::DynamicImage::ImageRgb8(img))?;
    Ok(buf)
}

// ---------------------------------------------------------------------------
// 3. Time sync: GET /time
// ---------------------------------------------------------------------------

pub async fn fetch_hub_time(
    hub_url: &str,
) -> Result<f64, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("{}/time", hub_url.trim_end_matches('/'));
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();

    let client = reqwest::Client::new();
    let resp = client
        .get(&url)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await?;

    let after = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();

    if !resp.status().is_success() {
        return Err(format!("Time sync failed: {}", resp.status()).into());
    }

    #[derive(serde::Deserialize)]
    struct TimeResp {
        hub_time: f64,
    }

    let time_resp: TimeResp = resp.json().await?;

    // Estimate hub time at the midpoint of request round-trip
    let local_midpoint = (before + after) / 2.0;
    let offset = time_resp.hub_time - local_midpoint;

    Ok(offset)
}

// ---------------------------------------------------------------------------
// 4. Reports: POST /sessions/{id}/report
// ---------------------------------------------------------------------------

pub async fn send_report(
    hub_url: &str,
    session_id: &str,
    report: &ReportPayload,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let url = format!(
        "{}/sessions/{}/report",
        hub_url.trim_end_matches('/'),
        session_id
    );

    let client = reqwest::Client::new();
    let resp = client
        .post(&url)
        .json(report)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Report failed {status}: {body}").into());
    }

    Ok(())
}
