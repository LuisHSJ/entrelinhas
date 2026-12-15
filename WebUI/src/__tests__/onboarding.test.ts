import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { OnboardingSnapshot } from "../bridge";

// The first-run flow, rendered against the mock bridge's onboarding scenarios
// (?onbStep, ?onbPerms, ?onbModel, ?onbPractice, ?platform=win).

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

type Mounted = {
  host: HTMLDivElement;
  flush: () => Promise<void>;
  click: (el: Element | null | undefined) => Promise<void>;
  push: (name: string, payload: unknown) => Promise<void>;
  text: () => string;
  button: (label: string | RegExp) => HTMLButtonElement | undefined;
  unmount: () => void;
};

let mounted: Mounted | null = null;
let lastCalls: { method: string; params: unknown }[] = [];

afterEach(() => {
  mounted?.unmount();
  mounted = null;
  document.documentElement.classList.remove("platform-win");
  history.replaceState(null, "", "/");
  vi.doUnmock("../bridge");
  vi.resetModules();
});

type Stub = (params: unknown, real: (m: string, p?: unknown) => Promise<unknown>) => unknown;

async function mount(query: string, opts: { failMethods?: string[]; stubs?: Record<string, Stub> } = {}): Promise<Mounted> {
  history.replaceState(null, "", `/?view=onboarding&${query}`);
  if (query.includes("platform=win")) document.documentElement.classList.add("platform-win");
  vi.resetModules();
  const calls: { method: string; params: unknown }[] = [];
  const fail = new Set(opts.failMethods ?? []);
  const stubs = opts.stubs ?? {};
  vi.doMock("../bridge", async (orig) => {
    const real = await orig<typeof import("../bridge")>();
    const realCall = real.call as (m: string, p?: unknown) => Promise<unknown>;
    return {
      ...real,
      call: (async (method: string, params?: unknown) => {
        calls.push({ method, params });
        if (fail.has(method)) throw new Error(`${method} failed: bridge down`);
        if (stubs[method]) return stubs[method](params, realCall);
        return realCall(method, params);
      }) as typeof real.call,
    };
  });
  lastCalls = calls;
  const { act, createElement } = await import("react");
  const { createRoot } = await import("react-dom/client");
  const { Onboarding } = await import("../screens/Onboarding");
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(createElement(Onboarding)));
  const flush = async () => {
    for (let i = 0; i < 6; i++) await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
  };
  // The mock bridge loads lazily; wait for the first snapshot before acting.
  for (let i = 0; i < 200 && !host.querySelector(".onb-shell[data-ready]"); i++) await flush();
  expect(host.querySelector(".onb-shell[data-ready]"), "onboarding snapshot loaded").not.toBeNull();
  const m: Mounted = {
    host,
    flush,
    click: async (el) => {
      expect(el, "element to click").toBeTruthy();
      await act(async () => { (el as HTMLElement).click(); });
      await flush();
    },
    push: async (name, payload) => {
      await act(async () => { window.__resonantPush?.(name, payload); });
      await flush();
    },
    text: () => host.textContent ?? "",
    button: (label) => [...host.querySelectorAll("button")].find((b) =>
      typeof label === "string" ? b.textContent?.trim() === label : label.test(b.textContent ?? "")),
    unmount: () => { act(() => root.unmount()); host.remove(); },
  };
  mounted = m;
  return m;
}

const stepLabels = (m: Mounted) => [...m.host.querySelectorAll(".onb-step .onb-step-label")].map((e) => e.textContent);
const currentStep = (m: Mounted) => m.host.querySelector(".onb-shell")?.getAttribute("data-step");

async function snapshot(): Promise<OnboardingSnapshot> {
  const { mock } = await import("../mockBridge");
  return (await mock("onboarding.state", undefined)) as OnboardingSnapshot;
}

describe("onboarding helpers", () => {
  it("splits trigger labels into keycaps", async () => {
    const { triggerKeys } = await import("../screens/Onboarding");
    expect(triggerKeys("FN / Globe")).toEqual(["FN / Globe"]);
    expect(triggerKeys("fn (Globe)")).toEqual(["fn"]);
    expect(triggerKeys("Right Alt")).toEqual(["Right Alt"]);
    expect(triggerKeys("Ctrl + Shift + Space")).toEqual(["Ctrl", "Shift", "Space"]);
    expect(triggerKeys(undefined)).toEqual(["fn"]);
  });

  it("only lists the Access step when it is needed or was visited", async () => {
    const { visibleSteps, previousStep } = await import("../screens/Onboarding");
    expect(visibleSteps(true, false, "welcome")).toEqual(["welcome", "local", "practice", "done"]);
    expect(visibleSteps(false, false, "welcome")).toEqual(["welcome", "permissions", "local", "practice", "done"]);
    expect(visibleSteps(true, true, "practice")).toContain("permissions");
    expect(previousStep("local", false)).toBe("welcome");
    expect(previousStep("local", true)).toBe("permissions");
    expect(previousStep("practice", false)).toBe("local");
    expect(previousStep("done", false)).toBe("practice");
    expect(previousStep("welcome", true)).toBeNull();
  });
});

describe("fresh macOS flow", () => {
  it("walks welcome → access → practice → done and finishes with agent access", async () => {
    const m = await mount("onbPerms=missing");
    expect(currentStep(m)).toBe("welcome");
    expect(m.host.querySelector(".onb-mark svg")).not.toBeNull();
    expect(m.text()).toMatch(/O que é dito, escrito\./);
    expect(stepLabels(m)).toEqual(["Boas-vindas", "Acesso", "Privacidade", "Testar", "Pronto"]);

    await m.click(m.button("Começar"));
    expect(currentStep(m)).toBe("permissions");
    const cont = () => m.button("Continuar")!;
    expect(cont().disabled).toBe(true);
    expect(m.text()).toMatch(/Monitoração de entrada/);
    expect(m.text()).toMatch(/Opcional/);

    // Microphone first: still blocked on Accessibility.
    const micRow = m.host.querySelectorAll(".onb-perm")[0]!;
    await m.click(micRow.querySelector("button"));
    expect(cont().disabled).toBe(true);
    const axRow = m.host.querySelectorAll(".onb-perm")[1]!;
    await m.click(axRow.querySelector("button"));
    // Input Monitoring is optional: required access alone unlocks Continue.
    expect((await snapshot()).permissions.inputMonitoring).toBe(false);
    expect(cont().disabled).toBe(false);
    expect(m.text()).toMatch(/Tudo o que o Entrelinhas precisa está ativado/);

    await m.click(cont());
    expect(currentStep(m)).toBe("local");
    await m.click(cont());
    expect(currentStep(m)).toBe("practice");
    expect(m.text()).toContain("Testando o Entrelinhas — isso é muito mais rápido do que digitar.");
    expect(m.host.querySelector(".onb-caps-hero .key")).not.toBeNull();
    expect(m.button("Continuar")!.disabled).toBe(true);
    // The test dictation can always be left for later.
    expect(m.button("Pular por enquanto")).toBeDefined();

    // Recording: pressed keycap, red dot and a live meter driven by mic.level.
    const snap = await snapshot();
    await m.push("onboarding.changed", { ...snap, isRecording: true });
    expect(m.text()).toMatch(/Ouvindo/);
    expect(m.host.querySelector(".onb-caps-hero .key[data-on]")).not.toBeNull();
    expect(m.host.querySelector(".onb-live-dot")).not.toBeNull();
    await m.push("mic.level", { level: 0.8, active: true });
    const bars = [...m.host.querySelectorAll<HTMLElement>(".onb-meter-bar")];
    expect(bars.length).toBeGreaterThan(10);
    expect(bars[bars.length - 1]!.style.height).not.toBe("12%");

    await m.push("onboarding.changed", { ...snap, isRecording: false, isFinishingCapture: true });
    expect(m.text()).toMatch(/Transcrevendo/);

    // Captured in this window.
    await m.push("onboarding.changed", { ...snap, practiceOutcome: "transcribed", practicePreview: "Hello from the practice pad", canContinuePractice: true, showsMicrophonePicker: false });
    expect(m.text()).toMatch(/Funcionou/);
    expect(m.text()).toContain("Hello from the practice pad");
    expect(m.text()).toMatch(/Capturado aqui mesmo/);
    expect(m.button("Continuar")!.disabled).toBe(false);

    // Delivered to another app.
    await m.push("onboarding.changed", { ...snap, practiceOutcome: "transcribed", practicePreview: "Hello Notes", deliveredAppName: "Notes", canContinuePractice: true, showsMicrophonePicker: false });
    expect(m.text()).toMatch(/Enviado para Notes/);

    await m.push("onboarding.changed", { ...snap, practiceOutcome: "transcribed", practicePreview: "Hello Notes", canContinuePractice: true });
    await m.click(m.button("Continuar"));
    expect(currentStep(m)).toBe("done");
    expect(m.text()).toMatch(/Tudo pronto/);
    expect(m.text()).toMatch(/Ditar em qualquer lugar/);
    expect(m.text()).toMatch(/Memo de voz/);
    expect(m.text()).toMatch(/Reuniões/);
    expect(m.host.querySelectorAll(".onb-shortcuts .key").length).toBeGreaterThanOrEqual(3);
    // A real Base UI switch, not a raw checkbox.
    const sw = m.host.querySelector('.onb-agent [role="switch"]');
    expect(sw).not.toBeNull();
    expect(sw!.getAttribute("aria-checked")).toBe("true");
    expect(m.host.querySelector('input[type="checkbox"]:not([aria-hidden="true"])')).toBeNull();

    await m.click(m.button("Começar a usar o Entrelinhas"));
    expect(lastCalls).toContainEqual({ method: "onboarding.finish", params: { enableAgentAccess: true } });
  });

  it("finishes with agent access off when the switch is turned off", async () => {
    const m = await mount("onbStep=done");
    const sw = m.host.querySelector('.onb-agent [role="switch"]')!;
    await m.click(sw);
    expect(sw.getAttribute("aria-checked")).toBe("false");
    await m.click(m.button("Começar a usar o Entrelinhas"));
    expect(lastCalls).toContainEqual({ method: "onboarding.finish", params: { enableAgentAccess: false } });
  });

  it("skips the Access step when everything is already allowed", async () => {
    const m = await mount("onbPerms=granted");
    expect(stepLabels(m)).toEqual(["Boas-vindas", "Privacidade", "Testar", "Pronto"]);
    await m.click(m.button("Começar"));
    expect(currentStep(m)).toBe("local");
    await m.click(m.button("Voltar"));
    expect(currentStep(m)).toBe("welcome");
  });
});

describe("fresh Windows flow", () => {
  it("goes straight to practice with a mic, with PC keycaps, and Back returns to welcome", async () => {
    const m = await mount("platform=win&onbPerms=granted");
    expect(stepLabels(m)).toEqual(["Boas-vindas", "Privacidade", "Testar", "Pronto"]);
    expect(m.text()).toMatch(/neste computador/);
    await m.click(m.button("Começar"));
    await m.click(m.button("Continuar"));
    expect(currentStep(m)).toBe("practice");
    const cap = m.host.querySelector(".onb-caps-hero .key")!;
    expect(cap.getAttribute("data-platform")).toBe("pc");
    expect(cap.textContent).toMatch(/Alt/);
    expect(m.text()).toMatch(/Segure Alt direito e leia isto/);
    await m.click(m.button("Voltar"));
    await m.click(m.button("Voltar"));
    expect(currentStep(m)).toBe("welcome");
  });

  it("shows microphone recovery without a mic and unlocks once one appears", async () => {
    const m = await mount("platform=win&onbPerms=missing");
    await m.click(m.button("Começar"));
    expect(currentStep(m)).toBe("permissions");
    expect(m.text()).toMatch(/Conecte um microfone/);
    expect(m.text()).not.toMatch(/Acessibilidade/);
    expect(m.button("Verificar de novo")).toBeDefined();
    expect(m.button("Abrir configurações")).toBeDefined();
    expect(m.button("Continuar")!.disabled).toBe(true);

    // A mic is plugged in: the next snapshot unlocks the step.
    const snap = await snapshot();
    await m.push("onboarding.changed", { ...snap, permissions: { ...snap.permissions, microphone: true } });
    expect(m.text()).toMatch(/Microfone conectado/);
    expect(m.button("Continuar")!.disabled).toBe(false);
  });
});

describe("the cloud question", () => {
  const radios = (m: Mounted) => [...m.host.querySelectorAll<HTMLInputElement>('.onb-choice input[type="radio"]')];

  it("starts with the cloud allowed and no model list", async () => {
    const m = await mount("onbStep=local&noModels");
    expect(radios(m).map((r) => r.checked)).toEqual([false, true]);
    expect(m.host.querySelector(".ls")).toBeNull();
    expect(m.button("Continuar")!.disabled).toBe(false);
  });

  it("picking 100% local turns the mode on and lists what to download", async () => {
    const m = await mount("onbStep=local&noModels&aiMem=32");
    await m.click(radios(m)[0]);
    expect(lastCalls).toContainEqual({ method: "onboarding.setLocalOnly", params: { enabled: true } });
    for (let i = 0; i < 40 && m.host.querySelectorAll(".ls-part").length < 5; i++) await m.flush();
    const rows = [...m.host.querySelectorAll(".ls-part")].map((r) => r.getAttribute("data-part"));
    expect(rows).toEqual(["dictation", "meeting", "speakers", "ai", "captions"]);
    expect(m.text()).toMatch(/Faltam 12,1 GB/);
    // Going on starts the downloads; leaving them for later is there too.
    expect(m.button("Baixar e continuar")!.disabled).toBe(false);
    expect(m.button("Baixar depois")).toBeDefined();

    await m.click(radios(m)[1]);
    expect(lastCalls).toContainEqual({ method: "onboarding.setLocalOnly", params: { enabled: false } });
    expect(m.host.querySelector(".ls")).toBeNull();
  });

  it("goes on to the practice with the downloads started, without waiting for them", async () => {
    const started: string[] = [];
    const noted = (method: string): Stub => async (_p, real) => { started.push(method); return real(method === "ai.installLocalModel" ? "ai.status" : "models.list"); };
    const methods = ["models.downloadDictation", "models.downloadMeeting", "models.ensureSpeakers", "ai.installLocalModel", "captions.installDraft"];
    const m = await mount("onbStep=local&noModels&local&aiMem=32", { stubs: Object.fromEntries(methods.map((x) => [x, noted(x)])) });
    for (let i = 0; i < 40 && !m.button("Baixar e continuar"); i++) await m.flush();
    await m.click(m.button("Baixar e continuar"));
    for (let i = 0; i < 80 && currentStep(m) !== "practice"; i++) await m.flush();
    expect(started).toEqual(methods);
    expect(currentStep(m)).toBe("practice");
  });

  it("doesn't offer agent access in the 100% local mode, nor turn it on", async () => {
    const m = await mount("onbStep=done&local");
    expect(m.host.querySelector(".onb-agent")).toBeNull();
    expect(m.text()).not.toMatch(/Legendas e interpretação/);
    await m.click(m.button("Começar a usar o Entrelinhas"));
    expect(lastCalls).toContainEqual({ method: "onboarding.finish", params: { enableAgentAccess: false } });
  });
});

describe("speech model states", () => {
  it("shows download progress and status", async () => {
    const m = await mount("onbStep=practice&onbModel=downloading");
    expect(m.text()).toMatch(/Preparando seu modelo de fala/);
    expect(m.text()).toContain("42%");
    expect(m.text()).toContain("Baixando o Cohere Transcribe 2 Nano…");
    expect(m.host.querySelector('.onb-bar[role="progressbar"]')?.getAttribute("aria-valuenow")).toBe("42");
  });

  it("shows the loading phase as indeterminate", async () => {
    const m = await mount("onbStep=practice&onbModel=loading");
    expect(m.text()).toMatch(/Quase pronto/);
    expect(m.text()).toContain("Carregando o modelo…");
    expect(m.host.querySelector(".onb-bar[data-indeterminate]")).not.toBeNull();
  });

  it("offers Retry and the skip escape hatch after a download error", async () => {
    const m = await mount("onbStep=practice&onbModel=error");
    expect(m.text()).toMatch(/não foi baixado/);
    expect(m.button("Tentar baixar de novo")).toBeDefined();
    expect(m.button("Pular por enquanto")).toBeDefined();
  });

  it("offers a download when the model never started", async () => {
    // Stubbed so the mock's timed download can't leak into later tests.
    const m = await mount("onbStep=practice&onbModel=missing", {
      stubs: {
        "onboarding.downloadModel": async (_p, real) => {
          const snap = (await real("onboarding.state")) as OnboardingSnapshot;
          return { ...snap, model: { ...snap.model, isDownloading: true, progress: 0.05, statusText: "Baixando o Cohere Transcribe 2 Nano…" } };
        },
      },
    });
    const dl = m.button("Baixar o Cohere Transcribe 2 Nano");
    expect(dl).toBeDefined();
    await m.click(dl);
    expect(lastCalls.some((c) => c.method === "onboarding.downloadModel")).toBe(true);
    expect(m.text()).toMatch(/Preparando seu modelo de fala/);
  });

  it("mentions the background download on the welcome step", async () => {
    const m = await mount("onbModel=downloading");
    expect(m.text()).toMatch(/Preparando o Cohere Transcribe 2 Nano em segundo plano · 42%/);
  });
});

describe("practice failures and recovery", () => {
  it("highlights the mic picker after a mic start failure", async () => {
    const m = await mount("onbStep=practice&onbPractice=micfail");
    expect(m.text()).toMatch(/O microfone não iniciou/i);
    expect(m.host.querySelector('.onb-ctl[data-attention] select[aria-label="Microfone"]')).not.toBeNull();
    expect(m.button("Verificar de novo")).toBeDefined();
    expect(m.button("Pular por enquanto")).toBeDefined();
  });

  it("coaches after an empty attempt and keeps skip on offer", async () => {
    const m = await mount("onbStep=practice");
    const snap = await snapshot();
    await m.push("onboarding.changed", { ...snap, failedAttempts: 1, lastFailureWasMicrophoneStart: false });
    expect(m.text()).toMatch(/Não deu para ouvir nada/);
    expect(m.button("Pular por enquanto")).toBeDefined();
    await m.push("onboarding.changed", { ...snap, failedAttempts: 2, skipReason: "attempt_failed" });
    expect(m.button("Pular por enquanto")).toBeDefined();
  });

  it("unlocks skip on timeout and skipping lands on Done", async () => {
    const m = await mount("onbStep=practice&onbPractice=timeout");
    await m.click(m.button("Pular por enquanto"));
    expect(currentStep(m)).toBe("done");
  });

  it("switches to Right Option in one click when fn is unreliable", async () => {
    const m = await mount("onbStep=practice&onbPractice=fn");
    expect(m.text()).toMatch(/emoji picker/);
    await m.click(m.button("Usar Right Option"));
    const snap = await snapshot();
    expect(snap.triggerKey).toBe("rightOption");
    expect(m.host.querySelector(".onb-note")).toBeNull();
    expect(m.text()).toMatch(/Segure Option direito e leia isto/);
  });
});

describe("already activated / reopened", () => {
  it("can continue at once or show a fresh test", async () => {
    const m = await mount("onbStep=practice&onbPractice=already");
    expect(m.text()).toMatch(/Você já ditou aqui antes/);
    expect(m.button("Continuar")!.disabled).toBe(false);
    const snap = await snapshot();
    await m.push("onboarding.changed", { ...snap, practicePreview: "A brand new test" });
    expect(m.text()).toMatch(/Funcionou/);
    expect(m.text()).toContain("A brand new test");
  });

  it("shows live listening and transcribing states when trying again after a preview", async () => {
    const m = await mount("onbStep=practice&onbPractice=transcribed");
    expect(m.text()).toMatch(/Funcionou/);
    const snap = await snapshot();

    await m.push("onboarding.changed", { ...snap, isRecording: true });
    expect(m.text()).toMatch(/Ouvindo/);
    expect(m.host.querySelector('[role="meter"]')).not.toBeNull();
    expect(m.host.querySelector(".onb-live-dot")).not.toBeNull();

    await m.push("onboarding.changed", { ...snap, isRecording: false, isFinishingCapture: true });
    expect(m.text()).toMatch(/Transcrevendo/);

    await m.push("onboarding.changed", { ...snap, isRecording: false, isFinishingCapture: false, practicePreview: "Second try worked" });
    expect(m.text()).toMatch(/Funcionou/);
    expect(m.text()).toContain("Second try worked");
  });
});

describe("done shortcuts", () => {
  it("shows Voice memo for non-Control triggers and hides it when Control is part of the trigger", async () => {
    const m = await mount("onbStep=done");
    expect(m.text()).toMatch(/Memo de voz/);
    const snap = await snapshot();

    await m.push("onboarding.changed", { ...snap, step: "done", triggerKey: "rightControl", triggerKeyLabel: "Right Ctrl" });
    expect(m.text()).not.toMatch(/Memo de voz/);

    await m.push("onboarding.changed", { ...snap, step: "done", triggerKey: "controlOption", triggerKeyLabel: "Ctrl + Alt" });
    expect(m.text()).not.toMatch(/Memo de voz/);

    await m.push("onboarding.changed", { ...snap, step: "done", triggerKey: "rightOption", triggerKeyLabel: "Right Option" });
    expect(m.text()).toMatch(/Memo de voz/);
  });
});

describe("bridge errors never leave the flow stuck", () => {
  it("shows setStep failures and re-enables the button", async () => {
    const m = await mount("onbPerms=granted", { failMethods: ["onboarding.setStep"] });
    await m.click(m.button("Começar"));
    expect(m.host.querySelector('[role="alert"]')?.textContent).toMatch(/bridge down/);
    expect(currentStep(m)).toBe("welcome");
    expect(m.button("Começar")!.disabled).toBe(false);
  });

  it("shows finish failures and lets the user retry", async () => {
    const m = await mount("onbStep=done", { failMethods: ["onboarding.finish"] });
    await m.click(m.button("Começar a usar o Entrelinhas"));
    expect(m.host.querySelector('[role="alert"]')?.textContent).toMatch(/onboarding.finish failed/);
    const btn = m.button("Começar a usar o Entrelinhas")!;
    expect(btn.disabled).toBe(false);
  });
});

describe("design rules", () => {
  it("uses no sparkle or star icons anywhere in onboarding", async () => {
    const here = dirname(fileURLToPath(import.meta.url));
    const src = readFileSync(join(here, "../screens/Onboarding.tsx"), "utf8");
    expect(src).not.toMatch(/sparkle|Icons\.star|[✨★✦⭐]/i);
    for (const q of ["onbStep=welcome", "onbStep=practice&onbPractice=transcribed", "onbStep=done"]) {
      const m = await mount(q);
      expect(m.host.innerHTML).not.toMatch(/sparkle|[✨★✦⭐]/i);
      m.unmount();
      mounted = null;
    }
  });

  it("keeps the native snapshot fields the UI relies on", () => {
    const here = dirname(fileURLToPath(import.meta.url));
    const repoRoot = resolve(here, "../../..");
    const rust = readFileSync(join(repoRoot, "Windows/src/app_state.rs"), "utf8");
    expect(rust).toMatch(/pub fn can_continue_practice/);
    expect(rust).toMatch(/pub fn skip_reason/);
  });
});
