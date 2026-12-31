/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";

import type { BrowserKeyDisplay } from "@/lib/preferences";
import { KeyShift } from "./KeyShift";

function shown(musicalKey: string, notation: BrowserKeyDisplay, shift: number): string | undefined {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  const root = createRoot(host);
  act(() => { root.render(<KeyShift musicalKey={musicalKey} notation={notation} shift={shift} disabled={false} onChange={vi.fn()} />); });
  const text = host.querySelector('button[aria-label="Reset key shift"] span')?.textContent;
  act(() => { root.unmount(); });
  return text;
}

it("shifts the stored label in the notation it has, and Open Key as a classic key", () => {
  expect(shown("Am", "database", 1)).toBe("Bbm");
  expect(shown("8A", "database", 1)).toBe("3A");
  expect(shown("1m", "database", 0)).toBe("1m");
  expect(shown("1m", "database", 1)).toBe("Bbm");
});
