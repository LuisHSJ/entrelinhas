import { Component, useEffect, useState, type ErrorInfo, type ReactNode } from "react";

/** What went wrong, in words fit to show: the bridge rejects with an Error or `{ error }`. */
export function errorMessage(e: unknown): string {
  if (e instanceof Error) return e.message;
  if (typeof e === "string") return e;
  if (e && typeof e === "object") {
    const o = e as { error?: unknown; message?: unknown };
    if (typeof o.error === "string") return o.error;
    if (typeof o.message === "string") return o.message;
  }
  return "";
}

/** A short message at the bottom of the main window, with at most one thing to do about it. */
export interface Notice {
  text: string;
  actionLabel?: string;
  onAction?: () => void;
  /** How long it stays (default 7 s). */
  ms?: number;
}

type Listener = (notice: Notice) => void;
const listeners = new Set<Listener>();

/** Shows a failure to the user (a toast at the bottom of the main window). */
export function reportError(message: string) {
  for (const l of listeners) l({ text: message });
}

/** Shows something that happened, with a way back ("Desfazer") when there is one. */
export function notify(notice: Notice) {
  for (const l of listeners) l(notice);
}

const TOAST_MS = 7000;

/**
 * The window's one place for failures nobody handled: a request to the app that was rejected
 * with no `catch` used to fail in silence (the button just did nothing).
 */
export function ErrorToasts() {
  const [toasts, setToasts] = useState<(Notice & { id: number })[]>([]);
  useEffect(() => {
    let next = 1;
    const timers = new Set<ReturnType<typeof setTimeout>>();
    const show: Listener = (notice) => {
      const text = notice.text.trim() || "Algo não funcionou. Tente de novo.";
      const id = next++;
      // The same failure twice in a row (a retry, two listeners) is one toast; a notice with
      // something to do is always its own.
      setToasts((list) => (!notice.onAction && list.some((t) => t.text === text) ? list : [...list.slice(-2), { ...notice, id, text }]));
      const timer = setTimeout(() => {
        timers.delete(timer);
        setToasts((list) => list.filter((t) => t.id !== id));
      }, notice.ms ?? TOAST_MS);
      timers.add(timer);
    };
    const onRejection = (e: PromiseRejectionEvent) => {
      console.error(e.reason);
      show({ text: errorMessage(e.reason) });
    };
    listeners.add(show);
    window.addEventListener("unhandledrejection", onRejection);
    return () => {
      listeners.delete(show);
      window.removeEventListener("unhandledrejection", onRejection);
      for (const t of timers) clearTimeout(t);
    };
  }, []);
  if (toasts.length === 0) return null;
  return (
    <div className="app-toasts" role="alert">
      {toasts.map((t) => (
        <div key={t.id} className="app-toast">
          <span>{t.text}</span>
          {t.onAction && (
            <button
              type="button"
              className="app-toast-act"
              onClick={() => { t.onAction?.(); setToasts((list) => list.filter((x) => x.id !== t.id)); }}
            >
              {t.actionLabel ?? "Desfazer"}
            </button>
          )}
          <button type="button" aria-label="Fechar aviso" onClick={() => setToasts((list) => list.filter((x) => x.id !== t.id))}>×</button>
        </div>
      ))}
    </div>
  );
}

/** A screen that broke while drawing no longer leaves a blank window: it says so and reloads. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  override state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override componentDidCatch(error: Error, info: ErrorInfo) {
    console.error(error, info.componentStack);
  }

  override render() {
    if (!this.state.failed) return this.props.children;
    return (
      <div className="app-crash" role="alert">
        <h1>Esta tela travou</h1>
        <p>Seus ditados e reuniões continuam salvos. Recarregue para voltar ao Entrelinhas.</p>
        <button type="button" className="btn primary" onClick={() => location.reload()}>Recarregar</button>
      </div>
    );
  }
}
