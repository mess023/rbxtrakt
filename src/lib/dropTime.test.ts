import { describe, expect, it } from "vitest";

import { formatDropTime, parseDropTime } from "./dropTime";

describe("mm:ss.x drop time", () => {
  it("formats tenths of a second with padded minutes", () => {
    expect(formatDropTime(0)).toBe("00:00.0");
    expect(formatDropTime(58)).toBe("00:05.8");
    expect(formatDropTime(905)).toBe("01:30.5");
    expect(formatDropTime(6_000)).toBe("10:00.0");
  });

  it("rolls over at the minute and clamps what is not a time", () => {
    expect(formatDropTime(599)).toBe("00:59.9");
    expect(formatDropTime(600)).toBe("01:00.0");
    expect(formatDropTime(Number.NaN)).toBe("00:00.0");
    expect(formatDropTime(-5)).toBe("00:00.0");
    expect(formatDropTime(58.6)).toBe("00:05.9");
  });

  it("parses what it formats, tenths included, for every tenth of the first twelve minutes", () => {
    for (let tenths = 0; tenths <= 7_200; tenths += 1) {
      expect(parseDropTime(formatDropTime(tenths))).toBe(tenths);
    }
  });

  it("accepts a missing tenths digit and short fields", () => {
    expect(parseDropTime("1:30")).toBe(900);
    expect(parseDropTime(" 01:30.5 ")).toBe(905);
    expect(parseDropTime("0:5.2")).toBe(52);
  });

  it("rejects text that is not a time", () => {
    for (const text of ["", "abc", "1:60", "1:30.55", "-1:30.0", "90", "1:30.", ":30.0", "1:2:3"]) {
      expect(parseDropTime(text), text).toBeNull();
    }
  });
});
