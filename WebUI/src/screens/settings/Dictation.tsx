import { useEffect, useState } from "react";
import { call, type FullSettings } from "../../bridge";
import { Icons } from "../../components/Icons";
import { KeyCapture } from "../../components/KeyCapture";
import { Keys, chordName } from "../../components/Keys";
import { LanguagePrimingSection } from "../../components/LanguagePriming";
import { TriggerKeyboard, triggerChords } from "../../components/TriggerKeyboard";
import {
  SettingsAdvanced,
  SettingsHead,
  SettingsNavRow,
  SettingsRow,
  SettingsSection,
} from "../../components/SettingsLayout";
import { displayKeyLabel, hotkeyInfo, triggerOnlyDictates, triggerOptionLabel } from "../../hotkeys";
import { dictationModelLanguageWarning, recommendDictationModel } from "../../modelRecommend";
import { byPlatform, isWindowsPlatform, localizeCopy, modShortcut } from "../../platform";
import type { SettingsPage, SettingsView } from "../../settingsNav";
import { useModels } from "../SettingsModels";
import { WritingAdvanced, WritingStyleRow } from "../Writing";
import { MicCheck, SettingsError, SettingsSelect, ToggleRow, useMicTest } from "./shared";
import { errorText, useFullSettings, type UpdateSettings } from "./useFullSettings";

/** True when the Spacebar hands-free lock toggle applies (always in Hold mode, or in Toggle mode when Memo is available). */
export function showsSpacebarLockToggle(
  s: Pick<FullSettings, "hotkeyTrigger" | "hotkeyTriggerLabel" | "hotkeyMode" | "hotkeyShortcutsLegend" | "hotkeyAlternateTriggers"> | null,
): boolean {
  const isHoldMode = (s?.hotkeyMode ?? "hold") === "hold";
  return isHoldMode || hotkeyInfo(s).memoAvailable;
}

/** Settings › Dictation. On the page: trigger key, Hold/Toggle, microphone,
 *  languages, speech model, writing style, vocabulary, the memo shortcut and
 *  Auto-press Enter. Everything else is in Advanced. */
export function DictationSettings({
  onNavigate,
  onBack,
}: {
  onNavigate: (page: SettingsPage | SettingsView, anchor?: string | null) => void;
  onBack?: () => void;
}) {
  const { s, setS, error, setError, load, update } = useFullSettings();
  const mic = useMicTest(setError);
  const [vocabCount, setVocabCount] = useState<number | null>(null);
  const [hotWordDraft, setHotWordDraft] = useState("");

  useEffect(() => {
    call("dictionary.list").then((list) => setVocabCount(list.length)).catch(() => undefined);
  }, []);
  useEffect(() => {
    if (s?.hotWord !== undefined) setHotWordDraft(s.hotWord);
  }, [s?.hotWord]);

  const triggerLabel = s?.hotkeyTriggerLabel?.trim() || "fn";
  // Older app builds send no options: offer the current key alone so the row still reads.
  const triggerOptions = s?.hotkeyTriggerOptions?.length
    ? s.hotkeyTriggerOptions
    : s ? [{ id: s.hotkeyTrigger, label: triggerLabel }] : [];
  const triggerInOptions = Boolean(s && triggerOptions.some((o) => o.id === s.hotkeyTrigger));
  const isHoldMode = (s?.hotkeyMode ?? "hold") === "hold";
  const triggerKeyName = s?.hotkeyTrigger === "fn" ? "fn" : triggerLabel;
  // The trigger as the user's keyboard prints it, for sentences ("Right Alt" on Windows).
  const triggerKeyText = displayKeyLabel(triggerKeyName);
  const { memoKeys, memoAvailable } = hotkeyInfo(s);
  const selectedMicInList = Boolean(s?.inputDeviceUID && s.availableMics.some((m) => m.uid === s.inputDeviceUID));

  return (
    <section className="col set-page">
      <SettingsHead title="Ditado" sub="Sua tecla de ativação, o microfone, os idiomas e como as palavras são escritas." onBack={onBack} />
      <SettingsError error={error} onRetry={() => void load()} />

      <div className="set-body">
        <SettingsSection id="sec-trigger-key" title="Tecla de ativação" description="Aperte em qualquer lugar para ditar no app em que você está.">
          <SettingsRow title="Tecla de ativação" description="A tecla que você aperta para começar a ditar.">
            <SettingsSelect label="Tecla de ativação" disabled={!s || triggerOptions.length < 2} value={s?.hotkeyTrigger ?? ""} onChange={(v) => void update({ hotkeyTrigger: v })}>
              {s && !triggerInOptions && <option value={s.hotkeyTrigger}>{displayKeyLabel(triggerLabel)}</option>}
              {triggerOptions.map((o) => <option key={o.id} value={o.id}>{triggerOptionLabel(o.label)}</option>)}
            </SettingsSelect>
          </SettingsRow>
          {isWindowsPlatform() && (
            <SettingsRow
              title="Outra tecla ou botão do mouse"
              description={s && triggerOnlyDictates(s.hotkeyTrigger)
                ? `Enquanto for a tecla de ativação, ${triggerKeyText} só dita: não faz mais a função normal nos outros programas.`
                : "Não está na lista? Aperte a tecla, ou o botão extra do mouse, que você quer usar."}
            >
              <KeyCapture disabled={!s} onPick={(id) => void update({ hotkeyTrigger: id })} />
            </SettingsRow>
          )}
          <SettingsRow title="Segurar ou alternar" description="Segure para falar, ou toque uma vez para começar e outra para terminar.">
            <div className="set-seg" role="group" aria-label="Modo de ativação">
              <button type="button" className="set-seg-btn" aria-pressed={isHoldMode} disabled={!s} onClick={() => { if (!isHoldMode) void update({ hotkeyMode: "hold" }); }}>Segurar</button>
              <button type="button" className="set-seg-btn" aria-pressed={s?.hotkeyMode === "toggle"} disabled={!s} onClick={() => { if (s?.hotkeyMode !== "toggle") void update({ hotkeyMode: "toggle" }); }}>Alternar</button>
            </div>
          </SettingsRow>
          <div className="sl-inline">
            <TriggerKeyboard chords={triggerChords(s)} />
          </div>
          {s?.fnFallbackReason && <div className="set-warn" role="status">{localizeCopy(s.fnFallbackReason)}</div>}
        </SettingsSection>

        <SettingsSection id="sec-microphone" title="Microfone" description="A entrada usada para ditados e memos de voz.">
          <SettingsRow title="Microfone" description={s?.inputRoutingMessage ?? "Automático segue sua ordem de prioridade em Avançado."}>
            <span className="wr-link-acts">
              <SettingsSelect
                label="Microfone"
                disabled={!s}
                value={s?.inputDeviceUID ? s.inputDeviceUID : (s?.followSystemMicrophone ? "__system__" : "__auto__")}
                onChange={(v) => {
                  if (v === "__auto__") void update({ microphoneSelection: "automatic", inputDeviceUID: null, followSystemMicrophone: false });
                  else if (v === "__system__") void update({ microphoneSelection: "systemDefault", inputDeviceUID: null, followSystemMicrophone: true });
                  else void update({ microphoneSelection: v, inputDeviceUID: v });
                }}
              >
                <option value="__auto__">Automático</option>
                <option value="__system__">Padrão do sistema</option>
                {s?.inputDeviceUID && !selectedMicInList && <option value={s.inputDeviceUID}>Microfone indisponível</option>}
                {(s?.availableMics ?? []).map((m) => <option key={m.uid} value={m.uid}>{m.name}</option>)}
              </SettingsSelect>
              <button type="button" className="btn s" onClick={mic.toggle}>{mic.testing ? "Parar" : "Testar"}</button>
            </span>
          </SettingsRow>
          {mic.testing && <div className="sl-inline"><MicCheck level={mic.level?.level ?? 0} status={mic.level?.status} /></div>}
        </SettingsSection>

        <DictationLanguages s={s} onUpdate={update} />

        <SettingsSection id="sec-words" title="Palavras" description="O modelo que ouve você e como suas palavras são escritas.">
          <div id="sec-speech-model">
            <SettingsNavRow
              icon={<Icons.speech />}
              title="Modelo de fala"
              description="Todos os modelos rodam neste computador, offline."
              meta={<ActiveModelName />}
              onClick={() => onNavigate("speech-models")}
            />
          </div>
          {/* Not built on Windows yet: every dictation is cleaned the same way. */}
          {!isWindowsPlatform() && <WritingStyleRow s={s} onUpdate={update} />}
          <div id="sec-vocabulary">
            <SettingsNavRow
              icon={<Icons.words />}
              title="Vocabulário"
              description="Nomes, termos e grafias que o Entrelinhas deve acertar."
              meta={vocabCount === null ? undefined : vocabCount === 1 ? "1 palavra" : `${vocabCount} palavras`}
              onClick={() => onNavigate("vocabulary")}
            />
          </div>
        </SettingsSection>

        <SettingsSection id="sec-memos-sending" title="Memos e envio" description="Um segundo atalho para anotações rápidas, e o que acontece depois de colar.">
          <SettingsRow
            id="sec-memos"
            title="Atalho de memo"
            description={memoAvailable
              ? `Segure ${chordName(memoKeys)} para gravar um memo em vez de colar. Os memos ficam salvos na sua biblioteca.`
              : "Desligado enquanto Ctrl for uma das suas teclas de ativação. Escolha outra tecla de ativação para usá-lo."}
          >
            {memoAvailable ? <Keys keys={memoKeys} /> : <span className="set-badge">Desligado</span>}
          </SettingsRow>
          <ToggleRow s={s} k="autoSendEnabled" title="Apertar Enter automaticamente" description="Envia a mensagem logo depois que o texto é colado." update={update} id="sec-auto-press-enter" />
        </SettingsSection>

        <SettingsAdvanced>
          <SettingsSection id="sec-trigger-options" title="Teclas extras e mãos livres" description="Mais teclas, e jeitos de continuar gravando sem segurar.">
            <SettingsRow title="Teclas de ativação extras" description="Outras teclas, ou botões do mouse, que também começam o ditado.">
              <div className="set-pills" role="group" aria-label="Teclas de ativação extras">
                {triggerOptions.filter((o) => o.id !== s?.hotkeyTrigger).map((o) => {
                  const active = Boolean(s?.hotkeyAlternateTriggers?.includes(o.id));
                  return (
                    <button
                      key={o.id}
                      type="button"
                      className={`set-pill ${active ? "on" : ""}`}
                      aria-pressed={active}
                      disabled={!s}
                      onClick={() => {
                        const cur = s?.hotkeyAlternateTriggers ?? [];
                        void update({ hotkeyAlternateTriggers: active ? cur.filter((id) => id !== o.id) : [...cur, o.id] });
                      }}
                    >
                      {displayKeyLabel(o.label)}
                    </button>
                  );
                })}
                {isWindowsPlatform() && (
                  <KeyCapture
                    label="Outra…"
                    className="set-pill"
                    disabled={!s}
                    onPick={(id) => {
                      const cur = s?.hotkeyAlternateTriggers ?? [];
                      if (id !== s?.hotkeyTrigger && !cur.includes(id)) void update({ hotkeyAlternateTriggers: [...cur, id] });
                    }}
                  />
                )}
              </div>
            </SettingsRow>
            {showsSpacebarLockToggle(s) && (
              <ToggleRow
                s={s}
                k="hotkeyHoldLockEnabled"
                update={update}
                title={isHoldMode ? "Travar mãos livres com a barra de espaço" : "Travar memo mãos livres com a barra de espaço"}
                description={isHoldMode
                  ? `Enquanto segura para falar, toque na barra de espaço para continuar gravando depois de soltar ${triggerKeyText}.`
                  : `Enquanto segura ${triggerKeyText} + ${byPlatform("Control", "Ctrl")} para um memo, toque na barra de espaço para continuar gravando depois de soltar.`}
              />
            )}
            {isHoldMode && (
              <ToggleRow
                s={s}
                k="hotkeyDoubleTapLockEnabled"
                update={update}
                title={`Toque duplo em ${triggerKeyText} para mãos livres`}
                description={`Aperte ${triggerKeyText} duas vezes para ditar sem segurar. Aperte de novo para parar.`}
              />
            )}
          </SettingsSection>

          <MicPriority s={s} setS={setS} onError={(e) => setError(e)} />

          <SettingsSection id="sec-delivery" title="Entrega" description="Como os ditados prontos chegam ao app em que você está.">
            <SettingsRow title="Modo de entrega" description="Como o Entrelinhas insere o texto no app em foco.">
              <SettingsSelect label="Modo de entrega" disabled={!s} value={s?.pasteDeliveryMode ?? "auto"} onChange={(v) => void update({ pasteDeliveryMode: v })}>
                <option value="auto">Automático</option>
                <option value="clipboard">Colar da área de transferência ({modShortcut("V")})</option>
                <option value="direct_typing">Digitação direta (tecla a tecla, sem a área de transferência)</option>
              </SettingsSelect>
            </SettingsRow>
            <ToggleRow s={s} k="copyToClipboardEnabled" update={update} title="Copiar para a área de transferência" description="Mantém o texto ditado na área de transferência depois de colar." />
          </SettingsSection>

          <SettingsSection id="sec-audio" title="Áudio" description="Como o Entrelinhas lida com outros sons enquanto você dita.">
            <ToggleRow s={s} k="duckSystemAudioWhileRecording" update={update} title="Abaixar o som do sistema" description="Diminui os outros sons do sistema enquanto o microfone está ativo." />
            {!isWindowsPlatform() && <ToggleRow s={s} k="lowLatencyMode" update={update} title="Captura de baixa latência" description="Mantém o áudio sempre pronto para responder na hora à tecla de ativação." />}
            {!isWindowsPlatform() && <ToggleRow s={s} k="hotMicEnabled" update={update} title="Ativação por palavra-chave" description="Fica ouvindo uma frase de ativação, sem as mãos." />}
            {!isWindowsPlatform() && s?.hotMicEnabled && (
              <SettingsRow title="Frase de ativação" description="Frase falada que começa o ditado.">
                <span className="wr-link-acts">
                  <input className="ai-input narrow" value={hotWordDraft} onChange={(e) => setHotWordDraft(e.target.value)} placeholder="Ei, Entrelinhas" aria-label="Frase de ativação" />
                  <button type="button" className="btn s sm" onClick={() => void update({ hotWord: hotWordDraft.trim() })}>Salvar</button>
                </span>
              </SettingsRow>
            )}
          </SettingsSection>

          <SettingsSection id="sec-memo-preview" title="Prévia ao vivo dos memos">
            <ToggleRow s={s} k="memoLiveTranscriptPreviewEnabled" update={update} title="Texto ao vivo ao gravar memos" description="Desative para não mostrar a prévia até você terminar." />
          </SettingsSection>

          <WritingAdvanced s={s} onUpdate={update} />
        </SettingsAdvanced>
      </div>
    </section>
  );
}

/** The dictation model in use, for the Speech model row. */
function ActiveModelName() {
  const { models } = useModels();
  const active = models?.dictation.find((m) => m.isActive) ?? models?.dictation.find((m) => m.id === models.activeDictationModelId);
  return <>{active?.displayName ?? ""}</>;
}

/** Settings › Dictation › Languages, with a warning when the dictation model in use can't cover them. */
function DictationLanguages({ s, onUpdate }: { s: FullSettings | null; onUpdate: UpdateSettings }) {
  const { models } = useModels();
  const primed = s?.primedLanguages;
  const active = models?.dictation.find((m) => m.isActive) ?? null;
  const best = models ? recommendDictationModel(models.dictation, s?.transcriptionLanguage, primed) : null;
  const warning = dictationModelLanguageWarning(active, s?.transcriptionLanguage, best, primed);
  return <LanguagePrimingSection s={s} onUpdate={onUpdate} warning={warning} />;
}

/** Automatic microphone priority: reorder, refresh, forget disconnected ones. */
function MicPriority({ s, setS, onError }: { s: FullSettings | null; setS: (next: FullSettings) => void; onError: (message: string) => void }) {
  const uids = s?.microphonePriorityUIDs ?? [];
  return (
    <SettingsSection
      id="sec-microphone-priority"
      title="Prioridade dos microfones"
      description="A ordem em que o modo Automático tenta os microfones."
      action={<button type="button" className="btn g sm" onClick={() => void call("mic.refresh").then(setS).catch((e) => onError(errorText(e)))}>Atualizar</button>}
    >
      {uids.length === 0 ? (
        <SettingsRow title="Nenhum microfone memorizado ainda" description="Conecte um e ele aparece aqui." />
      ) : (
        <div className="mic-list set-flush">
          {uids.map((uid, idx, arr) => {
            const liveMic = s?.availableMics.find((m) => m.uid === uid);
            const name = liveMic?.name ?? s?.microphoneDeviceNames?.[uid] ?? uid;
            const connected = Boolean(liveMic);
            const move = (dir: -1 | 1) => {
              const target = idx + dir;
              if (target < 0 || target >= arr.length) return;
              const next = [...arr];
              const [item] = next.splice(idx, 1);
              next.splice(target, 0, item!);
              void call("mic.reorder", { uids: next }).then(setS).catch((e) => onError(errorText(e)));
            };
            return (
              <div className="mic-row" key={uid}>
                <div className="mic-row-info">
                  <b>
                    {name}
                    {!connected && <span className="set-badge warn">Desconectado</span>}
                  </b>
                  <small>{uid === s?.resolvedInputDeviceName || liveMic?.name === s?.resolvedInputDeviceName ? "Em uso agora" : connected ? "Disponível" : "Memorizado"}</small>
                </div>
                <div className="mic-row-acts">
                  <button type="button" className="btn g sm" disabled={idx === 0} onClick={() => move(-1)} aria-label={`Mover ${name} para cima`}>↑</button>
                  <button type="button" className="btn g sm" disabled={idx === arr.length - 1} onClick={() => move(1)} aria-label={`Mover ${name} para baixo`}>↓</button>
                  {!connected && (
                    <button type="button" className="btn g sm" onClick={() => void call("mic.forget", { uid }).then(setS).catch((e) => onError(errorText(e)))}>
                      Esquecer
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </SettingsSection>
  );
}
