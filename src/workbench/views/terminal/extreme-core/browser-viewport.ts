const MIN_WEBVIEW_SIZE = 80; // Native extreme_browser_bounds minimum, in logical pixels.

export function browserViewportBounds(
  host: Pick<DOMRectReadOnly, "left" | "top" | "right" | "bottom">,
  viewportWidth: number,
  viewportHeight: number,
) {
  // The native child cannot be clipped by CSS. Round inward and intersect with the window.
  const x = Math.max(0, Math.ceil(host.left));
  const y = Math.max(0, Math.ceil(host.top));
  const width = Math.floor(Math.min(host.right, viewportWidth)) - x;
  const height = Math.floor(Math.min(host.bottom, viewportHeight)) - y;
  if (width < MIN_WEBVIEW_SIZE || height < MIN_WEBVIEW_SIZE) return null;
  return { x, y, width, height };
}
