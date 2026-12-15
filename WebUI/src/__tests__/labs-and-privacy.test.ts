import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import type { FullSettings } from "../bridge";

let loose = { dictations: 0, meetings: 0, bytes: 0 };

vi.mock("../bridge", async () => {
  const actual = await vi.importActual<typeof import("../bridge")>("../bridge");
  return {
    ...actual,
    call: vi.fn().mockImplementation(async (method: string) => {
      if (method === "privacy.excludedApps") return { excluded: [], runningApps: [] };
      if (method === "recordings.loose") return loose;
      if (method === "recordings.clearLoose") loose = { dictations: 0, meetings: 0, bytes: 0 };
      if (method === "personalization.status") {
        return {
          hipaaMode: false,
          cloudExamplesEnabled: false,
          learnedWordCount: 0,
          exampleCount: 0,
        };
      }
      return {};
    }),
    onPush: vi.fn().mockReturnValue(() => {}),
  };
});

import { LabsSection } from "../screens/Labs";
import { PrivacyScreen } from "../screens/Privacy";
import { looseText } from "../components/LooseRecordings";
import { call } from "../bridge";

function baseSettings(over: Partial<FullSettings> = {}): FullSettings {
  return {
    showInDock: true,
    launchAtLogin: false,
    betaUpdates: false,
    dictationAtBottom: true,
    hasHardwareNotch: true,
    hotkeyTrigger: "fn",
    hotkeyTriggerLabel: "fn",
    hotkeyMode: "hold",
    hotkeyHoldLockEnabled: true,
    hotkeyDoubleTapLockEnabled: false,
    commandShortcutEnabled: true,
    liveTranscriptPreviewEnabled: true,
    liveFieldStreamingEnabled: false,
    transcriptionLanguage: "auto",
    inputDeviceUID: null,
    availableMics: [],
    memoLiveTranscriptPreviewEnabled: true,
    saveAudioEnabled: true,
    meetingJoinPromptEnabled: true,
    meetingAutoStartEnabled: true,
    meetingAutoStopEnabled: true,
    meetingUseCalendarHints: false,
    meetingUseSelectedMicrophone: false,
    meetingSaveAudio: true,
    meetingDefaultTemplateID: "default",
    templates: [],
    calendarAuthorized: false,
    isLoggedIn: true,
    userEmail: "user@example.com",
    userDisplayName: "User",
    labsAllIndicatorsEnabled: false,
    glassPillClearGlass: false,
    glassCircleEnabled: false,
    glassCircleHideWhenIdle: false,
    isGlassCircleAtHome: true,
    labsMeetingTagsEnabled: false,
    labsSmartAutoStopEnabled: false,
    glassOnlyIndicators: true,
    hipaaMode: false,
    crashDiagnosticsEnabled: true,
    analyticsEnabled: true,
    extendedTelemetryEnabled: false,
    ...over,
  };
}

describe("Labs section and Privacy controls", () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  let host: HTMLDivElement;
  let root: Root;

  const settle = async () => {
    for (let i = 0; i < 3; i++) await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
  };

  beforeEach(() => {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    host.remove();
  });

  it("renders the beta flags on macOS and Windows Smart meeting auto-stop", async () => {
    const onUpdate = vi.fn().mockResolvedValue(undefined);
    const onNavigate = vi.fn();

    act(() => {
      root.render(
        createElement(LabsSection, {
          s: baseSettings({ labsAllIndicatorsEnabled: true, extendedTelemetryEnabled: true }),
          onUpdate,
          onNavigate,
        }),
      );
    });
    await settle();

    expect(host.querySelector("#sec-labs")).not.toBeNull();
    for (const label of [
      "Indicadores extras",
      "Pílula de vidro transparente",
      "Círculo de vidro",
      "Digitar ao vivo no campo de texto",
      "Etiquetas de reunião",
    ]) {
      expect(host.querySelector(`[aria-label="${label}"]`)).not.toBeNull();
    }
    // Smart auto-stop has one switch, on Reuniões: Labs names it and points there.
    expect(host.querySelector('[aria-label="Parada automática inteligente"]')).toBeNull();
    expect(host.querySelector("#sec-labs")?.textContent).toContain("Parada automática inteligente");
    expect(host.querySelector("#sec-labs")?.textContent).toContain("abrir em Reuniões");

    const flag = host.querySelector<HTMLElement>('[aria-label="Pílula de vidro transparente"]')!;
    act(() => flag.click());
    expect(onUpdate).toHaveBeenCalledWith({ glassPillClearGlass: true });

    const circleFlag = host.querySelector<HTMLElement>('[aria-label="Círculo de vidro"]')!;
    act(() => circleFlag.click());
    expect(onUpdate).toHaveBeenCalledWith({ glassCircleEnabled: true });

    const tagsFlag = host.querySelector<HTMLElement>('[aria-label="Etiquetas de reunião"]')!;
    act(() => tagsFlag.click());
    expect(onUpdate).toHaveBeenCalledWith({ labsMeetingTagsEnabled: true });


    // A linha de telemetria (e o link para Privacidade) foi removida de propósito.
    expect(host.textContent).not.toContain("telemetria");
    expect(onNavigate).not.toHaveBeenCalled();

    document.documentElement.classList.add("platform-win");
    try {
      act(() => {
        root.render(createElement(LabsSection, { s: baseSettings(), onUpdate, onNavigate }));
      });
      await settle();
      // Windows lists it too, as a way to its one switch on Reuniões.
      const link = Array.from(host.querySelectorAll("button")).find((x) => x.textContent?.includes("abrir em Reuniões"));
      expect(link).toBeDefined();
      act(() => link!.click());
      expect(onNavigate).toHaveBeenCalledWith("meetings", "sec-smart-auto-stop");
      expect(host.querySelector('[aria-label="Indicadores extras"]')).toBeNull();
    } finally {
      document.documentElement.classList.remove("platform-win");
    }
  });

  it("shows the restricted mode in Privacy only while it is on", async () => {
    const onUpdate = vi.fn().mockResolvedValue(undefined);

    act(() => {
      root.render(createElement(PrivacyScreen, { s: baseSettings(), onUpdate, onClearedWorkspace: () => {} }));
    });
    await settle();
    const restrictedRow = () => host.querySelector<HTMLElement>("#sec-hipaa");
    expect(restrictedRow()).toBeNull();
    expect(host.textContent).not.toContain("HIPAA");

    act(() => {
      root.render(createElement(PrivacyScreen, { s: baseSettings({ hipaaMode: true }), onUpdate, onClearedWorkspace: () => {} }));
    });
    await settle();
    expect(restrictedRow()?.textContent).toContain("Ligado");
    expect(restrictedRow()?.textContent).toContain("Nada sai deste computador");
  });

  it("writes both audio settings from Keep audio recordings", async () => {
    const onUpdate = vi.fn().mockResolvedValue(undefined);
    act(() => {
      root.render(createElement(PrivacyScreen, { s: baseSettings({ saveAudioEnabled: true, meetingSaveAudio: false }), onUpdate, onClearedWorkspace: () => {} }));
    });
    await settle();
    const group = host.querySelector<HTMLElement>('[aria-label="Guardar gravações de áudio"]')!;
    expect(group.textContent).toContain("Personalizado");
    const on = [...group.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === "Ligado")!;
    act(() => on.click());
    expect(onUpdate).toHaveBeenCalledWith({ saveAudioEnabled: true, meetingSaveAudio: true });
  });

  it("offers to clear recordings with no item only when there are any, and asks first", async () => {
    const render = () => act(() => {
      root.render(createElement(PrivacyScreen, { s: baseSettings(), onUpdate: vi.fn(), onClearedWorkspace: () => {} }));
    });
    const row = () => host.querySelector<HTMLElement>("#sec-loose-recordings");
    const press = (label: string) => {
      const button = [...row()!.querySelectorAll("button")].find((b) => b.textContent === label)!;
      act(() => button.click());
    };
    render();
    await settle();
    expect(row()).toBeNull();

    act(() => root.unmount());
    root = createRoot(host);
    loose = { dictations: 12, meetings: 1, bytes: 86_400_000 };
    render();
    await settle();
    expect(row()?.textContent).toContain("12 ditados ou comandos e 1 reunião (86 MB)");
    press("Limpar…");
    expect(call).not.toHaveBeenCalledWith("recordings.clearLoose");
    press("Apagar para sempre");
    await settle();
    expect(call).toHaveBeenCalledWith("recordings.clearLoose");
    expect(row()?.textContent).toContain("Gravações apagadas.");
    expect(row()?.querySelector("button")).toBeNull();
  });

  it("says what is loose in plain words", () => {
    expect(looseText({ dictations: 1, meetings: 0, bytes: 300 })).toBe("1 ditado ou comando (menos de 1 MB)");
    expect(looseText({ dictations: 0, meetings: 2, bytes: 2_400_000_000 })).toBe("2 reuniões (2,4 GB)");
  });
});
