# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

Panopticon is an exam proctoring system that uses a hardware dongle to capture the GPU video signal and verify a dynamic invisible watermark embedded in the exam display. The repo contains:

- `panopticon_v6.py` — Python prototype simulating the full pipeline (watermark generation, detection, live monitoring, display mode detection)
- `panopticon-app/` — Tauri 2 desktop app (Rust backend + Svelte 5 frontend) that displays exams fullscreen with a dynamic spread-spectrum watermark overlay
- `PROTOCOL.md` — Specification of the app↔hub communication protocol

## Two-Repo Architecture

The project is split across two sibling directories:

- **`test/`** (this repo) — The student app (Tauri). Runs on the student's PC.
- **`hub/`** (sibling) — The hub server (Rust/axum). Runs on a local server in the exam room.

The two share the `panopticon-crypto` crate (source of truth in `hub/panopticon-hub/crates/panopticon-crypto/`). The app references it via relative path in Cargo.toml.

### How they communicate (implemented 30 mars 2026)

```
Student PC (app Tauri)              Hub (axum server, localhost:3001)
         |                                    |
         |  POST /sessions/dev                |   [Dev only] Create test session
         |  --------------------------------->|
         |  { session_id, server_secret }     |
         |  <---------------------------------|
         |                                    |
         |  POST /sessions/{id}/join          |   Handshake: get master_key + config
         |  { student_id, app_version, os }   |
         |  --------------------------------->|
         |  { master_key_hex, session_epoch,  |
         |    exam_url, hub_time, ... }       |
         |  <---------------------------------|
         |                                    |
         |  WS /ws/capture/{session_id}       |   Captures: JPEG 960x540 Q95/sec
         |  [Binary: JPEG frame] ============>|
         |  [JSON: detection result] <========|
         |                                    |
         |  POST /sessions/{id}/report        |   Soft signals every 3s
         |  { display_mode, processes, ... }  |
         |  --------------------------------->|
```

### Current mode: mono-PC simulation

Both the hub and the app run on the SAME machine (localhost). In dev mode (`DEV_MODE=1`, set by `dev.bat`), `WDA_EXCLUDEFROMCAPTURE` is disabled so GDI screen capture sees the Tauri window with its watermark overlay. The app captures the screen including the visible watermark → sends it to the hub → hub detects the watermark → calibration succeeds. This tests the full pipeline end-to-end (overlay rendering → GDI capture → JPEG encoding → hub detection).

In production, `WDA_EXCLUDEFROMCAPTURE` is enabled (window invisible to screen capture tools), and the hardware dongle captures the HDMI/DP signal directly.

To test anomaly detection:
- Open a window on top of the app → watermark partially covered → ratio drops → alert
- Send a static JPEG → after 1s the slot changes → ratio drops to ~0 → alert

**Hard limit (requires hardware):** The 98% detection threshold is calibrated for software JPEG compression (Pillow/image-rs). Real dongle hardware (MS2109) introduces its own compression artifacts. The threshold must be recalibrated on real hardware → this is when you need to buy the Orange Pi + MS2109 (~30€).

## Build Environment (ARM64 Windows)

This machine is ARM64 Windows but **ARM64 native MSVC libs are not installed**. The x64 toolchain must be used via environment variable workarounds. Two batch scripts handle this:

- `panopticon-app/dev.bat` — sets MSVC env vars and runs `npm run tauri dev`
- `panopticon-app/build.bat` — sets MSVC env vars and runs `npx tauri build`

**Critical env vars** (set by dev.bat/build.bat):
- `RUSTUP_TOOLCHAIN=stable-x86_64-pc-windows-msvc`
- `LIB` / `INCLUDE` / `PATH` must point to MSVC x64 libs (version 14.44.35207) and Windows SDK 10.0.26100.0
- Git's `/usr/bin/link.exe` shadows the MSVC linker — the batch files prepend MSVC bin to PATH to fix this

**Always use `dev.bat` or `build.bat`** instead of running `npm run tauri dev` or `npx tauri build` directly.

## Commands

### Hub (hub/panopticon-hub/)
```bash
# Start the hub server (listens on 0.0.0.0:3000)
cargo run -p panopticon-hub

# Run crypto tests
cargo test -p panopticon-crypto

# Run detection tests
cargo test -p panopticon-hub
```

### Tauri App (test/panopticon-app/)
```bash
# Development (from panopticon-app/)
.\dev.bat                    # Dev mode with hot reload (Vite on :1420)
.\build.bat                  # Production build

# Frontend only (no Rust)
npm run dev                  # Vite dev server on :1420
npm run build                # Vite production build

# Rust tests (must set env vars first, or run from dev.bat context)
cargo test --manifest-path src-tauri/Cargo.toml
```

### Dev workflow (mono-PC)
```bash
# Terminal 1: start the hub
cd hub/panopticon-hub
cargo run -p panopticon-hub

# Terminal 2: start the app (connects to hub on localhost:3001)
cd test/panopticon-app
.\dev.bat
```

### Python Prototype
```bash
pip install Pillow mss numpy scipy    # Dependencies (NumPy >= 1.17)
python panopticon_v6.py test          # Synthetic test (in-memory, includes screenshot attack + display info)
python panopticon_v6.py visual        # Generate watermarked images for visual inspection
python panopticon_v6.py display       # Show dynamic watermark fullscreen on external display
python panopticon_v6.py live          # Live monitoring of external display (watermark + extended mode detection)
```

## Architecture

### App↔Hub Protocol (v1 — 30 mars 2026)

See `PROTOCOL.md` for full specification. Summary:

1. **Handshake** (`POST /sessions/{id}/join`): App sends student_id, receives master_key_hex + session_epoch + exam_url + hub_time. The time offset (hub_time - local_time) is used to synchronize slot indices.

2. **Capture stream** (`WS /ws/capture/{session_id}`): App sends binary JPEG frames (960×540) with adaptive quality. Hub responds with JSON detection results including `capture_mode` ("normal" or "alert"). Normal mode: Q80, ~1fps. Alert mode: Q95, ~2fps. Hub stores alert frames as evidence (max 200/session).

3. **Reports** (`POST /sessions/{id}/report`): App sends soft signals every 3s (display mode, processes, VM detection).

### Shared Crypto (panopticon-crypto crate)

Single source of truth: `hub/panopticon-hub/crates/panopticon-crypto/src/lib.rs`.
The app references it via: `panopticon-crypto = { path = "../../../hub/panopticon-hub/crates/panopticon-crypto" }`.

**⚠️ Parameter order:** The shared crate's `derive_master_key(server_secret, session_id)` takes server_secret first. The app's old local crypto.rs (now .bak) had them reversed. Always use the shared crate.

Key functions:
- `derive_master_key(server_secret, session_id) → [u8; 32]` — HKDF-SHA256
- `generate_pattern_packed(master_key, slot_index) → Vec<u8>` — 16,200 bytes (129,600 bits = 480×270 base resolution)
- `generate_pattern(master_key, slot_index) → Vec<f32>` — unpacked +1.0/-1.0 at 480×270
- `expand_pattern(base) → Vec<f32>` — 2×2 replication to 960×540
- `pattern_dimensions() → (960, 540)` — full capture resolution
- `pattern_base_dimensions() → (480, 270)` — base pattern resolution

### Tauri App — Frontend/Backend Split

**Rust backend** (`panopticon-app/src-tauri/src/`):
- `lib.rs` — Entry point with three code paths: (1) `DEV_MODE=1` → skip secure desktop entirely, run on normal user desktop (so windows can overlay for anomaly testing); (2) `--secure-desktop` flag → child process on secure desktop, runs Tauri app; (3) default → parent creates secure desktop via `CreateDesktopW` and re-launches itself. Manages `AppNetworkState`.
- `network.rs` — **NEW (30 mars 2026)** Hub communication: HTTP handshake (`join_session`), WebSocket capture loop (`start_capture_loop`), HTTP reports (`send_report`), clock sync (`fetch_hub_time` — round-trip midpoint estimation). Includes `AppNetworkState` (shared between Tauri commands) with latest detection result, capture loop status, and adaptive `capture_mode`. Screen capture uses Win32 GDI `StretchBlt` (HALFTONE mode) to capture + downscale to 960×540 in one call, then `GetDIBits` for 24-bit BGR pixels, converted to RGB in-place. WebSocket reconnect with exponential backoff (1s → 30s). Non-Windows fallback emits a dummy gray image.
- `commands.rs` — Tauri command handlers: `connect_to_hub`, `start_capture_loop`, `send_report`, `get_latest_detection`, `generate_pattern`, `detect_display_mode`, `force_mirror_mode`, `install_kiosk_hook`, `uninstall_kiosk_hook`, `scan_processes`, `set_capture_protection`, `kill_forbidden_processes`, `quit_exam`, `sync_time`, `is_quit_requested`, `cancel_quit`.
- `focus.rs` — Secure desktop isolation via `CreateDesktopW`.
- `kiosk.rs` — Low-level keyboard hook blocks Alt+Tab, Win key, etc. Emergency exit: Ctrl+Shift+Q with confirmation (AtomicBool `QUIT_REQUESTED` + 5s fallback timer). Frontend polls via `is_quit_requested()` and can cancel via `clear_quit_request()`.
- `display.rs` — Windows CCD API for display topology detection.
- `process.rs` — Process scan, VM detection, RDP detection, auto-kill.
- `crypto.rs.bak` — **DEPRECATED** Old local crypto, kept for reference. Replaced by shared panopticon-crypto crate.

**Svelte frontend** (`panopticon-app/src/`):
- `App.svelte` — Main orchestrator. **Updated (30 mars 2026)**: Now connects to the hub at startup (creates dev session → joins → starts capture loop). Derives slot indices from hub-synchronized time. Polls detection results from Rust state. Sends reports every 3s. Periodic clock resync every 60s (corrects drift > 0.1s). Quit confirmation flow: 3s countdown overlay with cancel (Escape key), sends final report with `display_mode: 'quit'` before exit.
- `lib/watermark.ts` — **Updated (30 mars 2026)** `unpackPattern()`: unpacks 16,200 bytes into 480×270 ImageData (super-pixel format).
- `lib/WatermarkOverlay.svelte` — **Updated (30 mars 2026)** Fixed fullscreen canvas (480×270, CSS-stretched with `image-rendering: pixelated` for crisp 2×2 blocks).
- `lib/ExamViewer.svelte` — Fullscreen iframe loading the exam URL. **Updated:** sandboxed (`allow-scripts allow-same-origin allow-forms allow-popups`) to prevent exam XSS from reaching Tauri IPC.
- `lib/DisplayAlert.svelte` — Red banner warning for extended display mode.
- `lib/ProcessAlert.svelte` — Alert for forbidden processes.
- `lib/types.ts` — TypeScript interfaces.

### Hub Architecture

**Rust backend** (`hub/panopticon-hub/crates/panopticon-hub/src/`):
- `main.rs` — Axum server on port 3001. Routes use `Router::nest("/sessions", ...)` to avoid path-parameter conflicts. WebSocket routes for capture and dashboard. Serves dashboard HTML via `GET /dashboard`. Alert frame endpoints: `GET /sessions/:id/alerts` (JSON metadata), `GET /sessions/:id/alerts/:index` (raw JPEG). **Important:** axum 0.7.x path parameters use `:id` syntax, NOT `{id}` (brace syntax requires axum 0.8+).
- `session.rs` — Session state, create/list/get/join handlers. **Updated (30 mars 2026)**: Added `join_session` (returns master_key to app) and `create_dev_session` (synthetic exam image for testing without multipart upload).
- `capture.rs` — **Updated (30 mars 2026)** WebSocket handler: receives JPEG frames, runs detection (now using adaptive matched-filter + block scores), returns results with `capture_mode` + block data, handles calibration (now with block samples + statistical threshold). Stores alert frames as evidence. Caches both global and per-block perfect scores. Rolling buffer on capture_events (max 500).
- `detection.rs` — **Upgraded (30 mars 2026)** Watermark correlation engine v2: matched-filter adaptive correlation (luminance-aware), statistical threshold (mean−3σ), block-based spatial detection (8×6 grid). `CapturedResiduals` stores residuals + local means, reused for 3 slot correlations. `apply_watermark` now uses the real browser alpha-compositing model. `compute_perfect_block_scores` provides per-block reference values.
- `dashboard.rs` — WebSocket for real-time dashboard events. `DashboardEvent::Capture` now includes `jpeg_b64` (base64 JPEG for live preview).
- `dashboard.html` — Standalone supervisor dashboard (served via `GET /dashboard`). Shows: live capture feed, global ratio display, ratio timeline chart, 8×6 block heat map, calibration/alert/normal mode status, soft signals (display mode, VM, RDP, processes), clickable alert journal with modal viewer (screenshot + per-alert heatmap + keyboard nav), purge button. Connects via `WS /ws/dashboard/:session_id`. Alert frames loaded from `GET /sessions/:id/alerts` and displayed as JPEG from `GET /sessions/:id/alerts/:index`.
- `reports.rs` — Receives and stores soft-signal reports from apps.

### Crypto Flow
1. `derive_master_key(server_secret, session_id)` → 32-byte master key via HKDF-SHA256
2. `generate_pattern_packed(master_key, slot_index)` → HMAC(master_key, slot_index) → slot_key → HMAC counter mode (507 blocks × 32 bytes) → truncate to 16,200 bytes (480×270 bits at base resolution)
3. Frontend unpacks bits into 480×270 canvas ImageData with low alpha (12), CSS-stretched to fullscreen with `image-rendering: pixelated` → each logical pixel renders as a crisp 2×2 block on screen
4. Pattern rotates every second (slot = elapsed time since session epoch)
5. Hub detection: downsample capture from 960×540 to 480×270 (2×2 average) → correlate at base resolution using matched-filter adaptive template
6. `expand_pattern(base)` replicates 480×270 → 960×540 for perfect-score computation (watermark applied at full res before JPEG simulation)

### Watermark Detection (Hub) — v2 (30 mars 2026)

**Matched-filter correlation** (replaces flat ±1 pattern correlation):
Instead of multiplying residuals by a flat ±1 pattern, the template uses the *expected watermark delta* from the browser's alpha-compositing model:
- bit=1 (white overlay at α=12): δ = α·(255−bg)/255
- bit=0 (black overlay at α=12): δ = −α·bg/255
This is optimal in the maximum-likelihood sense — mid-tone pixels (where signal is strongest) automatically get more weight, while extreme luminances (where the signal clips) contribute less. This significantly improves the ratio (from ~0.6 to ~0.85+).

**Statistical threshold** (replaces fixed 98% factor):
Calibration now computes mean − 3σ from 20 samples, floored at 90% of mean. This adapts to each student's actual setup variance (screen, GPU, JPEG quality) instead of a one-size-fits-all factor.

**Block-based spatial detection** (8×6 grid = 48 blocks):
Each frame produces per-block ratios alongside the global ratio. Blocks are calibrated independently (per-block mean and threshold from calibration samples). When a window partially covers the screen, the blocks under it drop below their threshold while surrounding blocks remain normal. The dashboard can display a heat map of block-level anomalies.

Detection pipeline: `CapturedResiduals` pre-computes box filter + residuals + local means once per frame, then correlates against 3 candidate patterns (current ±1 slot). Each correlation uses the adaptive matched-filter template. Block scores are computed in the same pass. Perfect scores use the real alpha-compositing model (`apply_watermark` with α=12) instead of the old uniform ±6 amplitude.

## Conventions

- Rust crypto must produce identical output to the Python prototype (test vector: master_key starts with `033720d710335d3c` for session `exam-info-2026-03-27-amphi-A` with secret `kT9#mZqL!7xPvR2w@nBcYs4FgHjKdE8u`)
- Super-pixel: pattern is 480×270 base resolution (129,600 bits = 16,200 packed bytes), each value covers a 2×2 pixel block on the 960×540 display. Captures are 960×540 JPEG, downsampled to 480×270 for detection.
- HMAC counter mode uses big-endian u64 for both slot_index and counter values
- Salt string `"panopticon-v4-wm-extract"` is kept for cross-version compatibility despite the version number
- Display topology detection is Windows-only; other platforms return stubs
- UI text is in French (exam-facing application)
- Hub listens on `0.0.0.0:3001` (port 3000 is used by the exam site Correcta)
- All captures are 960×540 JPEG Q95

### Security Hardening (30 mars 2026)

- **CSP tightened** in `tauri.conf.json`: removed `unsafe-eval` from script-src, added `ws: wss:` to connect-src for WebSocket support.
- **Iframe sandbox**: ExamViewer iframe uses `sandbox="allow-scripts allow-same-origin allow-forms allow-popups"` — prevents exam page XSS from invoking Tauri IPC commands.
- **Quit confirmation**: Ctrl+Shift+Q no longer kills the process instantly. It sets an AtomicBool flag, frontend shows a 3s countdown overlay, sends a final report to hub, then exits. 5s hard-exit fallback if frontend is unresponsive.

### Hardware Architecture (v8 — 30 mars 2026)

See `hub/Panopticon_v7.md` for the full revised architecture. Key points: dongle = Orange Pi + MS2109 + ATECC608B, app acts as opaque relay (never sees master_key), dongle signs every frame. Nothing is locked — all decisions are revisable.

## Known Gotchas

- **Slot index convention:** Both the app and the hub MUST compute slot indices the same way: `slot = floor(now - session_epoch)` (seconds since session creation). A mismatch (e.g. app uses relative time, hub uses absolute Unix timestamp) means they generate different patterns → correlation = 0 → calibration fails.
- **axum route syntax:** Use `:id` (colon) not `{id}` (braces) for path parameters. Brace syntax silently fails (routes compile but return 404).
- **axum route conflicts:** Use `Router::nest()` to group session routes under `/sessions`. Flat routes with mixed literal (`/sessions/dev`) and parameterized (`/sessions/:id/join`) paths can conflict.
- **Vite hot-reload:** Creates multiple Tauri instances → multiple dev sessions + joins. Normal in dev; the last one wins. Also interrupts WebSocket before calibration completes (20 samples). Don't touch source files during calibration, or use `build.bat`.
- **Screen capture perf:** Fixed by `profile.dev.package."*".opt-level = 2` in Cargo.toml (deps optimized in dev mode), bulk BGRA→RGB via `chunks_exact` + `from_raw`, and `spawn_blocking` for the GDI calls.
- **WDA_EXCLUDEFROMCAPTURE vs mono-PC simulation:** `set_capture_protection` makes our window invisible to GDI screen capture. If enabled during mono-PC simulation, `capture_screen_jpeg` captures a black rectangle → detection fails. Must be disabled in simulation mode. In production the dongle captures HDMI, so this doesn't apply.
- **WebSocket auto-reconnect:** The capture loop retries with exponential backoff (1s → 2s → 4s → ... → 30s max). Backoff resets on successful connect.
- **Calibration needs watermark in captures:** Without the watermark, `ref_score = 0.0 < floor 0.075` and calibration rejects. In dev mode (`DEV_MODE=1`, set by `dev.bat`), `WDA_EXCLUDEFROMCAPTURE` is disabled so GDI captures include the Tauri window with its watermark overlay. The hub resets calibration on failure (clears ratios) to retry with fresh samples.
- **DEV_MODE env var:** `dev.bat` sets `DEV_MODE=1`. `lib.rs` checks this to: (1) skip secure desktop creation (run on normal user desktop), (2) skip kiosk hook, (3) skip capture protection, (4) skip hide_other_windows. This enables Alt+Tab and window overlaying for anomaly detection testing. `build.bat` does NOT set it → full lockdown.
- **MSVC linker:** Always use `dev.bat`/`build.bat`. Direct `cargo run` fails because ARM64 Windows needs explicit x64 MSVC env vars.
- **Clock resync:** App polls `GET /time` every 60s and recalculates the hub↔local offset. Only updates if drift exceeds 0.1s to avoid jitter. If the hub is unreachable, the last known offset is kept.

## What works without hardware (mono-PC simulation)

- ✅ Full protocol: handshake → capture stream → reports → dashboard
- ✅ Watermark generation and overlay rendering
- ✅ Hub-side detection (correlation, calibration, slot tolerance)
- ✅ Display mode detection + auto-force mirror
- ✅ Process scanning + auto-kill
- ✅ Kiosk mode + secure desktop
- ✅ Screenshot attack detection (slot mismatch after 1s)
- ✅ Window overlay detection (watermark coverage drops)

## What requires hardware

- ⬜ MS2109 capture card JPEG compression characteristics → need to recalibrate 98% threshold
- ⬜ Real HDMI/DP signal capture timing → validate slot synchronization
- ⬜ EDID cloning in hardware → validate mirror-by-default
- ⬜ Dongle ↔ app USB communication channel
- ⬜ Orange Pi Zero 2W performance under sustained capture load
