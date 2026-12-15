import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ConfirmButton } from "../components/ConfirmButton";
import { ErrorToasts, notify, reportError } from "../components/AppErrors";
import { updateStatusLine } from "../components/AppUpdate";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root | null = null;
let host: HTMLDivElement | null = null;

async function mount(el: ReturnType<typeof createElement>) {
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  await act(async () => { root?.render(el); });
  return host;
}

afterEach(async () => {
  await act(async () => { root?.unmount(); });
  host?.remove();
  root = null;
  host = null;
  vi.useRealTimers();
});

describe("ConfirmButton", () => {
  it("asks before acting, and backs out on Manter or after a few seconds", async () => {
    vi.useFakeTimers();
    const onConfirm = vi.fn();
    const el = await mount(createElement(ConfirmButton, { className: "btn", question: "Excluir?", onConfirm, "aria-label": "Excluir atalho", children: "Excluir" }));
    const first = () => el.querySelector('button[aria-label="Excluir atalho"]') as HTMLButtonElement | null;

    await act(async () => { first()?.click(); });
    expect(onConfirm).not.toHaveBeenCalled();
    const [yes, keep] = Array.from(el.querySelectorAll(".confirm-ask button")) as HTMLButtonElement[];
    expect(yes?.textContent).toBe("Excluir?");
    await act(async () => { keep?.click(); });
    expect(first()).not.toBeNull();
    expect(onConfirm).not.toHaveBeenCalled();

    await act(async () => { first()?.click(); });
    await act(async () => { vi.advanceTimersByTime(5100); });
    expect(el.querySelector(".confirm-ask")).toBeNull();

    await act(async () => { first()?.click(); });
    await act(async () => { (el.querySelector(".confirm-yes") as HTMLButtonElement).click(); });
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });
});

describe("notices", () => {
  it("a notice with Desfazer runs its action once and goes away", async () => {
    const el = await mount(createElement(ErrorToasts));
    const undo = vi.fn();
    await act(async () => { notify({ text: "Ditado excluído.", actionLabel: "Desfazer", onAction: undo }); });
    const act1 = el.querySelector(".app-toast-act") as HTMLButtonElement;
    expect(act1.textContent).toBe("Desfazer");
    await act(async () => { act1.click(); });
    expect(undo).toHaveBeenCalledTimes(1);
    expect(el.querySelector(".app-toast")).toBeNull();
  });

  it("the same failure twice is one toast, two deletes are two", async () => {
    const el = await mount(createElement(ErrorToasts));
    await act(async () => { reportError("Sem conexão."); reportError("Sem conexão."); });
    expect(el.querySelectorAll(".app-toast").length).toBe(1);
    await act(async () => {
      notify({ text: "Ditado excluído.", onAction: () => undefined });
      notify({ text: "Ditado excluído.", onAction: () => undefined });
    });
    expect(el.querySelectorAll(".app-toast").length).toBe(3);
  });
});

describe("updateStatusLine", () => {
  const base = { available: false, version: null, displayVersion: "2.1.4", phase: null, title: null, subtitle: null, canRelaunch: false };
  it("says what the last look found", () => {
    expect(updateStatusLine({ ...base, checking: true })).toBe("Procurando…");
    expect(updateStatusLine({ ...base, available: true, version: "2.2.0" })).toBe("A versão 2.2.0 está disponível.");
    expect(updateStatusLine({ ...base, error: "Sem conexão para procurar versões novas." })).toBe("Sem conexão para procurar versões novas.");
    expect(updateStatusLine({ ...base })).toBe("Ainda não procurei por versões novas.");
    expect(updateStatusLine({ ...base, checkedAt: new Date().toISOString() })).toMatch(/^Você está na versão mais recente\. Conferido hoje às \d\d:\d\d\.$/);
  });
});
