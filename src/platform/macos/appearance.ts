export function accentText(rgb: string) {
  const c = rgb.split(" ").map(v => Number(v) / 255).map(v =>
    v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  return c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722 > 0.179 ? "#111" : "#fff";
}
