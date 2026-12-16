// @vitest-environment jsdom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AIActivityBanner, forgetActivityTimer } from "../components/AIStatusPill";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root;
let host: HTMLDivElement;

const banner = (timerKey: string) =>
  createElement(AIActivityBanner, { active: true, title: "Escrevendo a ata…", timerKey });
const shown = () => host.querySelector(".ai-act-timer")?.textContent ?? "";

beforeEach(() => {
  vi.useFakeTimers();
  host = document.createElement("div");
  document.body.appendChild(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.useRealTimers();
});

describe("AI activity timer", () => {
  it("keeps counting when the banner is shown again, as when switching tabs", () => {
    root = createRoot(host);
    act(() => root.render(banner("notes:a")));
    act(() => vi.advanceTimersByTime(5000));
    act(() => root.unmount());

    act(() => vi.advanceTimersByTime(2000));
    root = createRoot(host);
    act(() => root.render(banner("notes:a")));
    expect(shown()).toBe("7,0 s");
  });

  it("starts from zero once the activity was forgotten", () => {
    root = createRoot(host);
    act(() => root.render(banner("notes:b")));
    act(() => vi.advanceTimersByTime(4000));
    act(() => root.unmount());
    forgetActivityTimer("notes:b");

    root = createRoot(host);
    act(() => root.render(banner("notes:b")));
    expect(shown()).toBe("0,0 s");
  });
});
