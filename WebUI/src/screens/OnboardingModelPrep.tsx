import type { OnboardingSnapshot } from "../bridge";

type Model = OnboardingSnapshot["model"];
type Phase = "error" | "downloading" | "loading" | "missing";

function phaseOf(m: Model): Phase {
  if (m.error) return "error";
  if (m.isDownloading) return "downloading";
  return m.statusText ? "loading" : "missing";
}

const ONCE = "Isso acontece uma vez só. Você pode testar o ditado assim que terminar.";
const COPY: Record<Phase, { title: string; lead: (name: string) => string; status: (name: string) => string; button: (name: string) => string }> = {
  error: {
    title: "O modelo de fala não foi baixado",
    lead: () => "Verifique sua conexão e tente de novo. Você também pode pular e configurar depois.",
    status: () => "Ainda não baixado",
    button: () => "Tentar baixar de novo",
  },
  downloading: { title: "Preparando seu modelo de fala", lead: () => ONCE, status: (name) => `Baixando o ${name}…`, button: () => "" },
  loading: { title: "Quase pronto", lead: () => ONCE, status: () => "Carregando o modelo…", button: () => "" },
  missing: {
    title: "Um download e depois tudo offline",
    lead: (name) => `O ${name} roda neste computador. Depois deste download único, ele funciona sem internet.`,
    status: () => "Ainda não baixado",
    button: (name) => `Baixar o ${name}`,
  },
};

function PrepBar({ name, pct, loading }: { name: string; pct: number; loading: boolean }) {
  return (
    <div className="onb-bar" role="progressbar" aria-label={`Download do ${name}`} aria-valuemin={0} aria-valuemax={100}
      aria-valuenow={loading ? undefined : pct} data-indeterminate={loading || undefined}>
      <span style={loading ? undefined : { width: `${pct}%` }} />
    </div>
  );
}

/** The practice step while the dictation model is still on its way. */
export function ModelPrep({ snap, pct, busy, onDownload }: { snap: OnboardingSnapshot; pct: number; busy: boolean; onDownload: () => void }) {
  const m = snap.model;
  const phase = phaseOf(m);
  const copy = COPY[phase];
  const moving = phase === "downloading" || phase === "loading";
  return (
    <div className="onb-prep">
      <h1 id="onb-h" className="onb-title">{copy.title}</h1>
      <p className="onb-lead">{copy.lead(m.displayName)}</p>
      <div className="onb-prep-card set-card">
        <div className="onb-prep-row">
          <b>{m.displayName}</b>
          {phase === "downloading" && <span className="onb-pct">{pct}%</span>}
        </div>
        {moving && <PrepBar name={m.displayName} pct={pct} loading={phase === "loading"} />}
        <small className={m.error ? "onb-prep-err" : undefined}>{m.error ?? m.statusText ?? copy.status(m.displayName)}</small>
        {!moving && (
          <button type="button" className="btn p" disabled={busy} onClick={onDownload}>{copy.button(m.displayName)}</button>
        )}
      </div>
    </div>
  );
}
