import { useCallback, useEffect, useRef, useState } from "react";
import { call, onPush, type AIStatus, type BuiltinAIModel, type BuiltinAIStatus, type CaptionsStatus, type ModelsSnapshot } from "../bridge";
import { sharedWeightsOf } from "../modelCatalog";
import { Icons } from "./Icons";
import "../screens.css";

// What the 100% local mode needs on this computer, in one list: each model, its size, and whether
// it is here. Shown in the welcome guide and in Configurações › Privacidade. Downloads go on in
// the background, so nobody waits on this screen.

export interface LocalPart {
  id: "dictation" | "meeting" | "speakers" | "ai" | "captions";
  title: string;
  /** The model and what it does. */
  about: string;
  bytes: number;
  state: "ready" | "downloading" | "missing";
  /** 0…1 while downloading. */
  progress: number;
  error: string | null;
  /** Left out of "Baixar tudo": this computer would struggle with it (said in `warn`). */
  optional: boolean;
  warn: string | null;
  /** It can't be downloaded here (an incomplete install). */
  unavailable: boolean;
  modelId: string;
}

/** "~2,4 GB" / "~402 MB" → bytes. */
export function labelBytes(label: string): number {
  const [, amount = "0", unit = "MB"] = /([\d.,]+)\s*(GB|MB)/i.exec(label) ?? [];
  return Number(amount.replace(",", ".")) * (unit.toUpperCase() === "GB" ? 1e9 : 1e6);
}

export function sizeText(bytes: number): string {
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1).replace(".", ",")} GB` : `${Math.round(bytes / 1e6)} MB`;
}

const partState = (m: { isDownloaded: boolean; isDownloading: boolean }): LocalPart["state"] =>
  m.isDownloaded ? "ready" : m.isDownloading ? "downloading" : "missing";

const FITS = { optional: false, warn: null, unavailable: false };

/** The first that `wanted` picks, else the first there is. */
const pick = <T,>(list: T[], ...wanted: ((m: T) => boolean)[]): T | undefined => {
  for (const w of wanted) {
    const hit = list.find(w);
    if (hit) return hit;
  }
  return list.at(0);
};

function speechParts(models: ModelsSnapshot): LocalPart[] {
  const dictation = pick(models.dictation, (m) => m.id === models.activeDictationModelId);
  const meeting = pick(models.meeting, (m) => m.id === models.activeMeetingBackendId);
  // Every entry of this list is the same file.
  const speaker = pick(models.speakers, (m) => m.isDownloading, (m) => !m.isDownloaded);
  const part = (
    id: "dictation" | "meeting" | "speakers",
    title: string,
    m: { id: string; sizeLabel: string; isDownloaded: boolean; isDownloading: boolean; downloadProgress: number; error?: string | null },
    about: string,
  ): LocalPart => ({
    ...FITS, id, title, about, bytes: labelBytes(m.sizeLabel), state: partState(m), progress: m.downloadProgress, error: m.error ?? null, modelId: m.id,
  });
  // On a computer without a graphics card both are the same file: one line, one download.
  const shared = dictation !== undefined && meeting !== undefined && sharedWeightsOf(meeting.id) === dictation.id;
  return [
    ...(dictation ? [part(
      "dictation",
      shared ? "Ditado e reuniões" : "Ditado",
      dictation,
      `${dictation.displayName}: escreve o que você fala${shared ? " e transcreve a reunião quando ela acaba" : ""}.`,
    )] : []),
    ...(meeting && !shared ? [part("meeting", "Reuniões", meeting, `${meeting.displayName}: transcreve a reunião quando ela acaba.`)] : []),
    ...(speaker ? [part("speakers", "Quem falou", speaker, "Separa os participantes na transcrição.")] : []),
  ];
}

/** Measured with the E4B on a 2024 laptop with its graphics turned off: 48 minutes of meeting in 7. */
export const WITHOUT_CARD = "Este PC não tem uma placa de vídeo que ajude: a ata de uma reunião de 1 hora leva uns 10 minutos num processador atual, e mais num antigo.";

/** What to know before downloading the AI: it can't run here, or this computer would struggle. */
function aiWarning(b: BuiltinAIStatus, installed: boolean): string | null {
  if (!b.serverFound) return "Esta instalação veio sem o servidor de IA local; reinstale o Entrelinhas para usar.";
  if (b.lowMemory && !installed) {
    return `Este PC tem ${b.memoryGb} GB de memória: a ata pode demorar muito ou não caber. Sem ela, você continua com a transcrição completa.`;
  }
  return b.graphics === "none" ? WITHOUT_CARD : null;
}

function aiState(b: BuiltinAIStatus, model: BuiltinAIModel): Pick<LocalPart, "state" | "progress"> {
  if (model.installed) return { state: "ready", progress: 1 };
  if (b.installing?.id !== model.id) return { state: "missing", progress: 0 };
  return { state: "downloading", progress: b.installing.doneBytes / Math.max(1, b.installing.totalBytes) };
}

function aiPart(ai: AIStatus): LocalPart | null {
  const b = ai.localAI.builtin;
  const model = b?.models.find((m) => m.id === b.selected);
  if (!b || !model) return null;
  return {
    id: "ai",
    title: "Atas e perguntas",
    about: `${model.name}: escreve as atas e responde sobre as reuniões.`,
    bytes: model.sizeBytes,
    ...aiState(b, model),
    error: b.error?.id === model.id ? b.error.message : null,
    optional: b.lowMemory,
    warn: aiWarning(b, model.installed),
    unavailable: !b.serverFound,
    modelId: model.id,
  };
}

function captionsPart({ draftModels: m }: CaptionsStatus): LocalPart {
  return {
    ...FITS,
    id: "captions",
    title: "Legendas ao vivo",
    about: "Ouvem inglês, espanhol e línguas próximas e mostram em português.",
    bytes: m.megabytes * 1e6,
    state: partState({ isDownloaded: m.installed, isDownloading: m.progress !== null }),
    progress: m.progress ?? 0,
    error: m.error,
    modelId: "captions",
  };
}

export function localParts(models: ModelsSnapshot | null, ai: AIStatus | null, captions: CaptionsStatus | null): LocalPart[] {
  const notes = ai && aiPart(ai);
  return [...(models ? speechParts(models) : []), ...(notes ? [notes] : []), ...(captions ? [captionsPart(captions)] : [])];
}

/** What "Baixar tudo" takes: what is missing and suits this computer. */
export const partsToDownload = (parts: LocalPart[]) =>
  parts.filter((p) => p.state === "missing" && !p.optional && !p.unavailable);

function download(part: LocalPart): Promise<unknown> {
  switch (part.id) {
    case "dictation": return call("models.downloadDictation", { id: part.modelId });
    case "meeting": return call("models.downloadMeeting", { id: part.modelId });
    case "speakers": return call("models.ensureSpeakers");
    case "ai": return call("ai.installLocalModel", { id: part.modelId });
    case "captions": return call("captions.installDraft");
  }
}

function PartRow({ part, busy, onDownload }: { part: LocalPart; busy: boolean; onDownload: () => void }) {
  const pct = Math.floor(Math.max(0, Math.min(1, part.progress)) * 100);
  return (
    <div className="set ls-part" data-part={part.id} data-state={part.state}>
      <div>
        <b>{part.title}</b>
        <small>{part.about}</small>
        {part.warn && <small className="ls-warn">{part.warn}</small>}
        {part.state === "downloading" && (
          <span className="ls-bar mdl-bar" role="progressbar" aria-label={`Download: ${part.title}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
            <span style={{ width: `${pct}%` }} />
          </span>
        )}
        {part.error && part.state !== "downloading" && <small className="set-err" role="alert">{part.error}</small>}
      </div>
      <span className="ls-act">
        {part.state === "ready" ? (
          <span className="ls-ok"><Icons.check />Pronto</span>
        ) : part.state === "downloading" ? (
          <span className="ls-size">{pct}% de {sizeText(part.bytes)}</span>
        ) : (
          <>
            <span className="ls-size">{sizeText(part.bytes)}</span>
            {!part.unavailable && (
              <button type="button" className="btn s sm" disabled={busy} onClick={onDownload} aria-label={`Baixar: ${part.title}`}>
                {part.error ? "Tentar de novo" : "Baixar"}
              </button>
            )}
          </>
        )}
      </span>
    </div>
  );
}

/** The line over the list: how much is left, or that nothing is. */
function summary(parts: LocalPart[], left: LocalPart[]): string {
  if (left.length > 0) return `Faltam ${sizeText(left.reduce((sum, p) => sum + p.bytes, 0))}. Baixa uma vez só e em segundo plano; depois funciona sem internet.`;
  if (parts.some((p) => p.state === "downloading")) return "Baixando em segundo plano. Pode continuar usando o Entrelinhas.";
  return "Tudo o que este computador precisa está aqui. Funciona sem internet.";
}

/** Starts every download of `parts`; each goes on in the background. Returns what didn't start. */
export async function startDownloads(parts: LocalPart[]): Promise<string | null> {
  const failed: string[] = [];
  for (const part of parts) {
    try {
      await download(part);
    } catch (e) {
      failed.push(`${part.title}: ${e instanceof Error ? e.message : String(e)}`);
    }
  }
  return failed.length > 0 ? failed.join(" ") : null;
}

/** `onLeft` hears what is still to download, for a screen whose own button does it (the welcome
 *  guide); the list then leaves its "Baixar tudo" out. */
export function LocalSetup({ onLeft }: { onLeft?: (left: LocalPart[]) => void }) {
  const [models, setModels] = useState<ModelsSnapshot | null>(null);
  const [ai, setAI] = useState<AIStatus | null>(null);
  const [captions, setCaptions] = useState<CaptionsStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadCaptions = useCallback(() => call("captions.status").then(setCaptions).catch(() => undefined), []);
  const loadAI = useCallback(() => call("ai.status").then(setAI).catch(() => undefined), []);
  useEffect(() => {
    call("models.list").then(setModels).catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
    void loadAI();
    void loadCaptions();
    return onPush((e) => {
      if (e.name === "captions.changed") setCaptions(e.payload);
      if (e.name !== "models.changed") return;
      setModels(e.payload);
      // The AI model's progress travels in its own status.
      void loadAI();
    });
  }, [loadAI, loadCaptions]);

  const parts = localParts(models, ai, captions);
  const left = partsToDownload(parts);

  // Every status in hand: before that, the list is only part of it.
  const loaded = models !== null && ai !== null && captions !== null;
  const leftKey = left.map((p) => p.modelId).join();
  const told = useRef<string | null>(null);
  useEffect(() => {
    if (!onLeft || !loaded || told.current === leftKey) return;
    told.current = leftKey;
    onLeft(left);
  }, [onLeft, loaded, leftKey, left]);

  const start = async (wanted: LocalPart[]) => {
    setBusy(true);
    setError(await startDownloads(wanted));
    await Promise.all([call("models.list").then(setModels).catch(() => undefined), loadAI(), loadCaptions()]);
    setBusy(false);
  };

  if (parts.length === 0) return error ? <p className="set-err" role="alert">{error}</p> : null;
  return (
    <div className="ls" role="group" aria-label="Modelos que rodam neste computador">
      <div className="ls-head">
        <small role="status">{summary(parts, left)}</small>
        {!onLeft && left.length > 1 && (
          <button type="button" className="btn s sm" disabled={busy} onClick={() => void start(left)}>
            <Icons.download />Baixar tudo ({sizeText(left.reduce((sum, p) => sum + p.bytes, 0))})
          </button>
        )}
      </div>
      {parts.map((part) => (
        <PartRow key={part.id} part={part} busy={busy} onDownload={() => void start([part])} />
      ))}
      {error && <p className="set-err" role="alert">{error}</p>}
    </div>
  );
}
