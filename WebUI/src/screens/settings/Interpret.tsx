import { useEffect, useState } from "react";
import { Switch } from "@base-ui/react/switch";
import { call, onPush, type InterpretStatus } from "../../bridge";
import { SettingsSection } from "../../components/SettingsLayout";
import { sonioxPerHour } from "../../liveTools";
import { SettingsSelect } from "./shared";

type VoiceRow = { name: string; windows: boolean; local: boolean };

/** What "system" is in a language: the local voice (Pocket TTS), else Windows'. */
function systemVoiceName(row: VoiceRow): string {
  return row.local || !row.windows ? "Voz local" : "Voz do Windows";
}

function systemVoiceNote(row: VoiceRow): string {
  if (row.local) return "A voz local (Pocket TTS): roda neste computador, sem internet.";
  if (row.windows) return "A voz do Windows.";
  return `Não há voz local em ${row.name}: sem a ElevenLabs, nada é falado.`;
}

/** Settings › Ao vivo › Simultaneous interpretation: the talk key, the languages, the virtual
 *  mic, and the voice the meeting hears. The ElevenLabs key lives in Serviços e chaves, above.
 *  An error shows under the row whose action failed (`err.row`: "toggle", "cable", "voice:pt"…). */
export function InterpretSection() {
  const [st, setSt] = useState<InterpretStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [previewing, setPreviewing] = useState<string | null>(null);
  const [err, setErr] = useState<{ row: string; text: string } | null>(null);

  useEffect(() => {
    call("interpret.status").then(setSt).catch(() => undefined);
    return onPush((e) => {
      if (e.name === "interpret.changed") setSt(e.payload);
      // A Soniox key added or removed above changes what can be turned on here.
      if (e.name === "captions.changed") call("interpret.status").then(setSt).catch(() => undefined);
    });
  }, []);

  const run = async (row: string, fn: () => Promise<InterpretStatus>) => {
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
  const errFor = (row: string) => (err?.row === row ? err.text : null);

  const preview = async (lang: string) => {
    setPreviewing(lang);
    setErr(null);
    try {
      setSt(await call("interpret.preview", { lang }));
    } catch (e) {
      setErr({ row: `voice:${lang}`, text: e instanceof Error ? e.message : String(e) });
    } finally {
      setPreviewing(null);
    }
  };

  const on = Boolean(st?.enabled) && !st?.blocked;
  const keyLabel = st?.talkKeyLabel ?? "Ctrl direito";
  const target = st?.targetName ?? "inglês";
  const cable = st?.cable;
  const eleven = st?.eleven;
  const cableError = errFor("cable") ?? cable?.error ?? null;

  return (
    <SettingsSection
      id="sec-interpret"
      title="Interpretação simultânea"
      description="Segure uma tecla e fale em português: o Entrelinhas traduz e fala por você na reunião, no idioma dela."
      action={
        <span className={"set-badge" + (on ? " on" : "")}>
          <span className="set-dot" aria-hidden="true" />
          {on ? "Ligada" : "Desligada"}
        </span>
      }
    >
      <div className="set">
        <div>
          <b>Interpretação</b>
          <small>
            {st?.blocked
              ? "Usa a nuvem, e o modo 100% local está ligado. Ele se desliga em Privacidade."
              : !st?.hasSonioxKey
              ? "Precisa da chave do Soniox, em Serviços e chaves, no topo da página: é o Soniox que ouve e traduz."
              : on
                ? `Segure ${keyLabel}, fale e solte: a reunião ouve em ${target}. Nada é falado sem tradução, nem por cima da reunião nos alto-falantes (use fones).`
                : `Enquanto a tecla está apertada, sua voz vai para o Soniox, que cobra só esse tempo: cerca de ${sonioxPerHour()} por hora falada. A tradução é falada no microfone virtual.`}
          </small>
          {errFor("toggle") && <small className="set-err" role="alert">{errFor("toggle")}</small>}
        </div>
        <Switch.Root
          className="sw"
          checked={on}
          disabled={!st || busy || st.blocked || (!on && !st.hasSonioxKey)}
          onCheckedChange={(v) => void run("toggle", () => call("interpret.set", { enabled: v }))}
          aria-label="Interpretação simultânea"
        >
          <Switch.Thumb className="sw-th" />
        </Switch.Root>
      </div>

      <div className="set">
        <div>
          <b>Tecla para falar</b>
          <small>
            {st?.clashesWithDictation
              ? "É a mesma tecla do ditado: troque uma das duas para não começar os dois juntos."
              : (st?.talkKeyNote ?? "Segure enquanto fala; Esc cancela sem falar nada.")}
          </small>
          {errFor("talkKey") && <small className="set-err" role="alert">{errFor("talkKey")}</small>}
        </div>
        <SettingsSelect
          label="Tecla para falar"
          value={st?.talkKey ?? "rcontrol"}
          disabled={!st || busy}
          onChange={(talkKey) => void run("talkKey", () => call("interpret.set", { talkKey }))}
        >
          {(st?.talkKeys ?? []).map((k) => (
            <option key={k.name} value={k.name}>
              {k.label}
            </option>
          ))}
        </SettingsSelect>
      </div>

      <div className="set">
        <div>
          <b>Eu falo</b>
          <small>O idioma em que você fala com a tecla apertada.</small>
          {errFor("from") && <small className="set-err" role="alert">{errFor("from")}</small>}
        </div>
        <SettingsSelect
          label="Eu falo"
          value={st?.from ?? "pt"}
          disabled={!st || busy}
          onChange={(from) => void run("from", () => call("interpret.set", { from }))}
        >
          {(st?.languages ?? []).map((l) => (
            <option key={l.code} value={l.code}>
              {capitalize(l.name)}
            </option>
          ))}
        </SettingsSelect>
      </div>

      <div className="set">
        <div>
          <b>A reunião ouve</b>
          <small>
            {st?.to === "room"
              ? st.roomLang
                ? `O idioma que as legendas estão ouvindo: agora, ${target}.`
                : `O idioma que as legendas ouvirem na reunião; até lá, ${target}.`
              : `Sempre em ${target}.`}
          </small>
          {errFor("to") && <small className="set-err" role="alert">{errFor("to")}</small>}
        </div>
        <SettingsSelect
          label="A reunião ouve"
          value={st?.to ?? "room"}
          disabled={!st || busy}
          onChange={(to) => void run("to", () => call("interpret.set", { to }))}
        >
          <option value="room">O idioma da reunião</option>
          {(st?.languages ?? [])
            .filter((l) => l.code !== st?.from)
            .map((l) => (
              <option key={l.code} value={l.code}>
                {capitalize(l.name)}
              </option>
            ))}
        </SettingsSelect>
      </div>

      <div className="set">
        <div>
          <b>Microfone virtual</b>
          <small>
            {cable?.installing
              ? `VB-Cable: ${cable.installing}`
              : cable?.isDefaultSpeaker
                ? "O Windows passou a tocar o som do computador no CABLE Input, e você não ouve nada."
                : cable?.ready
                  ? "Pronto. Na reunião (Teams, Meet, Zoom), escolha “CABLE Output” como microfone."
                  : "A tradução é falada no VB-Cable, um microfone virtual gratuito da VB-Audio. A instalação pede permissão de administrador."}
          </small>
          {cableError && <small className="set-err" role="alert">{cableError}</small>}
        </div>
        {cable?.isDefaultSpeaker ? (
          <button type="button" className="btn p sm" disabled={!st || busy} onClick={() => void run("cable", () => call("interpret.restoreSpeaker"))}>
            Devolver o som
          </button>
        ) : cable?.ready ? (
          <span className="set-badge on">
            <span className="set-dot" aria-hidden="true" />
            Instalado
          </span>
        ) : (
          <button
            type="button"
            className="btn p sm"
            disabled={!st || busy || Boolean(cable?.installing)}
            onClick={() => void run("cable", () => call("interpret.installCable"))}
          >
            {cable?.installing ? "Aguarde…" : "Instalar"}
          </button>
        )}
      </div>

      {(st?.voices ?? []).map((row) => {
        const options = eleven?.voices ?? [];
        const ordered = [...options.filter((v) => v.language === row.lang), ...options.filter((v) => v.language !== row.lang)];
        const chosenKnown = row.chosen === "system" || ordered.some((v) => v.id === row.chosen);
        return (
          <div className="set" key={row.lang}>
            <div>
              <b>Voz em {row.name}</b>
              <small>
                {row.chosen === "system"
                  ? systemVoiceNote(row)
                  : (ordered.find((v) => v.id === row.chosen)?.tags ?? "ElevenLabs")}
              </small>
              {errFor(`voice:${row.lang}`) && <small className="set-err" role="alert">{errFor(`voice:${row.lang}`)}</small>}
            </div>
            <span className="wr-link-acts">
              <SettingsSelect
                label={`Voz em ${row.name}`}
                value={row.chosen}
                disabled={!st || busy}
                onChange={(voice) => void run(`voice:${row.lang}`, () => call("interpret.setVoice", { lang: row.lang, voice }))}
              >
                {!chosenKnown && <option value={row.chosen}>Carregando…</option>}
                {ordered.map((v) => (
                  <option key={v.id} value={v.id}>
                    {v.name}
                  </option>
                ))}
                {(row.local || row.windows || row.chosen === "system") && (
                  <option value="system">{systemVoiceName(row)}</option>
                )}
              </SettingsSelect>
              <button
                type="button"
                className="btn s sm"
                disabled={!st || busy || previewing !== null}
                onClick={() => void preview(row.lang)}
              >
                {previewing === row.lang ? "Tocando…" : "Ouvir"}
              </button>
            </span>
          </div>
        );
      })}

      {st?.last && (
        <div className="set">
          <div>
            <b>Última frase</b>
            <small>
              “{st.last.said}” → “{st.last.heard}” · voz {st.last.voice === "Windows" ? "do Windows" : st.last.voice === "local" ? "local" : "da ElevenLabs"}
            </small>
          </div>
        </div>
      )}

    </SettingsSection>
  );
}

function capitalize(s: string) {
  return s.charAt(0).toUpperCase() + s.slice(1);
}
