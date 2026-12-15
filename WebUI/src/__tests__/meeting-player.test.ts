import { describe, expect, it } from "vitest";
import { clock } from "../screens/MeetingPlayer";

describe("MeetingPlayer clock", () => {
  it("shows m:ss, and h:mm:ss past the hour", () => {
    expect(clock(0)).toBe("0:00");
    expect(clock(65.9)).toBe("1:05");
    expect(clock(3750)).toBe("1:02:30");
    expect(clock(Number.NaN)).toBe("0:00");
    expect(clock(-3)).toBe("0:00");
  });
});
