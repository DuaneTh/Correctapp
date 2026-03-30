<script lang="ts">
  import type { DisplayInfo } from './types';

  let { displayInfo = null }: { displayInfo: DisplayInfo | null } = $props();
</script>

{#if displayInfo?.mode === 'extended'}
  <div class="alert-banner">
    <span class="alert-icon">!</span>
    <span class="alert-text">
      MODE ETENDU DETECTE — {displayInfo.monitor_count} ecran(s) actif(s).
      Veuillez repasser en mode ecran unique ou miroir.
    </span>
  </div>
{/if}

<style>
  .alert-banner {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    z-index: 2000;
    background: #d32f2f;
    color: #fff;
    padding: 12px 24px;
    display: flex;
    align-items: center;
    gap: 12px;
    font-family: system-ui, sans-serif;
    font-size: 1rem;
    font-weight: 600;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.3);
    user-select: none;
  }

  .alert-icon {
    background: #fff;
    color: #d32f2f;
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
</style>
