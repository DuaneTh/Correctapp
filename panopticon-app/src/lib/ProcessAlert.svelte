<script lang="ts">
  import type { ProcessScanResult } from './types';

  let { scanResult = null }: { scanResult: ProcessScanResult | null } = $props();

  let hasViolations = $derived(
    scanResult != null && (
      scanResult.forbidden_processes.length > 0 ||
      scanResult.vm_detected ||
      scanResult.rdp_session
    )
  );

  let processMessages = $derived.by(() => {
    if (!scanResult) return [];
    const msgs: string[] = [];

    // Group forbidden processes by category
    const byCategory = new Map<string, string[]>();
    for (const p of scanResult.forbidden_processes) {
      const list = byCategory.get(p.category) || [];
      list.push(p.name);
      byCategory.set(p.category, list);
    }

    const categoryLabels: Record<string, string> = {
      screen_recorder: 'LOGICIEL D\'ENREGISTREMENT DETECTE',
      screen_capture: 'OUTIL DE CAPTURE D\'ECRAN DETECTE',
      remote_desktop: 'LOGICIEL DE BUREAU A DISTANCE DETECTE',
      vm_tools: 'OUTILS DE MACHINE VIRTUELLE DETECTES',
    };

    for (const [cat, names] of byCategory) {
      const label = categoryLabels[cat] || 'LOGICIEL INTERDIT DETECTE';
      msgs.push(`${label} : ${names.join(', ')}`);
    }

    if (scanResult.vm_detected) {
      msgs.push(`MACHINE VIRTUELLE DETECTEE (${scanResult.vm_type || 'inconnue'})`);
    }

    if (scanResult.rdp_session) {
      msgs.push('SESSION BUREAU A DISTANCE DETECTEE');
    }

    return msgs;
  });
</script>

{#if hasViolations}
  <div class="process-alert">
    <div class="alert-header">
      <span class="alert-icon">!</span>
      <span class="alert-title">VIOLATION DE SECURITE</span>
    </div>
    {#each processMessages as msg}
      <div class="alert-line">{msg}</div>
    {/each}
    <div class="alert-instruction">
      Veuillez fermer ces logiciels pour continuer l'examen.
    </div>
  </div>
{/if}

<style>
  .process-alert {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    z-index: 2001;
    background: #b71c1c;
    color: #fff;
    padding: 12px 24px;
    font-family: system-ui, sans-serif;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.4);
    user-select: none;
  }

  .alert-header {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 8px;
  }

  .alert-icon {
    background: #fff;
    color: #b71c1c;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    font-weight: 900;
    font-size: 1.1rem;
    flex-shrink: 0;
  }

  .alert-title {
    font-size: 1.1rem;
    font-weight: 700;
    letter-spacing: 0.05em;
  }

  .alert-line {
    font-size: 0.95rem;
    font-weight: 600;
    padding: 2px 0 2px 40px;
  }

  .alert-instruction {
    font-size: 0.9rem;
    font-weight: 400;
    padding: 8px 0 0 40px;
    opacity: 0.9;
  }
</style>
