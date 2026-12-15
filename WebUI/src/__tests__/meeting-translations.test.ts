import { describe, expect, it } from "vitest";
import { aiNotesFailure, CAPTIONS_SPEAKER, foldTranslations, parseTranscript } from "../screens/MeetingDetail";

const md = [
  "**Participante 1** (0:11)",
  "Have you ever met someone who was just so relaxed?",
  "",
  `**${CAPTIONS_SPEAKER}** (0:17)`,
  "Você já conheceu alguém tão relaxado?",
  "",
  "**Participante 1** (0:18)",
  "Oh, wow. Yes. Nothing.",
  "",
  `**${CAPTIONS_SPEAKER}** (0:18)`,
  "Ah, uau. Sim.",
  "",
  `**${CAPTIONS_SPEAKER}** (0:23)`,
  "Nada.",
].join("\n");

describe("subtitle translations in a meeting transcript", () => {
  it("go under the line they translate, not as a participant", () => {
    const turns = foldTranslations(parseTranscript(md));
    expect(turns.map((t) => t.speaker)).toEqual(["Participante 1", "Participante 1"]);
    expect(turns[0]!.translation).toBe("Você já conheceu alguém tão relaxado?");
    expect(turns[1]!.translation).toBe("Ah, uau. Sim. Nada.");
  });

  it("a translation before anything was said joins the first line, and translation alone stays", () => {
    const early = `**${CAPTIONS_SPEAKER}** (0:01)\nOlá.\n\n**Participante 1** (0:02)\nHello.`;
    expect(foldTranslations(parseTranscript(early))).toEqual([
      { speaker: "Participante 1", speakerKey: null, time: "0:02", text: "Hello.", translation: "Olá." },
    ]);
    const alone = `**${CAPTIONS_SPEAKER}** (0:01)\nOlá.`;
    expect(foldTranslations(parseTranscript(alone))[0]!.speaker).toBe(CAPTIONS_SPEAKER);
  });
});

describe("an ata the AI did not write", () => {
  it("says why, and says nothing when the AI wrote it", () => {
    expect(aiNotesFailure("Mecanismo local embutido — a IA não escreveu esta ata: o login do Claude Code expirou."))
      .toBe("o login do Claude Code expirou.");
    expect(aiNotesFailure("Claude Code (assinatura)")).toBeNull();
    expect(aiNotesFailure("Mecanismo local embutido")).toBeNull();
    expect(aiNotesFailure(null)).toBeNull();
  });
});
