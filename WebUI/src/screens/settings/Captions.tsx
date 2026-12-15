import { useEffect, useState } from "react";
import { Switch } from "@base-ui/react/switch";
import { call, onPush, type CaptionsEngine, type CaptionsStatus } from "../../bridge";
import { PresetSegmented, SettingsSection } from "../../components/SettingsLayout";
import { captionModelsSize, captionsState, sonioxPerHour } from "../../liveTools";

/** The rows a failed action belongs to, so its error shows right under it. */
type CaptionsRow = "toggle" | "engine" | "models" | "size" | "draft";

const ENGINES: { id: CaptionsEngine; label: string }[] = [
  { id: "local", label: "Este computador" },
  { id: "soniox", label: "Soniox (nuvem)" },
];

const pct = (progress: number) => `${Math.round(progress * 100)}%`;

const setUpLine = (st: CaptionsStatus) =>
  "Baixe os modelos, logo abaixo, para ligar." + (st.blocked || st.hasKey ? "" : " Com a chave do Soniox, acima, elas também funcionam pela nuvem.");

/** Under "Legendas": what they are doing, or what is missing. */
function toggleLine(st: CaptionsStatus): string {
  const soniox = st.engine === "soniox";
  switch (captionsState(st)) {
    case "nomodels":
      return setUpLine(st);
    case "paused":
      return `Em pausa: nada tocando há meio minuto${soniox ? ", e o Soniox não cobra" : ""}. Voltam sozinhas com o som.`;
    case "on":
      return `Ouvindo ${st.device ?? "o áudio do computador"}. Arraste a barra para mudar o lugar e alargue pelas bordas.`;
    case "off":
    case "error":
      return (soniox ? `Ligadas, custam cerca de ${sonioxPerHour()} por hora no Soniox; em pausa, nada. ` : "") + "Também ligam pelo ícone do Entrelinhas na bandeja.";
  }
}

function engineLine(st: CaptionsStatus | null): string {
  if (st?.engine === "soniox") return "O Soniox acerta mais, entende mais línguas e separa melhor as frases. O áudio vai para a nuvem e é cobrado por hora.";
  const here = "Grátis, sem internet, e nada sai daqui. Traduz inglês, espanhol e línguas próximas (francês, italiano, catalão, galego, romeno); expressões em inglês às vezes saem ao pé da letra.";
  return st && !st.secondHearing ? `${here} Com um modelo de ditado baixado, elas acertam mais.` : here;
}

function modelsLine(st: CaptionsStatus | null): string {
  const models = st?.draftModels;
  if (!st || !models) return "";
  if (models.progress !== null) return `Baixando… ${pct(models.progress)}`;
  if (st.engine === "local") {
    return models.installed
      ? "Prontos. Ouvem e traduzem aqui mesmo, e ocupam cerca de meio núcleo do processador enquanto alguém fala."
      : `Ouvem e traduzem aqui mesmo (${captionModelsSize(st)}). Baixam uma vez só.`;
  }
  return models.installed
    ? "Prontos. Para inglês, espanhol e línguas próximas, o rascunho é feito aqui e chega mais cedo; para as outras, pelo Google."
    : `Com eles (${captionModelsSize(st)}), o rascunho de inglês, espanhol e línguas próximas é feito aqui e chega mais cedo, e dá para legendar sem a nuvem. Sem eles, o texto ouvido vai também para o Google, que faz o rascunho de graça.`;
}

/** Where they are made: a choice for whoever has the Soniox key, a fact for everyone else. */
function EngineRow({ st, busy, error, onPick }: { st: CaptionsStatus | null; busy: boolean; error: string | null; onPick: (engine: CaptionsEngine) => void }) {
  if (!st?.hasKey || st.blocked) {
    return (
      <div className="set">
        <div>
          <b>Feitas neste computador</b>
          <small>{engineLine(st)}</small>
        </div>
      </div>
    );
  }
  const { installed } = st.draftModels;
  return (
    <div className="set">
      <div>
        <b>Onde são feitas</b>
        <small>{engineLine(st)}</small>
        {!installed && <small>Para usar este computador, baixe antes os modelos, logo abaixo.</small>}
        {error && <small className="set-err" role="alert">{error}</small>}
      </div>
      <PresetSegmented label="Onde as legendas são feitas" value={st.engine} options={ENGINES} disabled={busy || !installed} onChange={onPick} />
    </div>
  );
}

function ModelsRow({ st, busy, error, onRun }: { st: CaptionsStatus | null; busy: boolean; error: string | null; onRun: (method: "captions.installDraft" | "captions.removeDraft") => void }) {
  const installing = st?.draftModels.progress != null;
  const installed = Boolean(st?.draftModels.installed);
  return (
    <div className="set">
      <div>
        <b>Modelos neste computador</b>
        <small>{modelsLine(st)}</small>
        {error && <small className="set-err" role="alert">{error}</small>}
      </div>
      {installed ? (
        <button type="button" className="btn s sm" disabled={busy} onClick={() => onRun("captions.removeDraft")}>Remover</button>
      ) : (
        <button type="button" className="btn s sm" disabled={!st || busy || installing} onClick={() => onRun("captions.installDraft")}>
          {installing || !st ? "Aguarde…" : `Baixar (${captionModelsSize(st)})`}
        </button>
      )}
    </div>
  );
}

/** Settings › Ao vivo › Live subtitles: start/stop, where they are made, the models, the text
 *  size and the draft. The Soniox key lives in Serviços e chaves, above. */
export function CaptionsSection() {
  const [st, setSt] = useState<CaptionsStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<{ row: CaptionsRow; text: string } | null>(null);

  useEffect(() => {
    call("captions.status").then(setSt).catch(() => undefined);
    return onPush((e) => {
      if (e.name === "captions.changed") setSt(e.payload);
    });
  }, []);

  const run = async (row: CaptionsRow, fn: () => Promise<CaptionsStatus>) => {
    setBusy(true);
    setErr(null);
    try {
      setSt(await fn());
    } catch (e) {
      setErr({ row, text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(false);
    }
  };
  const errFor = (row: CaptionsRow) => (err?.row === row ? err.text : null);

  const size = st?.textSize ?? 18;
  // A refused key shows under the key, in Serviços e chaves; anything else the subtitles hit, here.
  const runError = errFor("toggle") ?? (st?.error && !/chave/i.test(st.error) ? st.error : null);

  return (
    <SettingsSection
      id="sec-captions"
      title="Legendas ao vivo"
      description="Mostra em português o que toca no computador (reuniões, vídeos, aulas) numa barra por cima das janelas."
      action={
        <span className={"set-badge" + (st?.running ? " on" : "")}>
          <span className="set-dot" aria-hidden="true" />
          {st?.running ? "Ligadas" : "Desligadas"}
        </span>
      }
    >
      <div className="set">
        <div>
          <b>Legendas</b>
          <small>
            {st && toggleLine(st)}
          </small>
          {runError && <small className="set-err" role="alert">{runError}</small>}
        </div>
        <button
          type="button"
          className={"btn sm " + (st?.running ? "s" : "p")}
          disabled={!st || busy || captionsState(st) === "nomodels"}
          onClick={() => void run("toggle", () => call(st?.running ? "captions.stop" : "captions.start"))}
        >
          {st?.running ? "Parar" : "Ligar"}
        </button>
      </div>

      <EngineRow st={st} busy={busy} error={errFor("engine")} onPick={(engine) => void run("engine", () => call("captions.setEngine", { engine }))} />
      <ModelsRow st={st} busy={busy} error={errFor("models") ?? st?.draftModels.error ?? null} onRun={(method) => void run("models", () => call(method))} />

      <div className="set">
        <div>
          <b>Tamanho da letra</b>
          <small>Também muda pelos botões A− e A+ da própria barra.</small>
          {errFor("size") && <small className="set-err" role="alert">{errFor("size")}</small>}
        </div>
        <span className="wr-link-acts">
          <button
            type="button"
            className="btn s sm"
            aria-label="Letra menor"
            disabled={!st || size <= 12}
            onClick={() => void run("size", () => call("captions.setTextSize", { size: size - 2 }))}
          >
            A−
          </button>
          <span className="cap-size" aria-live="polite">{size} px</span>
          <button
            type="button"
            className="btn s sm"
            aria-label="Letra maior"
            disabled={!st || size >= 40}
            onClick={() => void run("size", () => call("captions.setTextSize", { size: size + 2 }))}
          >
            A+
          </button>
        </span>
      </div>

      <div className="set">
        <div>
          <b>Rascunho da tradução</b>
          <small>
            {st?.engine === "local"
              ? "A frase definitiva sai quando a pessoa faz uma pausa. Enquanto isso, a barra mostra um rascunho mais apagado do que está sendo dito."
              : "O Soniox entrega a tradução um trecho de cada vez. Enquanto ela não chega, a barra mostra um rascunho mais apagado, que some quando a tradução do Soniox chega."}
          </small>
          {errFor("draft") && <small className="set-err" role="alert">{errFor("draft")}</small>}
        </div>
        <Switch.Root
          className="sw"
          checked={Boolean(st?.draft)}
          disabled={!st || busy}
          onCheckedChange={(v) => void run("draft", () => call("captions.setDraft", { on: v }))}
          aria-label="Rascunho da tradução"
        >
          <Switch.Thumb className="sw-th" />
        </Switch.Root>
      </div>
    </SettingsSection>
  );
}

/** What the row shows: why it can't be on, or what it does and costs. */
function meetingsLiveState(st: CaptionsStatus | null): { text: string; noKey: boolean; on: boolean; available: boolean } {
  const off = { noKey: false, on: false, available: false };
  if (st?.blocked) {
    return { ...off, text: "O modo 100% local está ligado: as reuniões são transcritas neste computador quando acabam, sem custo." };
  }
  if (st && !st.hasKey) {
    return { ...off, noKey: true, on: st.meetingsLive, text: "Precisa da chave do Soniox, na página Ao vivo. Sem ela, as reuniões são transcritas neste computador depois, sem custo." };
  }
  return {
    noKey: false,
    on: st?.meetingsLive === true,
    available: st !== null,
    text: `Ligado, o Soniox transcreve as reuniões gravadas enquanto acontecem, com quem falou cada trecho: cerca de ${sonioxPerHour(2)} por hora de chamada. Desligado ou sem internet, a transcrição é feita neste computador depois, sem custo.`,
  };
}

/** Settings › Reuniões › Gravação: whether Soniox transcribes recorded meetings as they happen.
 *  Needs the Soniox key, which lives on the Ao vivo page; without it, a link goes there. */
export function MeetingsLiveRow({ onOpenServices }: { onOpenServices?: () => void }) {
  const [st, setSt] = useState<CaptionsStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    call("captions.status").then(setSt).catch(() => undefined);
    return onPush((e) => {
      if (e.name === "captions.changed") setSt(e.payload);
    });
  }, []);

  const set = async (on: boolean) => {
    setBusy(true);
    setErr(null);
    try {
      setSt(await call("captions.setMeetingsLive", { on }));
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const { text, noKey, on, available } = meetingsLiveState(st);
  return (
    <div className="set" id="sec-meetings-live">
      <div>
        <b>Transcrever reuniões ao vivo</b>
        <small>
          {text}
        </small>
        {err && <small className="set-err" role="alert">{err}</small>}
      </div>
      {noKey && onOpenServices ? (
        <button type="button" className="btn s sm" onClick={onOpenServices}>Adicionar chave</button>
      ) : (
        <Switch.Root
          className="sw"
          checked={on}
          disabled={busy || !available}
          onCheckedChange={(v) => void set(v)}
          aria-label="Transcrever reuniões ao vivo"
        >
          <Switch.Thumb className="sw-th" />
        </Switch.Root>
      )}
    </div>
  );
}
