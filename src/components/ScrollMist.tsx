import { useEffect, useRef } from "react";

// Bake a translucent, folded plume once. Only the two planes move while scrolling.
function paintMist(canvas: HTMLCanvasElement) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const { width, height } = canvas;
  const image = ctx.createImageData(width, height);
  const field = new Float32Array(256 * 256);
  let seed = 29;
  for (let i = 0; i < field.length; i++) {
    seed = (seed * 16807) % 2147483647;
    field[i] = seed / 2147483647 - 0.5;
  }
  function noise(x: number, y: number) {
    const ix = Math.floor(x),
      iy = Math.floor(y);
    const dx = x - ix,
      dy = y - iy;
    const u = dx * dx * (3 - 2 * dx),
      v = dy * dy * (3 - 2 * dy);
    const i = ix + iy * 256;
    const a = field[i & 65535] * (1 - u) + field[(i + 1) & 65535] * u;
    const b = field[(i + 256) & 65535] * (1 - u) + field[(i + 257) & 65535] * u;
    return a * (1 - v) + b * v;
  }
  function turbulence(x: number, y: number) {
    return (
      noise(x, y) +
      0.47 * noise(x * 2.1, y * 2.1) +
      0.23 * noise(x * 4.4, y * 4.4) +
      0.1 * noise(x * 9, y * 9)
    );
  }
  for (let row = 0; row < height; row++) {
    for (let col = 0; col < width; col++) {
      const x = (col * 6) / width,
        y = (row * 2) / height - 1;
      const bend = turbulence(x, y * 1.4 + 17);
      const swirl = turbulence(x + bend, y * 2.2 + 4 + bend);
      const d = y + 0.65 * bend + 0.22 * swirl + 0.14 * Math.sin(2.7 * x);
      const fold = turbulence(x * 1.8 + swirl, d * 4 + 31);
      const wisp = Math.exp(-130 * (d + 0.28 * fold) ** 2);
      const haze = Math.exp(-10 * d * d);
      const density = (wisp * 0.55 + haze * (0.55 + fold)) * (1 - y * y) ** 2;
      const i = (row * width + col) * 4;
      image.data[i] = 133 + 28 * fold;
      image.data[i + 1] = 152 + 28 * fold;
      image.data[i + 2] = 190 + 28 * fold;
      image.data[i + 3] = 148 * density;
    }
  }
  ctx.putImageData(image, 0, 0);
}

export function ScrollMist() {
  const mist = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const motion = matchMedia("(prefers-reduced-motion: no-preference) and (min-height: 530px)");
    const [front, back] = mist.current!.querySelectorAll("canvas");
    let painted = false;
    function prepare() {
      if (painted || !motion.matches) return;
      paintMist(front);
      back.getContext("2d")?.drawImage(front, 0, 0);
      painted = true;
    }
    const id = requestAnimationFrame(prepare);
    motion.addEventListener("change", prepare);
    return () => {
      cancelAnimationFrame(id);
      motion.removeEventListener("change", prepare);
    };
  }, []);
  return (
    <div className="scroll-mist" aria-hidden="true" ref={mist}>
      <canvas width="800" height="320" />
      <canvas width="800" height="320" />
    </div>
  );
}
