import { useCallback, useEffect, useState } from "react";
import { call, onPush, type AppUpdateState } from "../bridge";

/** What the app knows about newer versions, kept current by `update.changed`. */
export function useAppUpdate(): { state: AppUpdateState | null; check: () => void; open: () => void } {
  const [state, setState] = useState<AppUpdateState | null>(null);
  useEffect(() => {
    let alive = true;
    call("app.updateState").then((s) => { if (alive) setState(s); }).catch(() => undefined);
    const off = onPush((e) => {
      if (e.name === "update.changed") setState(e.payload);
    });
    return () => { alive = false; off(); };
  }, []);
  const check = useCallback(() => {
    void call("app.checkForUpdates").then(() => call("app.updateState")).then(setState).catch(() => undefined);
  }, []);
  // Nothing installs itself: this opens the new version's page in the browser.
  const open = useCallback(() => { void call("app.relaunchForUpdate").catch(() => undefined); }, []);
  return { state, check, open };
}

/** The sidebar's word that a newer version exists. Shows nothing otherwise. */
export function UpdateNotice() {
  const { state, open } = useAppUpdate();
  if (!state?.available || !state.version) return null;
  return (
    <button type="button" className="update-notice" onClick={open} title="Abre a página da nova versão no navegador">
      <span className="update-dot" aria-hidden="true" />
      <span>Versão {state.version} disponível</span>
      <b>Baixar</b>
    </button>
  );
}

/** "Procurada hoje às 14:32", or why the last look gave no answer. */
export function updateStatusLine(state: AppUpdateState | null): string {
  if (!state) return "";
  if (state.checking) return "Procurando…";
  if (state.available && state.version) return `A versão ${state.version} está disponível.`;
  if (state.error) return state.error;
  if (!state.checkedAt) return "Ainda não procurei por versões novas.";
  const when = new Date(state.checkedAt);
  const time = when.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
  const sameDay = when.toDateString() === new Date().toDateString();
  return `Você está na versão mais recente. Conferido ${sameDay ? "hoje" : `em ${when.toLocaleDateString("pt-BR")}`} às ${time}.`;
}
