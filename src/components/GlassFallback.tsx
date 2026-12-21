import { useEffect, useRef } from "react";

// Transparent glass slivers for browsers without a WebGPU adapter.
// Draw each depth plane once, then move the planes on the compositor.
function draw(canvas: HTMLCanvasElement, level: number) {
  const width = canvas.clientWidth,
    height = canvas.clientHeight;
  const dpr = Math.min(1.5, window.devicePixelRatio);
  canvas.width = width * dpr;
  canvas.height = height * dpr;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.scale(dpr, dpr);
  let seed = 1337 + level;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  if (level === 0) {
    ctx.fillStyle = "#48557555";
    for (let x = 40; x < width; x += 180) {
      for (let y = 65; y < height; y += 155) {
        ctx.fillRect(x - 3, y, 7, 1);
        ctx.fillRect(x, y - 3, 1, 7);
      }
    }
  }
  const count = Math.round(Math.min(width, 1800) * 0.19);
  for (let i = 0; i < count; i++) {
    const u = random(),
      band = i % 3;
    const slope = [0.52, -0.31, 0.1][band];
    const offset = (random() + random() + random() - 1.5) * [0.105, 0.21, 0.28][level];
    const x = width * u;
    const y = height * ([0.27, 0.71, 0.39][band] + u * slope + offset + Math.sin(u * 7 + band) * 0.06);
    const size = (0.28 + random()) * [34, 46, 71][level] * Math.min(1, width / 950);
    ctx.save();
    ctx.translate(x, y);
    ctx.rotate(Math.atan((slope * height) / width) + (random() - 0.5) * 0.68);
    ctx.scale(size, size * (0.09 + random() * 0.25));
    const tint = random();
    ctx.globalAlpha = (0.24 + 0.76 * random()) * [0.57, 0.4, 0.23][level];
    const glass = ctx.createLinearGradient(0, -0.5, 0.16, 0.5);
    glass.addColorStop(0, "#f3f6ff");
    glass.addColorStop(0.56, tint < 0.2 ? "#9caed5" : "#a6adc4");
    glass.addColorStop(1, "#566382");
    ctx.beginPath();
    ctx.moveTo(-0.6, -0.5);
    ctx.lineTo(0.6, 0.45);
    ctx.lineTo(-0.31, 0.37);
    if (random() > 0.52) ctx.lineTo(-0.54, 0.15);
    ctx.closePath();
    ctx.fillStyle = glass;
    ctx.fill();
    ctx.beginPath();
    ctx.moveTo(-0.6, -0.5);
    ctx.lineTo(0.6, 0.45);
    ctx.lineTo(-0.12, 0.12);
    ctx.fillStyle = "#ffffffa6";
    ctx.fill();
    ctx.restore();
  }
}

export function GlassFallback() {
  const planes = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const root = planes.current!;
    const observer = new ResizeObserver(() => {
      root.querySelectorAll("canvas").forEach(draw);
    });
    observer.observe(root);
    return () => observer.disconnect();
  }, []);
  return (
    <div className="glass-planes" ref={planes}>
      <canvas />
      <canvas />
      <canvas />
    </div>
  );
}
