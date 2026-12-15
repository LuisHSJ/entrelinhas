import { useEffect, useRef, useState } from "react";
import { Dialog } from "@base-ui/react/dialog";
import { call, onPush, type ImportProgress, type ImportSource } from "../bridge";
import { Icons } from "./Icons";
import logoAquaVoice from "../logos/import/aquavoice.png";
import logoFireflies from "../logos/import/fireflies.png";
import logoGranola from "../logos/import/granola.png";
import logoWisprFlow from "../logos/import/wisprflow.png";
import logoZoom from "../logos/import/zoom.png";

// Import from…: bring history over from other dictation and meeting apps.
// One row per app: what it brings and one action. Fireflies asks for the
// user's own API key inline; nothing is stored.

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");
const n = (x: number) => x.toLocaleString("pt-BR");
/** Each source's official app icon or mark, bundled so web-only apps (Fireflies, Aqua Voice) have one too. */
const LOGO: Record<ImportSource["id"], string> = {
  zoomLocal: logoZoom, wisprFlow: logoWisprFlow, aquaVoice: logoAquaVoice, fireflies: logoFireflies, granola: logoGranola,
};
const KEY_HELP: Record<string, string> = {
  fireflies: "No Fireflies, abra Settings › Developer settings. A chave não é salva.",
  aquaVoice: "Em app.aquavoice.com/api-dashboard, crie uma chave com acesso de leitura. A chave não é salva.",
  granola: "No Granola, abra Settings › Connectors › API keys (planos Business e Enterprise). A chave não é salva.",
};

function Row({ s, onDone }: { s: ImportSource; onDone: () => void }) {
  const [busy, setBusy] = useState(false);
  const [askKey, setAskKey] = useState(false);
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<string | null>(null);
  const meetings = s.kind === "meetings";
  const noun = meetings ? "reuniões" : "ditados";
  const nounOf = (x: number) => (x === 1 ? (meetings ? "reunião" : "ditado") : noun);
  // Agrees with the noun: "encontradas" for meetings, "encontrados" for dictations.
  const agree = (x: number, stem: string) => `${stem}${meetings ? "a" : "o"}${x === 1 ? "" : "s"}`;
  const [progress, setProgress] = useState<ImportProgress | null>(null);
  useEffect(() => onPush((e) => { if (e.name === "import.progress" && e.payload.source === s.id) setProgress(e.payload); }), [s.id]);
  const progressText = (p: ImportProgress) => {
    const of = p.total != null ? ` ${n(p.done)} de ${n(p.total)}` : p.done ? ` · ${n(p.done)} ${agree(p.done, "encontrad")}` : "";
    return { reading: "Lendo…", listing: `Procurando ${noun}…${p.done ? ` ${n(p.done)} até agora` : ""}`, fetching: `Baixando${of}`, transcribing: `Transcrevendo${of}`, saving: `Salvando${of}` }[p.phase] ?? `Importando${of}`;
  };

  const run = async () => {
    if (s.needsKey && !askKey) { setAskKey(true); return; }
    setBusy(true); setError(null); setResult(null); setProgress(null);
    try {
      const r = await call("import.run", { source: s.id, apiKey: s.needsKey ? key : undefined });
      setResult(r.imported === 0 && r.skipped > 0 ? `Já está tudo em dia · ${n(r.skipped)} ${nounOf(r.skipped)}`
        : `${n(r.imported)} ${nounOf(r.imported)} ${agree(r.imported, "importad")}${r.skipped ? ` · ${n(r.skipped)} ${r.skipped === 1 ? "já estava aqui" : "já estavam aqui"}` : ""}`);
      setAskKey(false); setKey("");
      onDone();
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(false); setProgress(null); }
  };

  // A source we don't ship a logo for yet falls back to the kind's own icon, as feed rows do.
  const KindIcon = s.kind === "meetings" ? Icons.meeting : Icons.dictation;
  const logo = LOGO[s.id];
  return (
    <li className="imp-row">
      <span className="imp-logo" aria-hidden="true">
        {logo ? <img src={logo} width={24} height={24} alt="" draggable={false} /> : <KindIcon />}
      </span>
      <span className="imp-w">
        <b>{s.name}</b>
        <small aria-live="polite">{busy ? (progress ? progressText(progress) : "Iniciando…") : result ?? s.detail}</small>
        {busy && (
          <span className="imp-bar" role="progressbar" aria-label={`Importando de ${s.name}`}
            aria-valuemin={0} aria-valuemax={progress?.total ?? undefined} aria-valuenow={progress?.total != null ? progress.done : undefined}>
            <i style={progress?.total ? { width: `${Math.max(2, (progress.done / Math.max(1, progress.total)) * 100)}%` } : undefined} className={progress?.total ? "" : "indeterminate"} />
          </span>
        )}
      </span>
      {askKey && !busy
        ? <button className="btn g sm" onClick={() => { setAskKey(false); setKey(""); setError(null); }}>Cancelar</button>
        : <button className="btn s sm" onClick={run} disabled={busy}>{busy ? "Importando…" : result ? "Importar de novo" : "Importar"}</button>}
      {askKey && !busy && (
        <form className="imp-key" noValidate onSubmit={(e) => { e.preventDefault(); if (key.trim()) run(); else setError(`Cole sua chave de API do ${s.name}.`); }}>
          <span className="imp-key-row">
            <label className="field">
              <span className="field-l">Chave de API</span>
              <input type="password" autoFocus autoComplete="off" spellCheck={false} value={key}
                onChange={(e) => { setKey(e.target.value); setError(null); }}
                aria-invalid={!!error} aria-describedby={`imp-help-${s.id}${error ? ` imp-err-${s.id}` : ""}`} />
            </label>
            <button className="btn p" type="submit" disabled={busy}>{busy ? "Importando…" : "Importar"}</button>
          </span>
          <p className="imp-help" id={`imp-help-${s.id}`}>{KEY_HELP[s.id] ?? "A chave não é salva."}</p>
          {error && <p className="field-err" id={`imp-err-${s.id}`} role="alert">{error}</p>}
        </form>
      )}
      {error && !askKey && <p className="field-err imp-err" role="alert">{error}</p>}
    </li>
  );
}

export function ImportDialog({ open, onOpenChange, onImported }: { open: boolean; onOpenChange: (o: boolean) => void; onImported: () => void }) {
  const [sources, setSources] = useState<ImportSource[] | null>(null);
  const popupRef = useRef<HTMLDivElement>(null);
  useEffect(() => { if (open) call("import.sources").then(setSources); }, [open]);
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="mini-dialog imp" ref={popupRef} initialFocus={(type) => (type === "keyboard" ? true : popupRef.current)}>
          <Dialog.Title className="h2 sm">Importar</Dialog.Title>
          <Dialog.Description className="dlg-sub">Traga seu histórico para cá. Importar de novo só adiciona o que for novo.</Dialog.Description>
          <ul className="imp-list">
            {(sources ?? []).filter((s) => s.available).map((s) => <Row key={s.id} s={s} onDone={onImported} />)}
          </ul>
          <div className="dlg-a"><Dialog.Close className="btn g">Concluir</Dialog.Close></div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
