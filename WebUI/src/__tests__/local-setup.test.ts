import { describe, expect, it } from "vitest";
import type { AIStatus, CaptionsStatus, ModelsSnapshot } from "../bridge";
import { labelBytes, localParts, partsToDownload, sizeText } from "../components/LocalSetup";

async function fromMock(query: string): Promise<{ models: ModelsSnapshot; ai: AIStatus; captions: CaptionsStatus }> {
  window.history.replaceState(null, "", `/?${query}`);
  const { vi } = await import("vitest");
  vi.resetModules();
  const { mock } = await import("../mockBridge");
  return { models: await mock("models.list", undefined) as ModelsSnapshot, ai: await mock("ai.status", undefined) as AIStatus, captions: await mock("captions.status", undefined) as CaptionsStatus };
}

describe("what the 100% local mode needs", () => {
  it("reads sizes the way the catalog writes them", () => {
    expect(labelBytes("~2,4 GB")).toBe(2.4e9);
    expect(labelBytes("~402 MB")).toBe(402e6);
    expect(labelBytes("Built-in")).toBe(0);
    expect(sizeText(7_298_793_216)).toBe("7,3 GB");
    expect(sizeText(527_797_280)).toBe("528 MB");
  });

  it("lists everything missing on a new computer, and downloads it all", async () => {
    const { models, ai, captions } = await fromMock("noModels&aiMem=32");
    const parts = localParts(models, ai, captions);
    expect(parts.map((p) => p.state)).toEqual(["missing", "missing", "missing", "missing", "missing"]);
    expect(partsToDownload(parts)).toHaveLength(5);
    expect(parts[3]?.about).toMatch(/Gemma 4 12B/);
  });

  it("leaves the AI out of 'Baixar tudo' when the memory is short, and says why", async () => {
    const { models, ai, captions } = await fromMock("noModels&aiMem=8");
    const parts = localParts(models, ai, captions);
    expect(partsToDownload(parts).map((p) => p.id)).toEqual(["dictation", "meeting", "speakers", "captions"]);
    expect(parts[3]?.warn).toMatch(/8 GB de memória/);
  });

  it("without a graphics card, takes the light models: one file for dictation and meetings", async () => {
    const { models, ai, captions } = await fromMock("noModels&aiMem=32&aiGpu=none");
    const parts = localParts(models, ai, captions);
    expect(parts.map((p) => p.id)).toEqual(["dictation", "speakers", "ai", "captions"]);
    expect(parts[0]?.title).toBe("Ditado e reuniões");
    expect(parts[2]?.about).toMatch(/Gemma 4 E4B/);
    expect(parts[2]?.warn).toMatch(/10 minutos/);
    expect(partsToDownload(parts)).toHaveLength(4);
  });

  it("has nothing to download once the models are here", async () => {
    const { models, ai, captions } = await fromMock("aiBuiltin=12b&captionModels");
    const here = { ...models, speakers: models.speakers.map((s) => ({ ...s, isDownloaded: true })) };
    expect(localParts(here, ai, captions).every((p) => p.state === "ready")).toBe(true);
  });

  it("in the mode, a saved key or a CLI no longer answers", async () => {
    const { ai } = await fromMock("local&aiKey=1&aiMode=byok&aiBuiltin=12b");
    expect(ai.cloudBlocked).toBe(true);
    expect(ai.mode).toBe("auto");
    expect(ai.resolvedMeetings.label).toBe("IA do Entrelinhas (Gemma 4 12B)");
  });
});
