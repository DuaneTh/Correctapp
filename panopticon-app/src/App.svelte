<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import ExamViewer from './lib/ExamViewer.svelte';
  import WatermarkOverlay from './lib/WatermarkOverlay.svelte';
  import DisplayAlert from './lib/DisplayAlert.svelte';
  import ProcessAlert from './lib/ProcessAlert.svelte';
  import type { DisplayInfo, ProcessScanResult } from './lib/types';

  // --- Configuration ---
  // In production these come from QR code / mDNS / config file.
  // For dev, hub runs on localhost:3000.
  const HUB_URL = 'http://localhost:3001';
  const STUDENT_ID = 'B00815051';
  const WATERMARK_ALPHA = 12;
  const DISPLAY_POLL_MS = 2000;
  const PROCESS_POLL_MS = 3000;
  const TIME_SYNC_MS = 60_000; // Re-sync clock every 60s

  // --- State ---
  type ConnectionState = 'disconnected' | 'connecting' | 'creating_session' | 'joining' | 'connected' | 'error';

  let connectionState: ConnectionState = $state('disconnected');
  let sessionId = $state('');
  let masterKeyHex = $state('');
  let sessionEpoch = $state(0);
  let timeOffset = $state(0); // hub_time - local_time
  let examUrl = $state('/login');
  let slotDurationMs = $state(1000);

  let displayInfo: DisplayInfo | null = $state(null);
  let watermarkOverlay: { renderPattern: (p: Uint8Array, s: number, a: number) => void } | undefined = $state();
  let processScanResult: ProcessScanResult | null = $state(null);
  let debugStatus = $state('Initialisation...');
  let currentSlot = $state(0);

  let slotTimer: ReturnType<typeof setInterval>;
  let displayTimer: ReturnType<typeof setInterval>;
  let processTimer: ReturnType<typeof setInterval>;
  let detectionTimer: ReturnType<typeof setInterval>;
  let reportTimer: ReturnType<typeof setInterval>;
  let timeSyncTimer: ReturnType<typeof setInterval>;

  // --- Slot calculation (synchronized with hub) ---
  function getSlotIndex(): number {
    const correctedTime = Date.now() / 1000 + timeOffset;
    return Math.floor(correctedTime - sessionEpoch);
  }

  // --- Watermark rendering ---
  async function updateWatermark() {
    if (!masterKeyHex) return;
    const slotIndex = getSlotIndex();
    currentSlot = slotIndex;
    try {
      const packed: number[] = await invoke('generate_pattern', {
        masterKeyHex,
        slotIndex,
      });
      watermarkOverlay?.renderPattern(new Uint8Array(packed), slotIndex, WATERMARK_ALPHA);
    } catch (err) {
      debugStatus = `Erreur pattern: ${err}`;
    }
  }

  // --- Display monitoring ---
  let mirrorForced = false;

  async function pollDisplay() {
    try {
      displayInfo = await invoke('detect_display_mode');
      if (displayInfo?.mode === 'extended' && !mirrorForced) {
        mirrorForced = true;
        debugStatus = `Tentative force miroir...`;
        try {
          await invoke('force_mirror_mode');
          debugStatus = `Mode miroir forcé OK ! Re-détection dans 3s...`;
          setTimeout(async () => {
            mirrorForced = false;
            await pollDisplay();
          }, 3000);
        } catch (err) {
          debugStatus = `Erreur force_mirror: ${err}`;
          setTimeout(() => { mirrorForced = false; }, 10000);
        }
      }
    } catch (err) {
      console.error('detect_display_mode failed:', err);
    }
  }

  // --- Process monitoring ---
  async function pollProcesses() {
    try {
      processScanResult = await invoke('scan_processes');
      if (processScanResult && processScanResult.forbidden_processes.length > 0) {
        await invoke('kill_forbidden_processes');
        processScanResult = await invoke('scan_processes');
      }
    } catch (err) {
      console.error('scan_processes failed:', err);
    }
  }

  // --- Clock re-sync (compensates drift over long exams) ---
  async function syncTime() {
    try {
      const newOffset: number = await invoke('sync_time', { hubUrl: HUB_URL });
      const drift = Math.abs(newOffset - timeOffset);
      if (drift > 0.1) {
        console.log(`[time-sync] offset updated: ${timeOffset.toFixed(3)}s → ${newOffset.toFixed(3)}s (drift=${drift.toFixed(3)}s)`);
        timeOffset = newOffset;
      }
    } catch (err) {
      console.warn('Time sync failed:', err);
    }
  }

  // --- Send report to hub ---
  async function sendReport() {
    if (!sessionId || connectionState !== 'connected') return;
    try {
      await invoke('send_report', {
        hubUrl: HUB_URL,
        sessionId,
        report: {
          forbidden_processes: processScanResult?.forbidden_processes ?? [],
          display_mode: displayInfo?.mode ?? 'unknown',
          monitor_count: displayInfo?.monitor_count ?? 1,
          vm_detected: processScanResult?.vm_detected ?? false,
          rdp_session: processScanResult?.rdp_session ?? false,
        },
      });
    } catch (err) {
      console.error('send_report failed:', err);
    }
  }

  // --- Poll detection results from hub (received via WebSocket, stored in Rust state) ---
  async function pollDetection() {
    try {
      const result = await invoke('get_latest_detection');
      if (result) {
        const r = result as { ratio: number; detected: boolean; slot_index: number };
        const status = r.detected ? '✅' : '🔴';
        debugStatus = `${status} Slot ${currentSlot} | ratio: ${r.ratio.toFixed(4)} | display: ${displayInfo?.mode ?? '?'} (${displayInfo?.monitor_count ?? '?'} écrans)`;
      }
    } catch (_) {
      // No detection yet, that's fine
    }
  }

  // --- Hub connection sequence ---
  async function connectToHub() {
    connectionState = 'connecting';
    debugStatus = 'Connexion au hub...';

    try {
      // Step 1: Create a dev session on the hub (in production, the session already exists)
      connectionState = 'creating_session';
      debugStatus = 'Création session dev...';

      sessionId = await invoke('create_dev_session', { hubUrl: HUB_URL }) as string;

      debugStatus = `Session ${sessionId.substring(0, 8)}... créée. Joining...`;

      // Step 2: Join the session (handshake)
      connectionState = 'joining';
      const joinResp = await invoke('connect_to_hub', {
        hubUrl: HUB_URL,
        sessionId,
        studentId: STUDENT_ID,
      }) as {
        master_key_hex: string;
        session_epoch: number;
        exam_url: string;
        hub_time: number;
        slot_duration_ms: number;
      };

      masterKeyHex = joinResp.master_key_hex;
      sessionEpoch = joinResp.session_epoch;
      examUrl = joinResp.exam_url;
      slotDurationMs = joinResp.slot_duration_ms;

      // Calculate time offset for slot synchronization
      timeOffset = joinResp.hub_time - Date.now() / 1000;

      debugStatus = `Key: ${masterKeyHex.substring(0, 16)}... | epoch: ${sessionEpoch} | offset: ${timeOffset.toFixed(3)}s`;

      // Step 3: Start capture loop (WebSocket)
      await invoke('start_capture_loop', {
        hubUrl: HUB_URL,
        sessionId,
      });

      connectionState = 'connected';
      debugStatus = `Connecté au hub. Slot ${getSlotIndex()}`;

    } catch (err) {
      connectionState = 'error';
      debugStatus = `Erreur connexion: ${err}`;
      console.error('Hub connection failed:', err);
    }
  }

  // --- Quit confirmation flow ---
  let quitPending = $state(false);
  let quitCountdown = $state(0);
  let quitCountdownTimer: ReturnType<typeof setInterval> | null = null;

  function requestQuit() {
    if (quitPending) return;
    quitPending = true;
    quitCountdown = 3;
    quitCountdownTimer = setInterval(() => {
      quitCountdown--;
      if (quitCountdown <= 0) {
        if (quitCountdownTimer) clearInterval(quitCountdownTimer);
        quitCountdownTimer = null;
        quitApp();
      }
    }, 1000);
  }

  function cancelQuit() {
    quitPending = false;
    quitCountdown = 0;
    if (quitCountdownTimer) {
      clearInterval(quitCountdownTimer);
      quitCountdownTimer = null;
    }
    invoke('cancel_quit');
  }

  // Poll for quit requests from the kiosk hook (Ctrl+Shift+Q at OS level)
  async function pollQuitRequest() {
    try {
      const requested: boolean = await invoke('is_quit_requested');
      if (requested && !quitPending) {
        requestQuit();
      }
    } catch (_) {}
  }

  // --- Lockdown: block keyboard shortcuts at DOM level ---
  function handleKeydown(e: KeyboardEvent) {
    const ctrl = e.ctrlKey || e.metaKey;

    // Emergency exit: Ctrl+Shift+Q (DOM level — triggers confirmation)
    if (ctrl && e.shiftKey && e.key.toLowerCase() === 'q') {
      e.preventDefault();
      requestQuit();
      return;
    }

    // If quit confirmation is showing, Escape cancels it
    if (quitPending && e.key === 'Escape') {
      e.preventDefault();
      cancelQuit();
      return;
    }

    if (ctrl && ['c', 'v', 'x', 'a', 's', 'p'].includes(e.key.toLowerCase())) {
      e.preventDefault();
      return;
    }
    if ((ctrl && e.shiftKey && e.key.toLowerCase() === 'i') || e.key === 'F12') {
      e.preventDefault();
      return;
    }
    if (e.key === 'F11') { e.preventDefault(); return; }
    if (e.altKey && e.key === 'F4') { e.preventDefault(); return; }
    if (e.key === 'PrintScreen') { e.preventDefault(); return; }
    if (e.key === 'Meta' || e.key === 'OS') { e.preventDefault(); return; }
  }

  function blockClipboard(e: Event) { e.preventDefault(); }
  function blockContextMenu(e: Event) { e.preventDefault(); }

  async function quitApp() {
    // Best-effort: send a final report before exiting
    try {
      if (sessionId) {
        await invoke('send_report', {
          hubUrl: HUB_URL,
          sessionId,
          report: {
            forbidden_processes: [],
            display_mode: 'quit',
            monitor_count: displayInfo?.monitor_count ?? 1,
            vm_detected: false,
            rdp_session: false,
          },
        });
      }
    } catch (_) {}
    await invoke('quit_exam');
  }

  // --- Lifecycle ---
  onMount(async () => {
    // Lockdown
    const appWindow = getCurrentWindow();
    await appWindow.setFullscreen(true);
    await appWindow.setAlwaysOnTop(true);

    window.addEventListener('keydown', handleKeydown, true);
    window.addEventListener('copy', blockClipboard, true);
    window.addEventListener('cut', blockClipboard, true);
    window.addEventListener('paste', blockClipboard, true);
    window.addEventListener('contextmenu', blockContextMenu, true);

    // Connect to hub
    await connectToHub();

    if (connectionState === 'connected') {
      // Start watermark rendering
      await updateWatermark();
      slotTimer = setInterval(updateWatermark, slotDurationMs);

      // Start monitoring
      await pollDisplay();
      await pollProcesses();
      displayTimer = setInterval(pollDisplay, DISPLAY_POLL_MS);
      processTimer = setInterval(pollProcesses, PROCESS_POLL_MS);

      // Poll detection results + send reports
      detectionTimer = setInterval(pollDetection, 1000);
      reportTimer = setInterval(sendReport, PROCESS_POLL_MS);

      // Periodic clock re-sync to compensate drift over long exams
      timeSyncTimer = setInterval(syncTime, TIME_SYNC_MS);
    }

    // Always poll for kiosk hook quit requests (even if not connected,
    // Ctrl+Shift+Q should still work as escape hatch)
    setInterval(pollQuitRequest, 500);
  });

  onDestroy(() => {
    if (slotTimer) clearInterval(slotTimer);
    if (displayTimer) clearInterval(displayTimer);
    if (processTimer) clearInterval(processTimer);
    if (detectionTimer) clearInterval(detectionTimer);
    if (reportTimer) clearInterval(reportTimer);
    if (timeSyncTimer) clearInterval(timeSyncTimer);
    window.removeEventListener('keydown', handleKeydown, true);
    window.removeEventListener('copy', blockClipboard, true);
    window.removeEventListener('cut', blockClipboard, true);
    window.removeEventListener('paste', blockClipboard, true);
    window.removeEventListener('contextmenu', blockContextMenu, true);
  });
</script>

<div class="debug-bar">
  <span class="status" class:error={connectionState === 'error'} class:ok={connectionState === 'connected'}>
    {#if connectionState !== 'connected' && connectionState !== 'error'}
      ⏳
    {/if}
    {debugStatus}
  </span>
  <span class="session-tag">
    {#if sessionId}
      {sessionId.substring(0, 8)}
    {:else}
      —
    {/if}
  </span>
  <button class="quit-btn" onclick={requestQuit}>Quitter l'examen</button>
</div>
{#if quitPending}
  <div class="quit-overlay">
    <div class="quit-dialog">
      <h2>Quitter l'examen ?</h2>
      <p>Fermeture dans <strong>{quitCountdown}</strong> seconde{quitCountdown > 1 ? 's' : ''}...</p>
      <button class="cancel-btn" onclick={cancelQuit}>Annuler (Echap)</button>
    </div>
  </div>
{/if}
<ExamViewer url={examUrl} />
<WatermarkOverlay bind:this={watermarkOverlay} />
<DisplayAlert {displayInfo} />
<ProcessAlert scanResult={processScanResult} />

<style>
  .debug-bar {
    position: fixed;
    bottom: 0;
    left: 0;
    right: 0;
    background: rgba(0, 0, 0, 0.8);
    color: #0f0;
    font-family: monospace;
    font-size: 12px;
    padding: 4px 8px;
    z-index: 3000;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .status {
    flex: 1;
  }

  .status.error {
    color: #f44;
  }

  .status.ok {
    color: #0f0;
  }

  .session-tag {
    color: #888;
    font-size: 10px;
  }

  .quit-btn {
    background: #c00;
    color: #fff;
    border: none;
    padding: 2px 12px;
    font-family: monospace;
    font-size: 12px;
    cursor: pointer;
    border-radius: 3px;
    pointer-events: auto;
  }

  .quit-btn:hover {
    background: #f00;
  }

  .quit-overlay {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    background: rgba(0, 0, 0, 0.85);
    z-index: 5000;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .quit-dialog {
    background: #1a1a1a;
    border: 2px solid #c00;
    border-radius: 12px;
    padding: 32px 48px;
    text-align: center;
    color: #fff;
    font-family: system-ui, sans-serif;
  }

  .quit-dialog h2 {
    margin: 0 0 12px;
    color: #f44;
  }

  .quit-dialog p {
    margin: 0 0 24px;
    font-size: 18px;
  }

  .cancel-btn {
    background: #333;
    color: #fff;
    border: 1px solid #666;
    padding: 8px 32px;
    font-size: 16px;
    border-radius: 6px;
    cursor: pointer;
  }

  .cancel-btn:hover {
    background: #444;
    border-color: #888;
  }
</style>
