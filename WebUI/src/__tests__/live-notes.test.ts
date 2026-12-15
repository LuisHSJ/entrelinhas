// @vitest-environment jsdom
import { createElement } from "react";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vitest";
import type { MeetingsToday } from "../bridge";
import { MeetingPanel } from "../components/MeetingPanel";
import { MeetingsProvider } from "../meetings";

// Notes typed in the live meeting panel must survive the panel being closed and
// opened again during the recording. They used to come back empty (the window's
// copy of the meeting still held the notes from when it started), and the next
// thing typed then replaced everything written before.

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const SESSION = "2026-12-15T15:00:00Z";
let root: Root;
let host: HTMLDivElement;
let sent: { text: string; session?: string | null }[];
let todayState: MeetingsToday;
let postMessage: Mock<(body: unknown) => Promise<unknown>>;

const settle = async () => {
  await act(async () => {
    await new Promise((r) => setTimeout(r, 0));
  });
};

const notesBox = () => host.querySelector<HTMLTextAreaElement>("textarea.mp-notes");

const typeInto = (box: HTMLTextAreaElement, value: string) => {
  const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
  act(() => {
    setter.call(box, value);
    box.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

const show = (panel: boolean) => {
  act(() => {
    root.render(createElement(MeetingsProvider, null, panel ? createElement(MeetingPanel, { onClose: () => {} }) : null));
  });
};

beforeEach(() => {
  sent = [];
  todayState = {
    calendarAccess: true,
    events: [],
    // What the app said when the recording started: no notes yet.
    live: { phase: "recording", title: "Planejamento", appName: "Teams", startedAt: SESSION, notes: "" },
    recentContinuable: null,
  };
  postMessage = vi.fn(async (body: unknown) => {
    const msg = body as { method: string; params: unknown };
          switch (msg.method) {
            case "meetings.today":
              return JSON.stringify(todayState);
            case "meetings.notes":
              sent.push(msg.params as { text: string; session?: string | null });
              return JSON.stringify({ ok: true });
            case "meetings.recipes":
            case "templates.list":
              return JSON.stringify([]);
            default:
              return JSON.stringify({ ok: true });
          }
  });
  window.webkit = { messageHandlers: { resonant: { postMessage } } };
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

describe("live meeting notes", () => {
  it("come back when the panel is closed and opened again", async () => {
    show(true);
    await settle();
    typeInto(notesBox()!, "- Decidimos lançar na sexta");

    show(false); // closing sends what was typed
    await settle();
    expect(sent.at(-1)).toEqual({ text: "- Decidimos lançar na sexta", session: SESSION });

    show(true);
    await settle();
    expect(notesBox()!.value).toBe("- Decidimos lançar na sexta");

    // Writing more keeps what was there.
    typeInto(notesBox()!, "- Decidimos lançar na sexta\n- Ana revisa o texto");
    show(false);
    await settle();
    expect(sent.at(-1)?.text).toBe("- Decidimos lançar na sexta\n- Ana revisa o texto");
  });

  it("follow an edit made in the other window", async () => {
    show(true);
    await settle();
    act(() => {
      window.__resonantPush?.("meeting.notes", { session: SESSION, text: "- Escrito no painel flutuante" });
    });
    await settle();
    expect(notesBox()!.value).toBe("- Escrito no painel flutuante");
  });

  it("ignore notes from another recording", async () => {
    show(true);
    await settle();
    act(() => {
      window.__resonantPush?.("meeting.notes", { session: "2026-12-15T09:00:00Z", text: "- De outra gravação" });
    });
    await settle();
    expect(notesBox()!.value).toBe("");
  });

  it("are not undone by a reload asked for before they were written", async () => {
    let answer: ((v: string) => void) | null = null;
    show(true);
    await settle();
    // A reload starts (as on "meeting.changed") and is slow to answer…
    postMessage.mockImplementationOnce(
      () => new Promise<string>((r) => { answer = r; }),
    );
    act(() => { window.__resonantPush?.("meeting.changed", null); });
    // …notes are written meanwhile, and the panel closes…
    typeInto(notesBox()!, "- Nota nova");
    show(false);
    await settle();
    // …then the old answer lands, still without them.
    await act(async () => { answer?.(JSON.stringify(todayState)); });
    await settle();
    show(true);
    await settle();
    expect(notesBox()!.value).toBe("- Nota nova");
  });
});
