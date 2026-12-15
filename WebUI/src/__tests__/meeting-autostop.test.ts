import { describe, expect, it } from "vitest";
import type { LiveMeeting } from "../bridge";
import { autoStopHeadline, autoStopLeft } from "../meetings";

function liveMeeting(overrides: Partial<LiveMeeting> = {}): LiveMeeting {
  return {
    phase: "recording",
    title: "Weekly sync",
    appName: "Zoom",
    startedAt: "2026-12-07T10:00:00Z",
    status: null,
    audioHealth: null,
    error: null,
    micName: null,
    systemAudio: true,
    notes: "",
    paused: false,
    ...overrides,
  };
}

describe("autoStopHeadline and autoStopLeft", () => {
  it("formats reason-aware headlines across macOS and Windows stop reasons", () => {
    expect(autoStopHeadline(liveMeeting({ autoStopReason: "tracked_app_audio_ended", appName: "Zoom" }))).toBe("Áudio do Zoom encerrado");
    expect(autoStopHeadline(liveMeeting({ autoStopReason: "tracked_app_audio_ended", appName: null }))).toBe("Áudio da chamada encerrado");
    expect(autoStopHeadline(liveMeeting({ autoStopReason: "continuous_silence" }))).toBe("Sem fala há 15 min");
    expect(autoStopHeadline(liveMeeting({ autoStopReason: "extended_silence" }))).toBe("Sem fala há 15 min");
    expect(autoStopHeadline(liveMeeting({ autoStopReason: "calendar_inactivity" }))).toBe("Fim do horário da reunião");
    expect(autoStopHeadline(liveMeeting({ autoStopReason: "strong_lifecycle_end", appName: "Google Meet" }))).toBe("Google Meet encerrado");
    expect(autoStopHeadline(liveMeeting({ autoStopReason: "window_gone", appName: "Microsoft Teams" }))).toBe("Microsoft Teams encerrado");
    expect(autoStopHeadline(liveMeeting({ autoStopReason: null }))).toBe("Chamada encerrada");
  });

  it("computes remaining countdown seconds safely", () => {
    const now = Date.parse("2026-12-07T10:05:00.000Z");
    expect(autoStopLeft(liveMeeting({ autoStopAt: "2026-12-07T10:05:29.100Z" }), now)).toBe(30);
    expect(autoStopLeft(liveMeeting({ autoStopAt: "2026-12-07T10:04:50.000Z" }), now)).toBe(0);
    expect(autoStopLeft(liveMeeting({ autoStopAt: null }), now)).toBeNull();
  });
});
