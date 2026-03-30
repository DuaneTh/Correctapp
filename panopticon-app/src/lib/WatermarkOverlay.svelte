<script lang="ts">
  import { unpackPattern } from './watermark';

  let canvasEl: HTMLCanvasElement;
  let currentSlot = -1;

  export function renderPattern(packed: Uint8Array, slotIndex: number, alpha: number = 12) {
    if (slotIndex === currentSlot) return;
    currentSlot = slotIndex;

    const ctx = canvasEl?.getContext('2d', { willReadFrequently: false });
    if (!ctx) return;

    const imageData = unpackPattern(packed, alpha);
    ctx.putImageData(imageData, 0, 0);
  }
</script>

<canvas
  bind:this={canvasEl}
  width={480}
  height={270}
  class="watermark-canvas"
></canvas>

<style>
  .watermark-canvas {
    position: fixed;
    top: 0;
    left: 0;
    width: 100vw;
    height: 100vh;
    pointer-events: none;
    z-index: 1000;
    image-rendering: pixelated;
  }
</style>
