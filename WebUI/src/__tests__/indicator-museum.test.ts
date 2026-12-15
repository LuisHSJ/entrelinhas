import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import {
  DICTATION_EXHIBITS,
  MEETING_EXHIBITS,
  applyKeyAction,
  currentExhibit,
  exhibitAnnouncement,
  goToExhibit,
  indicatorsRedirect,
  initialMuseumState,
  isInUse,
  micTipEdge,
  museumKeyAction,
  placardFor,
  resolveMuseumAnchor,
  stepExhibit,
  switchWing,
  wrapIndex,
  type MuseumState,
} from "../indicatorMuseum";
import { DICTATION_INDICATOR_OPTIONS } from "../screens/DictationIndicatorPicker";
import { MEETING_INDICATOR_OPTIONS } from "../screens/MeetingIndicatorPicker";
import { SETTINGS_PAGES } from "../screens/Settings";
import type { FullSettings } from "../bridge";

// Settings › Indicators: the museum's navigation (wrap, keys, wings, the
// exhibit in use), its deep links, and the screen itself on the mock bridge.

const at = (wing: MuseumState["wing"], dictation = 0, meetings = 0): MuseumState => ({ wing, index: { dictation, meetings } });

describe("exhibits", () => {
  it("shows every indicator the pickers offer, in the same order", () => {
    expect(DICTATION_EXHIBITS).toEqual(DICTATION_INDICATOR_OPTIONS.map((o) => o.id));
    expect(MEETING_EXHIBITS).toEqual(MEETING_INDICATOR_OPTIONS.map((o) => o.id));
  });

  it("gives every exhibit a full placard", () => {
    for (const id of DICTATION_EXHIBITS) {
      const p = placardFor("dictation", id, true);
      expect(p.name && p.line && p.size && p.where && p.bestFor && p.mic).toBeTruthy();
    }
    for (const id of MEETING_EXHIBITS) expect(placardFor("meetings", id, true).name).toBeTruthy();
    expect(placardFor("dictation", "notch", false).name).toBe("Barra superior");
    expect(placardFor("meetings", "notch", true).name).toBe("Notch superior");
  });

  it("says the pill names its mic and the rest show it on hover or for a problem", () => {
    expect(placardFor("dictation", "bottomPill", true).mic).toMatch(/Sempre/);
    for (const id of DICTATION_EXHIBITS.filter((x) => x !== "bottomPill")) {
      expect(placardFor("dictation", id, true).mic).toMatch(/Passe o mouse.*problema/);
    }
  });

  it("lives in its own Settings page", () => {
    expect(SETTINGS_PAGES.find((p) => p.id === "indicators")).toMatchObject({ label: "Indicador" });
    expect(SETTINGS_PAGES.find((p) => p.id === "indicators")?.hidden).toBeFalsy();
  });
});

describe("museum navigation", () => {
  it("wraps an index both ways", () => {
    expect(wrapIndex(9, 9)).toBe(0);
    expect(wrapIndex(-1, 9)).toBe(8);
    expect(wrapIndex(-10, 9)).toBe(8);
    expect(wrapIndex(4, 0)).toBe(0);
    expect(wrapIndex(Number.NaN, 9)).toBe(0);
  });

  it("steps through a wing and comes round at either end", () => {
    expect(currentExhibit(stepExhibit(at("dictation", 8), 1))).toBe("notch");
    expect(currentExhibit(stepExhibit(at("dictation", 0), -1))).toBe("windowCornerPip");
    expect(currentExhibit(stepExhibit(at("dictation", 1), 1))).toBe("glassOrb");
    // Meetings has two exhibits: next from the last is the first.
    expect(currentExhibit(stepExhibit(at("meetings", 0, 1), 1))).toBe("screenEdge");
    expect(currentExhibit(stepExhibit(at("meetings", 0, 0), -1))).toBe("notch");
  });

  it("only moves the current wing", () => {
    const next = stepExhibit(at("meetings", 4, 0), 1);
    expect(next.index).toEqual({ dictation: 4, meetings: 1 });
  });

  it("maps ← → Home End, and leaves keys to controls that use them", () => {
    expect(museumKeyAction("ArrowLeft")).toEqual({ type: "step", delta: -1 });
    expect(museumKeyAction("ArrowRight")).toEqual({ type: "step", delta: 1 });
    expect(museumKeyAction("Home")).toEqual({ type: "goto", index: "first" });
    expect(museumKeyAction("End")).toEqual({ type: "goto", index: "last" });
    expect(museumKeyAction("ArrowUp")).toBeNull();
    expect(museumKeyAction("Enter", { tagName: "BUTTON" })).toBeNull();
    expect(museumKeyAction("ArrowRight", { tagName: "BUTTON" })).toEqual({ type: "step", delta: 1 });
    expect(museumKeyAction("ArrowRight", { tagName: "INPUT", type: "range" })).toBeNull();
    expect(museumKeyAction("ArrowLeft", { tagName: "BUTTON", role: "radio" })).toBeNull();
    expect(museumKeyAction("ArrowLeft", { tagName: "DIV", isContentEditable: true })).toBeNull();
  });

  it("applies key actions, Home and End included", () => {
    expect(currentExhibit(applyKeyAction(at("dictation", 3), { type: "goto", index: "last" }))).toBe("windowCornerPip");
    expect(currentExhibit(applyKeyAction(at("dictation", 3), { type: "goto", index: "first" }))).toBe("notch");
    expect(currentExhibit(applyKeyAction(at("dictation", 3), { type: "step", delta: -1 }))).toBe("glassOrb");
    expect(currentExhibit(goToExhibit(at("dictation"), 12))).toBe("caretDot");
  });

  it("switches wings and each remembers where you were", () => {
    let s = at("dictation", 5, 0);
    s = switchWing(s, "meetings");
    expect(currentExhibit(s)).toBe("screenEdge");
    s = stepExhibit(s, 1);
    s = switchWing(s, "dictation");
    expect(currentExhibit(s)).toBe("menuBarGlyph");
    s = switchWing(s, "meetings");
    expect(currentExhibit(s)).toBe("notch");
    expect(switchWing(s, "meetings")).toBe(s);
  });

  it("knows which exhibit is in use, per wing", () => {
    const inUse = { dictation: "glassOrb", meetings: "screenEdge" };
    expect(isInUse(at("dictation", 2), inUse)).toBe(true);
    expect(isInUse(at("dictation", 3), inUse)).toBe(false);
    expect(isInUse(at("meetings", 2, 0), inUse)).toBe(true);
    expect(isInUse(at("meetings", 2, 1), inUse)).toBe(false);
    expect(exhibitAnnouncement(at("dictation", 2), inUse, true)).toBe("Orbe de vidro, 3 de 9, ala Ditado. Em uso.");
    expect(exhibitAnnouncement(at("meetings", 0, 1), inUse, false)).toBe("Barra superior, 2 de 2, ala Reuniões. Fora de uso.");
  });
});

describe("where you start and deep links", () => {
  it("opens each wing on the indicator in use", () => {
    const s = initialMuseumState({ dictation: "caretDot", meetings: "notch" });
    expect(s.wing).toBe("dictation");
    expect(s.index).toEqual({ dictation: 3, meetings: 1 });
    expect(initialMuseumState({}).index).toEqual({ dictation: 0, meetings: 0 });
    expect(initialMuseumState({ dictation: "hologram" }).index.dictation).toBe(0);
  });

  it("resolves anchors to a wing and an exhibit", () => {
    expect(resolveMuseumAnchor("glassOrb")).toEqual({ wing: "dictation", exhibit: "glassOrb" });
    expect(resolveMuseumAnchor("screenEdge")).toEqual({ wing: "meetings", exhibit: "screenEdge" });
    expect(resolveMuseumAnchor("meeting-notch")).toEqual({ wing: "meetings", exhibit: "notch" });
    expect(resolveMuseumAnchor("dictation-notch")).toEqual({ wing: "dictation", exhibit: "notch" });
    expect(resolveMuseumAnchor("notch")).toEqual({ wing: "dictation", exhibit: "notch" });
    expect(resolveMuseumAnchor("microphone-indicator")).toEqual({ wing: "dictation", exhibit: null });
    expect(resolveMuseumAnchor("recording-indicator")).toEqual({ wing: "meetings", exhibit: null });
    expect(resolveMuseumAnchor("meeting-glassOrb")).toBeNull();
    expect(resolveMuseumAnchor("personalization")).toBeNull();
    expect(resolveMuseumAnchor(null)).toBeNull();
  });

  it("starts on the linked exhibit, keeping the other wing on what's in use", () => {
    const s = initialMuseumState({ dictation: "caretDot", meetings: "notch" }, "meeting-screenEdge");
    expect(s.wing).toBe("meetings");
    expect(s.index).toEqual({ dictation: 3, meetings: 0 });
    const w = initialMuseumState({ dictation: "caretDot", meetings: "notch" }, "recording-indicator");
    expect(w.wing).toBe("meetings");
    expect(currentExhibit(w)).toBe("notch");
  });

  it("sends links to the old pickers to Indicators", () => {
    expect(indicatorsRedirect("dictation", "microphone-indicator")).toEqual({ page: "indicators", anchor: "microphone-indicator" });
    expect(indicatorsRedirect("meetings", "recording-indicator")).toEqual({ page: "indicators", anchor: "recording-indicator" });
    expect(indicatorsRedirect("general", "glassOrb")).toEqual({ page: "indicators", anchor: "glassOrb" });
    expect(indicatorsRedirect("dictation", "dictation")).toBeNull();
    expect(indicatorsRedirect("meetings", "meetings")).toBeNull();
    expect(indicatorsRedirect("privacy", "personalization")).toBeNull();
    expect(indicatorsRedirect("dictation", null)).toBeNull();
    expect(indicatorsRedirect("indicators", "glassOrb")).toBeNull();
  });
});

describe("mic tooltip edge (mirrors MicroMicDisplayPolicy)", () => {
  it("sits away from the edge each indicator hugs", () => {
    expect(micTipEdge("leftMarginSliver")).toBe("right");
    expect(micTipEdge("bezelSlit")).toBe("above");
    expect(micTipEdge("cornerChamfer")).toBe("above");
    expect(micTipEdge("caretDot")).toBe("above");
    expect(micTipEdge("windowCornerPip")).toBe("below");
    expect(micTipEdge("menuBarGlyph")).toBe("below");
    expect(micTipEdge("notch")).toBe("below");
  });

  it("follows the orb's resting spot", () => {
    expect(micTipEdge("glassOrb", { x: 0.5, y: 0 })).toBe("above");
    expect(micTipEdge("glassOrb", { x: 0.5, y: 1 })).toBe("below");
    expect(micTipEdge("glassOrb", { x: 0, y: 0.5 })).toBe("right");
    expect(micTipEdge("glassOrb", { x: 1, y: 0.5 })).toBe("left");
    expect(micTipEdge("glassOrb", { x: 1, y: 0 })).toBe("above");
  });
});

describe("IndicatorsScreen", () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  let host: HTMLDivElement;
  let root: Root;
  let mock: (method: string, params: unknown) => Promise<unknown>;
  let IndicatorsScreen: typeof import("../screens/IndicatorMuseum").IndicatorsScreen;

  const settle = async () => {
    for (let i = 0; i < 4; i++) await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
  };
  const q = <T extends Element = HTMLElement>(sel: string) => host.querySelector<T>(sel);
  const title = () => q(".mu-placard h2")?.textContent;
  const clip = () => q("img.mu-clip")?.getAttribute("data-clip") ?? null;
  const chips = () => [...host.querySelectorAll(".mu-state")].map((b) => b.textContent);
  const press = (key: string, target: Element = q(".mu-case")!) =>
    act(() => { target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })); });

  beforeEach(async () => {
    vi.resetModules();
    // Reduced motion: no animation loop or word timer in the test.
    vi.stubGlobal("matchMedia", (query: string) => ({ matches: true, media: query, addEventListener() {}, removeEventListener() {} }));
    ({ mock } = await import("../mockBridge"));
    ({ IndicatorsScreen } = await import("../screens/IndicatorMuseum"));
    // These tests walk the full museum; the glass-only version is tested on its own below.
    await mock("settings.update", { patch: { glassOnlyIndicators: false, bottomPillLayout: "classic" } });
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });
  afterEach(() => {
    act(() => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  });

  it("offers only the Glass pill and its meeting tab when the others are parked, and links to Labs", async () => {
    const onOpenLabs = vi.fn();
    await mock("settings.update", { patch: { glassOnlyIndicators: true, bottomPillLayout: "glass" } });
    act(() => root.render(createElement(IndicatorsScreen, { initialAnchor: "dictation-caretDot", onOpenLabs })));
    await settle();
    expect(title()).toBe("Pílula de vidro");
    expect(clip()).toBe("listening");
    expect(q(".mu-use")).toBeNull();
    expect(q(".mu-arrow")).toBeNull();
    expect(q(".mu-thumb")).toBeNull();
    expect(q(".mu-controls")).toBeNull(); // no layout picker
    expect(chips()).toEqual(["Ouvindo", "Mãos livres", "Palavras", "Processando", "Erro", "Reunião", "Menus"]);
    const labsBtn = [...host.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.includes("Abrir Experimentos"));
    expect(labsBtn).toBeDefined();
    act(() => labsBtn!.click());
    expect(onOpenLabs).toHaveBeenCalledTimes(1);
    press("ArrowRight");
    expect(title()).toBe("Pílula de vidro");
    const meetings = [...host.querySelectorAll<HTMLButtonElement>(".mu-wing")].find((b) => b.textContent?.includes("Reuniões"))!;
    act(() => meetings.click());
    expect(title()).toBe("Pílula de vidro");
    expect(clip()).toBe("meeting");
    expect(q('.mu-state[aria-pressed="true"]')?.textContent).toBe("Reunião");

    // Turning Additional indicators on in Labs unlocks all 9 exhibits and removes the Labs prompt.
    await mock("settings.update", { patch: { labsAllIndicatorsEnabled: true } });
    act(() => root.unmount());
    root = createRoot(host);
    act(() => root.render(createElement(IndicatorsScreen, { onOpenLabs })));
    await settle();
    expect(host.querySelectorAll(".mu-thumb")).toHaveLength(9);
    expect([...host.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.includes("Abrir Experimentos"))).toBeUndefined();
  });

  it("plays one filmed state of the Glass pill at a time, with its caption", async () => {
    await mock("settings.update", { patch: { glassOnlyIndicators: true, bottomPillLayout: "glass", glassPillClearGlass: false } });
    act(() => root.render(createElement(IndicatorsScreen, { initialAnchor: "bottomPill" })));
    await settle();
    expect(host.querySelectorAll("img.mu-clip")).toHaveLength(1);
    // Reduce Motion is on in these tests, so the stage holds the still poster, in the dark theme.
    expect(q<HTMLImageElement>("img.mu-clip")?.getAttribute("src")).toBe("./indicators/listening.dark.png");
    const error = [...host.querySelectorAll<HTMLButtonElement>(".mu-state")].find((b) => b.textContent === "Erro")!;
    act(() => error.click());
    expect(clip()).toBe("error-fix");
    expect(host.querySelectorAll("img.mu-clip")).toHaveLength(1);
    expect(q(".mu-caption")?.textContent).toMatch(/fix comes out with it/);
    expect(q<HTMLImageElement>("img.mu-clip")?.alt).toBeTruthy();
    act(() => root.unmount());

    // Clear glass (beta): talking shows the pill on clear glass.
    await mock("settings.update", { patch: { glassPillClearGlass: true } });
    root = createRoot(host);
    act(() => root.render(createElement(IndicatorsScreen, { initialAnchor: "bottomPill" })));
    await settle();
    expect(clip()).toBe("clear-glass");
    await mock("settings.update", { patch: { glassPillClearGlass: false } });
  });

  it("opens on the indicator in use with its placard, and marks it in use", async () => {
    await mock("settings.update", { patch: { dictationIndicatorStyle: "caretDot" } });
    act(() => root.render(createElement(IndicatorsScreen, {})));
    await settle();
    expect(title()).toBe("Ponto no cursor");
    expect(q(".mu-use")?.getAttribute("aria-pressed")).toBe("true");
    expect(q(".mu-use")?.textContent).toContain("Em uso");
    expect(q(".mu-thumb[aria-current]")?.getAttribute("aria-label")).toBe("Ponto no cursor, em uso");
    expect(host.querySelectorAll(".mu-thumb")).toHaveLength(9);
    expect(clip()).toBe("caretDot");
    expect(q(".mu-desk")?.getAttribute("data-placement")).toBe("center");
    expect(q(".mu-chips")).toBeNull(); // state chips belong to the Glass pill
  });

  it("walks with the arrows, the keys and the rail, and announces each exhibit", async () => {
    await mock("settings.update", { patch: { dictationIndicatorStyle: "notch" } });
    act(() => root.render(createElement(IndicatorsScreen, {})));
    await settle();
    expect(title()).toBe("Notch superior");
    expect(q(".mu-arrow.prev")?.getAttribute("aria-label")).toBe("Anterior: Ponto no canto da janela");
    act(() => q<HTMLButtonElement>(".mu-arrow.next")!.click());
    expect(title()).toBe("Pílula inferior");
    press("ArrowRight");
    expect(title()).toBe("Orbe de vidro");
    expect(q('[aria-live="polite"]')?.textContent).toBe("Orbe de vidro, 3 de 9, ala Ditado. Fora de uso.");
    press("ArrowLeft");
    press("ArrowLeft");
    press("ArrowLeft");
    expect(title()).toBe("Ponto no canto da janela");
    press("Home");
    expect(title()).toBe("Notch superior");
    act(() => host.querySelectorAll<HTMLButtonElement>(".mu-thumb")[6].click());
    expect(title()).toBe("Filete na margem esquerda");
  });

  it("puts the exhibit's own controls in the case", async () => {
    act(() => root.render(createElement(IndicatorsScreen, { initialAnchor: "glassOrb" })));
    await settle();
    expect(title()).toBe("Orbe de vidro");
    const orb = q('[aria-label="Opções da Orbe de vidro"]');
    expect(orb).not.toBeNull();
    // Arrow keys inside the tint radios move the tint, not the museum.
    const tint = q<HTMLButtonElement>('.di-swatch[aria-checked="true"]')!;
    press("ArrowRight", tint);
    expect(title()).toBe("Orbe de vidro");
    act(() => q<HTMLButtonElement>(".mu-arrow.prev")!.click());
    expect(title()).toBe("Pílula inferior");
    expect(q('[aria-label="Opções da Orbe de vidro"]')).toBeNull();
    expect(q('[aria-label="Opções da Pílula inferior"]')).not.toBeNull();
    expect(clip()).toBe("bottomPill-classic");
    act(() => q<HTMLButtonElement>(".mu-arrow.prev")!.click());
    expect(q(".mu-controls")).toBeNull();
  });

  it("uses an exhibit, keeping dictationAtBottom in step", async () => {
    await mock("settings.update", { patch: { dictationIndicatorStyle: "notch" } });
    act(() => root.render(createElement(IndicatorsScreen, { initialAnchor: "bottomPill" })));
    await settle();
    const use = q<HTMLButtonElement>(".mu-use")!;
    expect(use.getAttribute("aria-pressed")).toBe("false");
    expect(use.textContent).toBe("Usar este");
    act(() => use.click());
    await settle();
    expect(q(".mu-use")?.getAttribute("aria-pressed")).toBe("true");
    const saved = (await mock("settings.full", undefined)) as FullSettings;
    expect(saved).toMatchObject({ dictationIndicatorStyle: "bottomPill", dictationAtBottom: true });
    expect(q(".mu-thumb[aria-current]")?.getAttribute("aria-label")).toBe("Pílula inferior, em uso");
  });

  it("has a Meetings wing with its own exhibit in use", async () => {
    await mock("settings.update", { patch: { meetingIndicatorStyle: "screenEdge", notchHidden: true } });
    act(() => root.render(createElement(IndicatorsScreen, {})));
    await settle();
    const wings = [...host.querySelectorAll<HTMLButtonElement>(".mu-wing")];
    expect(wings.map((w) => w.getAttribute("aria-pressed"))).toEqual(["true", "false"]);
    act(() => wings[1].click());
    expect(title()).toBe("Borda da tela");
    expect(host.querySelectorAll(".mu-thumb")).toHaveLength(2);
    expect(q(".mu-use")?.getAttribute("aria-pressed")).toBe("true");
    // The classic screen edge is a web view, not filmed: the stage draws its wireframe.
    expect(clip()).toBeNull();
    expect(q(".mu-wire .di-art")).not.toBeNull();
    press("ArrowRight");
    expect(clip()).toBe("meeting-notch");
    expect(q(".mu-desk")?.getAttribute("data-placement")).toBe("topCenter");
    expect(q(".mu-note")?.textContent).toMatch(/borda da tela até você reativá-la/);
    act(() => q<HTMLButtonElement>(".mu-use")!.click());
    await settle();
    expect(((await mock("settings.full", undefined)) as FullSettings).meetingIndicatorStyle).toBe("notch");
    // Back in Dictation, where you left it.
    act(() => wings[0].click());
    expect(q(".mu-thumb[aria-current]")).not.toBeNull();
  });

  it("films the Labs exhibits, and draws the layouts that have no clip", async () => {
    await mock("settings.update", { patch: { bottomPillLayout: "compact" } });
    act(() => root.render(createElement(IndicatorsScreen, { initialAnchor: "bottomPill" })));
    await settle();
    expect(clip()).toBeNull();
    expect(q(".mu-wire .di-art")).not.toBeNull();
    for (const [anchor, id] of [["notch", "notch"], ["glassOrb", "glassOrb"], ["menuBarGlyph", "menuBarGlyph"], ["leftMarginSliver", "leftMarginSliver"]]) {
      act(() => root.unmount());
      root = createRoot(host);
      act(() => root.render(createElement(IndicatorsScreen, { initialAnchor: anchor })));
      await settle();
      expect(clip()).toBe(id);
    }
  });

  it("lets users pin or unpin the indicator display in both Glass-only and full museum modes", async () => {
    const pickDisplay = async (value: string) => {
      const sel = q<HTMLSelectElement>('select[aria-label="Tela do indicador"]')!;
      await act(async () => {
        sel.value = value;
        sel.dispatchEvent(new Event("change", { bubbles: true }));
      });
      await settle();
    };

    // Glass-only mode shows the Display section and round-trips pinnedDisplayId.
    await mock("settings.update", { patch: { glassOnlyIndicators: true, bottomPillLayout: "glass", pinnedDisplayId: null } });
    act(() => root.render(createElement(IndicatorsScreen, {})));
    await settle();
    const glassSelect = q<HTMLSelectElement>('select[aria-label="Tela do indicador"]');
    expect(glassSelect).not.toBeNull();
    expect(glassSelect?.value).toBe("__follow__");
    expect([...glassSelect!.options].map((o) => o.textContent)).toEqual([
      "Acompanhar a tela ativa",
      "Tela do notebook (principal)",
      "Dell P2723QE",
    ]);

    await pickDisplay("2");
    expect(((await mock("settings.full", undefined)) as FullSettings).pinnedDisplayId).toBe(2);
    expect(q("#sec-display .set small")?.textContent).toContain("Fixado em Dell P2723QE");

    await pickDisplay("__follow__");
    expect(((await mock("settings.full", undefined)) as FullSettings).pinnedDisplayId).toBeNull();
    expect(q("#sec-display .set small")?.textContent).toContain("Acompanha o app ativo");
    act(() => root.unmount());

    // Full museum mode + disconnected pinned display + Refresh button.
    await mock("settings.update", { patch: { glassOnlyIndicators: false, labsAllIndicatorsEnabled: true, pinnedDisplayId: 999 } });
    root = createRoot(host);
    act(() => root.render(createElement(IndicatorsScreen, {})));
    await settle();
    const fullSelect = q<HTMLSelectElement>('select[aria-label="Tela do indicador"]')!;
    expect(fullSelect.value).toBe("999");
    expect([...fullSelect.options].map((o) => o.textContent)).toContain("Tela desconectada");
    expect(q("#sec-display .set small")?.textContent).toContain("não está conectada agora");

    const meetings = [...host.querySelectorAll<HTMLButtonElement>(".mu-wing")].find((b) => b.textContent?.includes("Reuniões"))!;
    act(() => meetings.click());
    expect(q('select[aria-label="Tela do indicador"]')).not.toBeNull();

    await mock("settings.update", { patch: { pinnedDisplayId: 1 } });
    const refreshBtn = [...q("#sec-display")!.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === "Atualizar")!;
    await act(async () => { refreshBtn.click(); });
    await settle();
    expect(q<HTMLSelectElement>('select[aria-label="Tela do indicador"]')?.value).toBe("1");
  });
});
