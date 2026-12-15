import { useEffect, useState, type ReactNode } from "react";
import { AlertDialog } from "@base-ui/react/alert-dialog";
import { call, onPush, type CaptionsStatus, type InterpretStatus } from "../../bridge";
import { SettingsSection } from "../../components/SettingsLayout";
import { sonioxPerHour } from "../../liveTools";

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Asks before a key goes: what stops working, in the button's own words. */
function RemoveKeyDialog({
  open,
  title,
  body,
  confirm,
  busy,
  onOpenChange,
  onConfirm,
}: {
  open: boolean;
  title: string;
  body: string;
  confirm: string;
  busy: boolean;
  onOpenChange: (open: boolean) => void;
  onConfirm: () => void;
}) {
  return (
    <AlertDialog.Root open={open} onOpenChange={(next) => { if (!busy) onOpenChange(next); }}>
      <AlertDialog.Portal>
        <AlertDialog.Backdrop className="scrim" />
        <AlertDialog.Popup className="mini-dialog">
          <AlertDialog.Title className="h2 sm">{title}</AlertDialog.Title>
          <AlertDialog.Description className="dlg-sub dlg-sub-full">{body}</AlertDialog.Description>
          <div className="dlg-a">
            <AlertDialog.Close className="btn g" disabled={busy}>Cancelar</AlertDialog.Close>
            <button type="button" className="btn danger" disabled={busy} onClick={onConfirm}>{confirm}</button>
          </div>
        </AlertDialog.Popup>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}

interface KeyRowProps {
  id: string;
  title: string;
  /** What the service does and costs; the saved-key line is added before it. */
  about: ReactNode;
  hasKey: boolean;
  keyHint: string | null;
  ready: boolean;
  /** A problem the service reported on its own (a refused key, a failed voice list). */
  problem: string | null;
  remove: { title: string; body: string; confirm: string };
  onSave: (key: string) => Promise<void>;
  onRemove: () => Promise<void>;
}

/** One service's key: paste and save, or see it's saved and remove it (after asking).
 *  Its errors stay under it, where the key is. */
function KeyRow({ id, title, about, hasKey, keyHint, ready, problem, remove, onSave, onRemove }: KeyRowProps) {
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);

  const act = async (fn: () => Promise<void>) => {
    setBusy(true);
    setErr(null);
    try {
      await fn();
      return true;
    } catch (e) {
      setErr(errText(e));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const save = () => {
    const key = draft.trim();
    if (!key) return;
    void act(() => onSave(key)).then((ok) => { if (ok) setDraft(""); });
  };

  const shown = err ?? problem;
  return (
    <div className="set" id={id}>
      <div>
        <b>{title}</b>
        <small>
          {hasKey && <>Guardada com segurança neste computador ({keyHint ?? "••••"}). </>}
          {about}
        </small>
        {shown && <small className="set-err" role="alert">{shown}</small>}
      </div>
      {hasKey ? (
        <button type="button" className="btn s sm" disabled={busy} onClick={() => setAsking(true)}>
          Remover
        </button>
      ) : (
        <span className="wr-link-acts">
          <input
            className="ai-input narrow mono"
            type="password"
            autoComplete="off"
            spellCheck={false}
            aria-label={title}
            placeholder="Cole a chave"
            disabled={!ready || busy}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") save();
            }}
          />
          <button type="button" className="btn s sm" disabled={!draft.trim() || busy} onClick={save}>
            Salvar
          </button>
        </span>
      )}
      <RemoveKeyDialog
        open={asking}
        busy={busy}
        {...remove}
        onOpenChange={setAsking}
        onConfirm={() => void act(onRemove).then((ok) => { if (ok) setAsking(false); })}
      />
    </div>
  );
}

function SonioxKeyRow({ st, onChange }: { st: CaptionsStatus | null; onChange: (st: CaptionsStatus) => void }) {
  const hasKey = Boolean(st?.hasKey);
  // A refused key is the subtitles' error, but it belongs here, by the key.
  const refused = st?.error && /chave/i.test(st.error) ? st.error : null;
  return (
    <KeyRow
      id="sec-soniox-key"
      title="Chave do Soniox"
      about={<>Ouve e traduz para as legendas, a interpretação e as reuniões ao vivo: cerca de {sonioxPerHour()} por hora de áudio.{hasKey ? "" : " Crie a chave em console.soniox.com."}</>}
      hasKey={hasKey}
      keyHint={st?.keyHint ?? null}
      ready={st !== null}
      problem={refused}
      remove={{
        title: "Remover a chave do Soniox?",
        body: "A interpretação para, as legendas passam a ser feitas neste computador e as reuniões são transcritas aqui depois de acabarem. Para voltar, cole a chave de novo.",
        confirm: "Remover chave",
      }}
      onSave={async (key) => onChange(await call("captions.setKey", { key }))}
      onRemove={async () => onChange(await call("captions.clearKey"))}
    />
  );
}

function ElevenKeyRow({ st, onChange }: { st: InterpretStatus | null; onChange: (st: InterpretStatus) => void }) {
  const eleven = st?.eleven;
  const hasKey = Boolean(eleven?.hasKey);
  return (
    <KeyRow
      id="sec-eleven-key"
      title="Chave da ElevenLabs"
      about={
        hasKey
          ? "Fala a interpretação com vozes naturais. Cada frase vai para a ElevenLabs, que a guarda no histórico da conta e desconta dos créditos dela."
          : "Opcional: vozes naturais para a interpretação, inclusive a sua clonada. Sem a chave, a reunião ouve a voz local, que roda neste computador."
      }
      hasKey={hasKey}
      keyHint={eleven?.keyHint ?? null}
      ready={st !== null}
      problem={eleven?.error ?? null}
      remove={{
        title: "Remover a chave da ElevenLabs?",
        body: "A interpretação passa a falar com a voz local ou a do Windows, onde houver. Para voltar às vozes da ElevenLabs, cole a chave de novo.",
        confirm: "Remover chave",
      }}
      onSave={async (key) => onChange(await call("interpret.setElevenKey", { key }))}
      onRemove={async () => onChange(await call("interpret.clearElevenKey"))}
    />
  );
}

/** Settings › Ao vivo › Serviços e chaves: the two cloud services the live features use, what
 *  each costs, and their keys, side by side. Soniox hears (subtitles, interpretation, live
 *  meetings); ElevenLabs only speaks the interpretation, and is optional. */
export function LiveServicesSection() {
  const [captions, setCaptions] = useState<CaptionsStatus | null>(null);
  const [interpret, setInterpret] = useState<InterpretStatus | null>(null);

  useEffect(() => {
    call("captions.status").then(setCaptions).catch(() => undefined);
    call("interpret.status").then(setInterpret).catch(() => undefined);
    return onPush((e) => {
      if (e.name === "captions.changed") setCaptions(e.payload);
      if (e.name === "interpret.changed") setInterpret(e.payload);
    });
  }, []);

  return (
    <SettingsSection
      id="sec-live-services"
      title="Serviços e chaves"
      description="A interpretação ouve e fala pela nuvem, e as legendas também podem usar o Soniox. Cada serviço tem a sua chave, e o uso é cobrado na sua conta."
    >
      {captions?.blocked && (
        <p className="set-card-desc" id="live-local-only" role="note">
          O modo 100% local está ligado: nada desta página vai para a nuvem. As legendas são feitas neste computador, e a interpretação fica desligada. As chaves continuam guardadas. Para usá-las, desligue o modo em Configurações › Privacidade.
        </p>
      )}
      <SonioxKeyRow st={captions} onChange={setCaptions} />
      <ElevenKeyRow st={interpret} onChange={setInterpret} />
    </SettingsSection>
  );
}
