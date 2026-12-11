import { describe, expect, it } from "vitest";
import { METRIC_LABEL, fmtMetric } from "./metrics";

describe("fmtMetric", () => {
  it("formats distance in km, rounded", () => {
    expect(fmtMetric("distance", 25400)).toBe("25");
    expect(fmtMetric("distance", 25600)).toBe("26");
  });

  it("formats time-like fields as h:mm", () => {
    expect(fmtMetric("time", 3600)).toBe("1:00");
    expect(fmtMetric("duration", 5400)).toBe("1:30");
  });

  it("formats the remaining fields as plain numbers", () => {
    expect(fmtMetric("climb", 900)).toBe(
      (900).toLocaleString(navigator.language),
    );
    expect(fmtMetric("descend", 800)).toBe(
      (800).toLocaleString(navigator.language),
    );
    expect(fmtMetric("energy", 1200)).toBe(
      (1200).toLocaleString(navigator.language),
    );
  });
});

describe("METRIC_LABEL", () => {
  it("carries the compact unit labels the chips show", () => {
    expect(METRIC_LABEL).toEqual({
      climb: "↑m",
      descend: "↓m",
      distance: "km",
      time: "h",
      duration: "h",
      energy: "kJ",
    });
  });
});
