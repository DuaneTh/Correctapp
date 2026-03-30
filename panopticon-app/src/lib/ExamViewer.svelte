<script lang="ts">
  let { url = '' }: { url: string } = $props();
  let loaded = $state(false);
</script>

{#if url}
  <div class="exam-container">
    {#if !loaded}
      <div class="loading-message">
        <h2>Chargement...</h2>
        <p>{url}</p>
      </div>
    {/if}
    <iframe
      src={url}
      title="Examen"
      class="exam-iframe"
      sandbox="allow-scripts allow-same-origin allow-forms allow-popups"
      onload={() => loaded = true}
    ></iframe>
  </div>
{:else}
  <div class="no-url">
    <h1>Panopticon MVP</h1>
    <p>Aucune URL d'examen configuree.</p>
  </div>
{/if}

<style>
  .exam-container {
    width: 100vw;
    height: 100vh;
    position: relative;
    background: #fff;
  }

  .exam-iframe {
    width: 100%;
    height: 100%;
    border: none;
  }

  .loading-message {
    position: absolute;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    color: #666;
    text-align: center;
    font-family: system-ui, sans-serif;
  }

  .no-url {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    height: 100vh;
    color: #888;
    font-family: system-ui, sans-serif;
  }
</style>
