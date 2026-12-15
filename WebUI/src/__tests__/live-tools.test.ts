import { describe, expect, it } from "vitest";
import type { CaptionsStatus, InterpretStatus } from "../bridge";
import { captionsLine, captionsState, interpretLine, interpretState, sonioxPerHour, targetTag, transcriberLine } from "../liveTools";

const captions = (over: Partial<CaptionsStatus> = {}): CaptionsStatus => ({
  running: false,
  blocked: false,
  engine: "soniox",
  secondHearing: true,
  hasKey: true,
  keyHint: "abcd…wxyz",
  error: null,
  paused: false,
  device: null,
  textSize: 18,
  draft: true,
  meetingsLive: true,
  draftModels: { installed: false, megabytes: 1494, progress: null, error: null },
  ...over,
});

const interpret = (over: Partial<InterpretStatus> = {}): InterpretStatus =>
  ({
    enabled: false,
    talkKey: "rcontrol",
    talkKeyLabel: "Ctrl direito",
    talkKeyNote: null,
    talkKeys: [],
    clashesWithDictation: false,
    from: "pt",
    to: "room",
    target: "en",
    targetName: "inglês",
    roomLang: null,
    languages: [],
    hasSonioxKey: true,
    eleven: { hasKey: false, keyHint: null, voices: [], loaded: false, error: null },
    voices: [],
    cable: { ready: true, output: true, isDefaultSpeaker: false, installing: null, error: null },
    last: null,
    problem: null,
    ...over,
  }) as InterpretStatus;

describe("Ao vivo: subtitles state", () => {
  const here = { installed: true, megabytes: 1494, progress: null, error: null };

  it("without a key they are made here, once the models are", () => {
    const noKey = captions({ hasKey: false, engine: "local" });
    expect(captionsState(noKey)).toBe("nomodels");
    expect(captionsLine(noKey)).toBe("Baixe os modelos (1,5 GB) ou adicione a chave do Soniox.");
    expect(captionsLine({ ...noKey, draftModels: { ...here, installed: false, progress: 0.42 } })).toMatch(/42%/);
    const ready = { ...noKey, draftModels: here };
    expect(captionsState(ready)).toBe("off");
    expect(captionsLine(ready)).toBe("Desligadas. São feitas neste computador, sem custo.");
    expect(captionsLine({ ...ready, running: true, paused: true })).not.toMatch(/Soniox/);
  });

  it("tells on, paused (not charging) and failed apart", () => {
    expect(captionsState(captions({ running: true }))).toBe("on");
    expect(captionsLine(captions({ running: true, device: "Alto-falantes" }))).toBe("Ligadas, ouvindo Alto-falantes.");
    expect(captionsState(captions({ running: true, paused: true }))).toBe("paused");
    expect(captionsLine(captions({ running: true, paused: true }))).toMatch(/não cobra/);
    expect(captionsState(captions({ running: true, error: "O Soniox recusou a chave." }))).toBe("error");
    expect(captionsLine(captions({ error: "Sem internet." }))).toBe("Sem internet.");
  });

  it("the 100% local mode keeps the subtitles, made here, and turns interpretation off", () => {
    const local = captions({ blocked: true, engine: "local", draftModels: here });
    expect(captionsState(local)).toBe("off");
    expect(captionsLine(local)).toMatch(/neste computador/);
    expect(captionsLine(captions({ blocked: true, engine: "local" }))).toBe("Faltam os modelos das legendas (1,5 GB).");
    expect(interpretState(interpret({ blocked: true, enabled: true }))).toBe("localonly");
    expect(interpretLine(interpret({ blocked: true }))).toMatch(/100% local/);
  });

  it("is off while the status hasn't loaded", () => {
    expect(captionsState(null)).toBe("off");
  });
});

describe("Ao vivo: interpretation state", () => {
  it("is blocked without the Soniox key, even when switched on", () => {
    expect(interpretState(interpret({ hasSonioxKey: false, enabled: true }))).toBe("blocked");
  });

  it("names the talk key and the meeting's language when on", () => {
    expect(interpretState(interpret({ enabled: true }))).toBe("on");
    expect(interpretLine(interpret({ enabled: true }))).toBe("Segure Ctrl direito para falar em inglês.");
    expect(targetTag(interpret({ target: "es" }))).toBe("ES");
  });

  it("shows the problem instead of the key when it isn't ready", () => {
    const st = interpret({ enabled: true, problem: "Instale o microfone virtual." });
    expect(interpretState(st)).toBe("problem");
    expect(interpretLine(st)).toBe("Instale o microfone virtual.");
  });
});

describe("Ao vivo: who transcribes and what it costs", () => {
  it("prices Soniox per stream in reais-style decimals", () => {
    expect(sonioxPerHour()).toBe("US$ 0,12");
    expect(sonioxPerHour(2)).toBe("US$ 0,24");
  });

  it("says Soniox costs double on a call (mic and call apart) and once in a room", () => {
    expect(transcriberLine({ liveTranscriber: "soniox", systemAudio: true })).toBe("O Soniox transcreve ao vivo, cerca de US$ 0,24 por hora.");
    expect(transcriberLine({ liveTranscriber: "soniox", systemAudio: false })).toBe("O Soniox transcreve ao vivo, cerca de US$ 0,12 por hora.");
  });

  it("says when the meeting stays on this computer, and nothing before recording", () => {
    expect(transcriberLine({ liveTranscriber: "local", systemAudio: true })).toBe("Transcrita neste computador quando a reunião acabar.");
    expect(transcriberLine(null)).toBeNull();
  });
});
