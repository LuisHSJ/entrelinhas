import { useCallback, useEffect, useState } from "react";
import { call, type LooseRecordings } from "../bridge";
import { sizeText } from "./LocalSetup";

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");

const counted = (n: number, one: string, many: string) => (n === 0 ? [] : [`${n} ${n === 1 ? one : many}`]);

/** "12 ditados ou comandos e 1 reunião (86 MB)". */
export function looseText({ dictations, meetings, bytes }: LooseRecordings): string {
  const parts = [
    ...counted(dictations, "ditado ou comando", "ditados ou comandos"),
    ...counted(meetings, "reunião", "reuniões"),
  ];
  return `${parts.join(" e ")} (${bytes < 1e6 ? "menos de 1 MB" : sizeText(bytes)})`;
}

function ClearButtons({ onClear }: { onClear: () => Promise<void> }) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  if (!confirming) {
    return <button className="btn s sm" type="button" onClick={() => setConfirming(true)}>Limpar…</button>;
  }
  const clear = async () => {
    setBusy(true);
    await onClear();
    setBusy(false);
    setConfirming(false);
  };
  return (
    <div className="wr-link-acts">
      <button className="btn sm danger" type="button" disabled={busy} onClick={() => void clear()}>
        {busy ? "Apagando…" : "Apagar para sempre"}
      </button>
      <button className="btn g sm" type="button" disabled={busy} onClick={() => setConfirming(false)}>Cancelar</button>
    </div>
  );
}

/**
 * Recordings left in the audio folder with no item in the app, and the button that erases them.
 * Shown only when there are any. `refresh` changing looks again.
 */
export function LooseRecordingsRow({ refresh }: { refresh: unknown }) {
  const [found, setFound] = useState<LooseRecordings | null>(null);
  const [done, setDone] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Not worth an error on the screen: without an answer the row just stays hidden.
  const look = useCallback(() => call("recordings.loose").then(setFound).catch(() => setFound(null)), []);
  useEffect(() => {
    void look();
  }, [look, refresh]);

  const clear = async () => {
    setError(null);
    try {
      await call("recordings.clearLoose");
      setDone(true);
    } catch (e) {
      setError(errorText(e));
    }
    await look();
  };

  const any = found !== null && found.dictations + found.meetings > 0;
  if (!any && !done) return null;
  return (
    <div className="set" id="sec-loose-recordings">
      <div>
        <b>Gravações sem item</b>
        {any
          ? <small>{looseText(found)} na pasta de áudio, sem aparecer no app. Sobraram de itens excluídos, comandos de voz e ditados cancelados ou que falharam.</small>
          : <small role="status">Gravações apagadas.</small>}
        {error && <small className="field-err" role="alert">{error}</small>}
      </div>
      {any && <ClearButtons onClear={clear} />}
    </div>
  );
}
