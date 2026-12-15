import { describe, expect, it } from "vitest";
import { duration } from "../App";
import { span } from "../screens/MeetingDetail";

// Meeting lengths are stored in fractional seconds. Short meetings used to show
// them raw: "29.918139s" on the meeting screen, "0:29.918139" in the list.

describe("meeting durations", () => {
  it("show whole seconds on the meeting screen", () => {
    expect(span(29.918139)).toBe("30s");
    expect(span(0.4)).toBe("0s");
    expect(span(59.6)).toBe("1 min");
    expect(span(125.2)).toBe("2 min");
    expect(span(5400)).toBe("1h 30m");
  });

  it("show whole seconds in the list", () => {
    expect(duration(29.918139)).toBe("0:30");
    expect(duration(65.3)).toBe("1:05");
    expect(duration(0.2)).toBe("");
    expect(duration(null)).toBe("");
    expect(duration(3600)).toBe("1h");
  });
});
