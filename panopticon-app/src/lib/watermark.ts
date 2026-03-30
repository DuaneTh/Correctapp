/**
 * Super-pixel watermark: 480×270 base resolution, CSS-stretched to fullscreen.
 *
 * Each bit in the packed pattern maps to one pixel at 480×270. The CSS
 * `image-rendering: pixelated` on the canvas ensures nearest-neighbour
 * upscaling, so each logical pixel renders as a crisp 2×2+ block on screen.
 *
 * This makes the watermark survive JPEG compression much better: JPEG's 8×8
 * DCT blocks see coherent 2×2 regions instead of per-pixel random noise,
 * preserving more energy in the lower frequency bins.
 */

const WIDTH = 480;
const HEIGHT = 270;

/**
 * Unpack a packed bit array (16,200 bytes = 129,600 bits) into an ImageData.
 *
 * Each bit: 1 = white at alpha, 0 = black at alpha.
 * This gives pattern +1 (lighten) / -1 (darken) when composited over content.
 *
 * Alpha=12 yields roughly +/-6 delta on mid-tone backgrounds.
 */
export function unpackPattern(
  packed: Uint8Array,
  alpha: number = 12
): ImageData {
  const data = new Uint8Array(WIDTH * HEIGHT * 4);
  let pixelIndex = 0;

  for (let byteIdx = 0; byteIdx < packed.length && pixelIndex < WIDTH * HEIGHT; byteIdx++) {
    const byte = packed[byteIdx];
    for (let bit = 7; bit >= 0 && pixelIndex < WIDTH * HEIGHT; bit--) {
      const isOne = (byte >> bit) & 1;
      const offset = pixelIndex * 4;
      if (isOne) {
        // white pixel at given alpha -> lightens the background (+pattern)
        data[offset] = 255;
        data[offset + 1] = 255;
        data[offset + 2] = 255;
      } else {
        // black pixel at given alpha -> darkens the background (-pattern)
        data[offset] = 0;
        data[offset + 1] = 0;
        data[offset + 2] = 0;
      }
      data[offset + 3] = alpha;
      pixelIndex++;
    }
  }

  return new ImageData(new Uint8ClampedArray(data.buffer), WIDTH, HEIGHT);
}
