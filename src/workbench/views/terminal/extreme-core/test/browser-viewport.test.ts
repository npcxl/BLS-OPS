import { describe, expect, it } from "vitest";
import { browserViewportBounds } from "../browser-viewport";

describe("browserViewportBounds", () => {
  it("rounds inward so the native webview cannot cover the toolbar", () => {
    expect(browserViewportBounds({ left: 600.2, top: 100.3, right: 981.3, bottom: 720.7 }, 981, 721))
      .toEqual({ x: 601, y: 101, width: 380, height: 619 });
  });

  it("intersects clipped bounds without shifting the host", () => {
    expect(browserViewportBounds({ left: -30, top: 100, right: 100, bottom: 700 }, 500, 450))
      .toEqual({ x: 0, y: 100, width: 100, height: 350 });
  });

  it("hides a host squeezed against an edge", () => {
    expect(browserViewportBounds({ left: 330, top: 420, right: 500, bottom: 900 }, 500, 450))
      .toBeNull();
    expect(browserViewportBounds({ left: 480, top: 100, right: 650, bottom: 450 }, 500, 450))
      .toBeNull();
  });
});
