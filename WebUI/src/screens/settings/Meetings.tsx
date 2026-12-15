import { useCallback, useEffect, useRef, useState } from "react";
import { Switch } from "@base-ui/react/switch";
import { siGooglecalendar, siIcloud } from "simple-icons";
import {
  call,
  onPush,
  type AppleNotesStatus,
  type AskRecipe,
  type CalendarState,
  type LocalSyncStatus,
  type MeetingTemplateDTO,
  type MeetingTemplateSectionDTO,
  type VoiceProfileStatus,
  type WebhookDeliveryDTO,
} from "../../bridge";
import { AskTemplatesManager } from "../../components/AskTemplatesManager";
import { Icons } from "../../components/Icons";
import { PresetSegmented, SettingsAdvanced, SettingsHead, SettingsRow, SettingsSection } from "../../components/SettingsLayout";
import {
  AFTER_MEETING_OPTIONS,
  afterMeetingPatch,
  afterMeetingPreset,
  MEETING_START_OPTIONS,
  meetingStartPatch,
  meetingStartPreset,
} from "../../mergedControls";
import { byPlatform, isWindowsPlatform } from "../../platform";
import { ensureSpeakerModels } from "../SettingsModels";
import { MeetingsLiveRow } from "./Captions";
import { SettingsError, SettingsSelect, ToggleRow } from "./shared";
import { errorText, useFullSettings } from "./useFullSettings";
import { ConfirmButton } from "../../components/ConfirmButton";

/** Settings › Meetings. On the page: Record meetings, Start (Ask, Automatically,
 *  Off), the calendar, the default note template and After a meeting. The rest
 *  is in Advanced. */
export function MeetingsSettings({ onBack, onOpenServices }: { onBack?: () => void; onOpenServices?: () => void }) {
  const { s, error, setError, load, update } = useFullSettings();
  const [voice, setVoice] = useState<VoiceProfileStatus | null>(null);
  const [templates, setTemplates] = useState<MeetingTemplateDTO[]>([]);
  const [askRecipes, setAskRecipes] = useState<AskRecipe[]>([]);
  const [templateMgrOpen, setTemplateMgrOpen] = useState(false);
  const [editingTplId, setEditingTplId] = useState<string | null>(null);
  const [tplName, setTplName] = useState("");
  const [tplSummary, setTplSummary] = useState("");
  const [tplPrompt, setTplPrompt] = useState("");
  const [webhooks, setWebhooks] = useState<WebhookDeliveryDTO[]>([]);
  const [webhookUrlDraft, setWebhookUrlDraft] = useState("");
  const [webhookSecretDraft, setWebhookSecretDraft] = useState("");
  const [showWebhookSecret, setShowWebhookSecret] = useState(false);

  useEffect(() => {
    if (s?.meetingWebhookURL !== undefined) setWebhookUrlDraft(s.meetingWebhookURL);
  }, [s?.meetingWebhookURL]);
  useEffect(() => {
    // The secret only ever lives in this field's state; it is never logged.
    if (s?.meetingWebhookSecret !== undefined) setWebhookSecretDraft(s.meetingWebhookSecret);
  }, [s?.meetingWebhookSecret]);

  useEffect(() => {
    call("voice.status").then(setVoice).catch(() => undefined);
    call("templates.list").then(setTemplates).catch(() => undefined);
    call("meetings.recipes").then(setAskRecipes).catch(() => undefined);
    call("webhooks.deliveries").then(setWebhooks).catch(() => undefined);
    return onPush((e) => {
      if (e.name === "voice.enrollState") setVoice(e.payload);
      if (e.name === "meeting.changed") call("meetings.recipes").then(setAskRecipes).catch(() => undefined);
    });
  }, []);

  const selectedMicName = s?.availableMics.find((m) => m.uid === s.inputDeviceUID)?.name ?? "Microfone selecionado";
  const selectedTemplateInList = Boolean(s?.meetingDefaultTemplateID && s.templates.some((t) => t.id === s.meetingDefaultTemplateID));
  const start = meetingStartPreset(s);
  const after = afterMeetingPreset(s);
  const recordingOff = Boolean(s && !s.meetingRecordingEnabled);

  return (
    <section className="col set-page">
      <SettingsHead title="Reuniões" sub="Quando as reuniões são gravadas, a ata que recebem e o que acontece depois." onBack={onBack} />
      <SettingsError error={error} onRetry={() => void load()} />

      <div className="set-body">
        <SettingsSection id="sec-recording" title="Gravação" description="Como o Entrelinhas encontra suas chamadas e quando as grava.">
          <ToggleRow
            s={s}
            k="meetingRecordingEnabled"
            update={update}
            id="sec-record-meetings"
            title="Gravar reuniões"
            description="Detecta chamadas e grava os dois lados da conversa, com ata."
          />
          <SettingsRow
            id="sec-meeting-start"
            title="Início"
            description={
              start === "custom" ? "Personalizado: suas configurações de aviso, início e parada automáticos não batem com nenhuma opção."
                : start === "auto" ? "Começa a gravar assim que uma chamada detectada começa e para quando ela termina."
                : start === "off" ? "Só quando você mesmo inicia uma gravação."
                : "Oferece gravar quando um app de chamada ou de reunião abre."
            }
          >
            <PresetSegmented label="Início" value={start} options={MEETING_START_OPTIONS} disabled={!s || recordingOff} onChange={(v) => void update(meetingStartPatch(v))} />
          </SettingsRow>
          <MeetingsLiveRow onOpenServices={onOpenServices} />
          <CalendarRow onChanged={() => void load()} />
        </SettingsSection>

        <SettingsSection id="sec-notes" title="Ata" description="Como as reuniões terminadas viram ata.">
          <SettingsRow id="sec-note-template" title="Modelo de ata padrão" description={s?.meetingDefaultTemplateID === "auto" ? "Escolhido pelo título de cada reunião. Se nada combinar, usa Tópicos." : "Usado em todas as reuniões. Para trocar o de uma só, use a seta ao lado de Refazer, na ata."}>
            <span className="wr-link-acts">
              <SettingsSelect label="Modelo de ata padrão" disabled={!s} value={s?.meetingDefaultTemplateID ?? ""} onChange={(v) => void update({ meetingDefaultTemplateID: v })}>
                <option value="auto">Automático</option>
                {s?.meetingDefaultTemplateID && s.meetingDefaultTemplateID !== "auto" && !selectedTemplateInList && <option value={s.meetingDefaultTemplateID}>{s.meetingDefaultTemplateID}</option>}
                {(s?.templates ?? []).map((tpl) => <option key={tpl.id} value={tpl.id}>{tpl.name}</option>)}
              </SettingsSelect>
              <button type="button" className="btn s sm" onClick={() => setTemplateMgrOpen((o) => !o)}>{templateMgrOpen ? "Concluir" : "Gerenciar…"}</button>
            </span>
          </SettingsRow>
          {templateMgrOpen && (
            <div className="wr-subblock">
              <div className="ins-card-head">
                <span className="eyebrow">Modelos de ata</span>
                <button
                  type="button"
                  className="btn g sm"
                  onClick={() => {
                    setEditingTplId(null);
                    setTplName("");
                    setTplSummary("");
                    setTplPrompt("");
                  }}
                >
                  Novo modelo
                </button>
              </div>
              <div className="tpl-list">
                {templates.map((tpl) => (
                  <div className={`tpl-row ${editingTplId === tpl.id ? "on" : ""}`} key={tpl.id}>
                    <div>
                      <b>{tpl.name}</b>
                      <small style={{ display: "block", color: "var(--ink-3)", fontSize: 11.5 }}>{tpl.summary || (tpl.isBuiltIn ? "Incluído" : "Personalizado")}</small>
                    </div>
                    <div className="wr-link-acts">
                      {!tpl.isBuiltIn && (
                        <>
                          <button
                            type="button"
                            className="btn g sm"
                            onClick={() => {
                              setEditingTplId(tpl.id);
                              setTplName(tpl.name);
                              setTplSummary(tpl.summary);
                              setTplPrompt(tpl.sections.map((sec) => `${sec.title}: ${sec.guidance}`).join("\n"));
                            }}
                          >
                            Editar
                          </button>
                          <ConfirmButton
                            className="btn g sm"
                            question="Excluir o modelo?"
                            aria-label={`Excluir ${tpl.name}`}
                            onConfirm={() => void call("templates.delete", { id: tpl.id }).then((next) => { setTemplates(next); load(); })}
                          >
                            Excluir
                          </ConfirmButton>
                        </>
                      )}
                    </div>
                  </div>
                ))}
              </div>
              <form
                className="tpl-editor"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!tplName.trim()) return;
                  const parsedSections = parseCustomTemplateSections(tplPrompt, tplName.trim());
                  void call("templates.save", {
                    id: editingTplId ?? undefined,
                    name: tplName.trim(),
                    summary: tplSummary.trim(),
                    sections: parsedSections,
                  })
                    .then((next) => {
                      setTemplates(next);
                      setEditingTplId(null);
                      setTplName("");
                      setTplSummary("");
                      setTplPrompt("");
                      load();
                    })
                    .catch((err) => setError(errorText(err)));
                }}
              >
                <input
                  className="ai-input"
                  placeholder="Nome do modelo"
                  value={tplName}
                  onChange={(e) => setTplName(e.target.value)}
                />
                <input
                  className="ai-input"
                  placeholder="Descrição curta"
                  value={tplSummary}
                  onChange={(e) => setTplSummary(e.target.value)}
                />
                <textarea
                  className="tpl-textarea"
                  placeholder={"Uma seção por linha, com o nome e o que anotar nela:\nDecisões: o que ficou combinado\nTarefas: quem faz o quê e até quando"}
                  value={tplPrompt}
                  onChange={(e) => setTplPrompt(e.target.value)}
                />
                <div className="wr-link-acts">
                  <button type="submit" className="btn p sm">{editingTplId ? "Atualizar modelo" : "Criar modelo"}</button>
                  {editingTplId && (
                    <button type="button" className="btn g sm" onClick={() => { setEditingTplId(null); setTplName(""); setTplSummary(""); setTplPrompt(""); }}>Cancelar</button>
                  )}
                </div>
              </form>
            </div>
          )}
          <SettingsRow
            id="sec-after-a-meeting"
            title="Depois da reunião"
            description={after === "custom" ? "Personalizado: a ata flutuante abre enquanto você grava. Escolha uma opção para mudar isso." : "Abre a ata assim que ela fica pronta."}
          >
            <PresetSegmented label="Depois da reunião" value={after} options={AFTER_MEETING_OPTIONS} disabled={!s} onChange={(v) => void update(afterMeetingPatch(v))} />
          </SettingsRow>
        </SettingsSection>

        <SettingsAdvanced>
          <SettingsSection id="sec-while-recording" title="Durante a gravação" description="O que acontece enquanto uma reunião está sendo gravada.">
            <SettingsRow
              id="sec-smart-auto-stop"
              title={
                <span className="labs-title">
                  <span>Parada automática inteligente</span>
                  <span className="mdl-tag beta">Beta</span>
                </span>
              }
              description="Detecta o uso do microfone e da saída de áudio por app, para que outros sons do computador não mantenham a gravação rodando."
            >
              <Switch.Root
                className="sw"
                checked={Boolean(s?.labsSmartAutoStopEnabled)}
                disabled={!s}
                onCheckedChange={(v) => void update({ labsSmartAutoStopEnabled: v })}
                aria-label="Parada automática inteligente"
              >
                <Switch.Thumb className="sw-th" />
              </Switch.Root>
            </SettingsRow>
            <ToggleRow s={s} k="pauseMediaWhileRecording" update={update} title="Pausar mídia durante a gravação" description="Pausa músicas ou vídeos quando uma reunião começa." />
            {!isWindowsPlatform() && <SettingsRow
              title="Usar microfone fixo nas reuniões"
              description={s?.meetingUseSelectedMicrophone ? `Microfone fixo (${selectedMicName}) em vez de seguir a chamada ativa.` : "Desligado: segue o microfone que sua chamada está usando."}
            >
              <Switch.Root className="sw" checked={Boolean(s?.meetingUseSelectedMicrophone)} disabled={!s} onCheckedChange={(v) => void update({ meetingUseSelectedMicrophone: v })} aria-label="Usar microfone fixo nas reuniões">
                <Switch.Thumb className="sw-th" />
              </Switch.Root>
            </SettingsRow>}
            <ToggleRow s={s} k="meetingAutoOpenFloatingNotes" update={update} title="Ata flutuante durante a gravação" description="Uma pequena janela de anotações abre ao lado da chamada. Só você a vê." />
          </SettingsSection>

          <SettingsSection id="sec-summaries" title="Resumos" description="O que a IA escreve quando uma reunião termina.">
            <ToggleRow s={s} k="meetingSummarizationEnabled" update={update} title="Gerar resumos com IA" description="Resumos estruturados e tarefas quando uma reunião termina." />
            <SettingsRow title="Nível de detalhe" description="Quão detalhados ficam os resumos gerados.">
              <SettingsSelect label="Nível de detalhe do resumo" disabled={!s} value={s?.meetingSummaryStyle ?? "standard"} onChange={(v) => void update({ meetingSummaryStyle: v })}>
                <option value="standard">Padrão</option>
                <option value="decisionsActions">Decisões e tarefas</option>
                <option value="detailedNotes">Ata detalhada</option>
              </SettingsSelect>
            </SettingsRow>
          </SettingsSection>

          <SettingsSection id="sec-people" title="Pessoas" description="Quem está nas suas reuniões.">
            <div className="set" style={{ alignItems: "flex-start" }}>
              <div>
                <b>Seus e-mails</b>
                <small>Ficam fora de Pessoas, de Empresas e da contagem de participantes das reuniões.</small>
              </div>
              <SelfEmailsEditor
                emails={s?.selfEmails ?? []}
                detected={s?.detectedSelfEmails ?? []}
                disabled={!s}
                onChange={(next) => void update({ selfEmails: next })}
              />
            </div>
            {!isWindowsPlatform() && <ToggleRow s={s} k="peopleGravatarLookupEnabled" update={update} title="Fotos dos participantes" description="Busca avatares públicos e logotipos de empresas dos participantes das reuniões." />}
          </SettingsSection>

          <SettingsSection id="sec-ask-templates">
            <AskTemplatesManager recipes={askRecipes} onRecipesChange={setAskRecipes} />
          </SettingsSection>

          {isWindowsPlatform() ? (
          /* Recognizing voices isn't built on Windows yet (the voices are kept, never matched):
             only a way to delete what an older version recorded. */
          voice && (voice.hasVoiceProfile || voice.voiceprintCount > 0) && (
          <SettingsSection id="sec-voice-id-speaker-learning" title="Vozes guardadas" description="O reconhecimento de quem fala pela voz ainda não funciona no Windows. Estas vozes foram gravadas antes e não são usadas.">
            {voice.hasVoiceProfile && (
              <SettingsRow title="A sua voz" description="A amostra da sua voz gravada neste computador.">
                <ConfirmButton className="btn g sm" question="Excluir a sua voz?" onConfirm={() => void call("voice.deleteProfile").then(setVoice)}>Excluir</ConfirmButton>
              </SettingsRow>
            )}
            {voice.voiceprintCount > 0 && (
              <SettingsRow title="Vozes de participantes" description={voice.voiceprintCount === 1 ? "1 voz guardada." : `${voice.voiceprintCount} vozes guardadas.`}>
                <ConfirmButton className="btn g sm" question="Apagar as vozes?" onConfirm={() => void call("voice.resetVoiceprints").then(setVoice)}>Apagar</ConfirmButton>
              </SettingsRow>
            )}
          </SettingsSection>
          )
          ) : (
          <SettingsSection id="sec-voice-id-speaker-learning" title="Identificação de voz e participantes" description="Distingue a sua voz da voz das pessoas com quem você se reúne.">
          {voice && (
            <div className="voice-ring-card">
              <div
                className="voice-progress"
                style={{ "--pct": Math.round((voice.isRecording ? voice.progress : voice.hasVoiceProfile ? 1 : 0) * 100) } as React.CSSProperties}
              >
                <div className="voice-progress-inner">
                  {voice.isRecording ? `${Math.round(voice.elapsed)}s` : voice.hasVoiceProfile ? <Icons.check /> : `${voice.voiceprintCount}`}
                </div>
              </div>
              <div style={{ flex: 1 }}>
                <b style={{ display: "block", fontSize: 13 }}>
                  {voice.isRecording
                    ? "Fale naturalmente no microfone…"
                    : voice.hasVoiceProfile
                      ? "Seu perfil de voz está cadastrado"
                      : "Nenhum perfil de voz seu ainda"}
                </b>
                <small style={{ color: "var(--ink-3)", fontSize: 12 }}>
                  {voice.errorMessage
                    ? voice.errorMessage
                    : voice.isRecording
                      ? `Grave pelo menos ${Math.round(voice.minimumDuration)} s de fala clara`
                      : voice.voiceprintCount === 1 ? "1 voz de participante aprendida" : `${voice.voiceprintCount} vozes de participantes aprendidas`}
                </small>
              </div>
              <div className="wr-link-acts">
                {voice.isRecording ? (
                  <>
                    <button
                      type="button"
                      className="btn p sm"
                      disabled={!voice.canStopAndSave || voice.isSaving}
                      onClick={() => void call("voice.enrollSave").then(setVoice).catch((e) => setError(errorText(e)))}
                    >
                      {voice.isSaving ? "Salvando…" : "Salvar amostra"}
                    </button>
                    <button
                      type="button"
                      className="btn g sm"
                      onClick={() => void call("voice.enrollCancel").then(setVoice)}
                    >
                      Cancelar
                    </button>
                  </>
                ) : (
                  <>
                    <button
                      type="button"
                      className="btn s sm"
                      disabled={!voice.selectedInputDeviceAvailable}
                      onClick={async () => {
                        // Voice ID needs the local speaker model; get it first, without asking.
                        if (!voice.speakerModelReady) await ensureSpeakerModels();
                        void call("voice.enrollStart").then(setVoice).catch((e) => setError(errorText(e)));
                      }}
                    >
                      {voice.hasVoiceProfile ? "Cadastrar de novo" : "Cadastrar voz…"}
                    </button>
                    {voice.hasVoiceProfile && (
                      <ConfirmButton
                        className="btn g sm"
                        question="Excluir a sua voz?"
                        onConfirm={() => void call("voice.deleteProfile").then(setVoice)}
                      >
                        Excluir
                      </ConfirmButton>
                    )}
                  </>
                )}
              </div>
            </div>
          )}
            <ToggleRow s={s} k="meetingVoiceprintLearningEnabled" update={update} title="Lembrar a voz dos participantes" description="Reconhece automaticamente quem fala com frequência nas reuniões. Desative por privacidade." />
            <SettingsRow title="Vozes aprendidas" description="Apaga deste computador as vozes de participantes que o Entrelinhas aprendeu a reconhecer.">
              <button type="button" className="btn s sm" onClick={() => void call("voice.resetVoiceprints").then(setVoice)}>Redefinir impressões</button>
            </SettingsRow>
          </SettingsSection>
          )}

          <SettingsSection id="sec-post-meeting-webhooks" title="Webhooks após a reunião" description="Envia as reuniões terminadas para um endereço que você escolher.">
            <ToggleRow s={s} k="meetingWebhookEnabled" update={update} title="Enviar webhook após as reuniões" description="Envia (POST) os dados, a ata e a transcrição da reunião terminada para o seu endpoint." />
          {s?.meetingWebhookEnabled && (<>
          <div className="set">
            <div>
              <b>URL do webhook</b>
              <small>Endpoint HTTPS que recebe os dados da reunião em JSON.</small>
            </div>
            <div className="wr-link-acts">
              <input
                className="ai-input"
                value={webhookUrlDraft}
                onChange={(e) => setWebhookUrlDraft(e.target.value)}
                placeholder="https://example.com/webhooks/entrelinhas"
                aria-label="URL do webhook"
              />
              <button
                type="button"
                className="btn s sm"
                disabled={!s}
                onClick={() => update({ meetingWebhookURL: webhookUrlDraft.trim() })}
              >
                Salvar
              </button>
            </div>
          </div>
          <div className="set">
            <div>
              <b>Segredo de assinatura</b>
              <small>Segredo HMAC-SHA256 opcional, enviado no cabeçalho de assinatura.</small>
            </div>
            <div className="wr-link-acts">
              <input
                className="ai-input narrow mono"
                type={showWebhookSecret ? "text" : "password"}
                value={webhookSecretDraft}
                onChange={(e) => setWebhookSecretDraft(e.target.value)}
                placeholder="Segredo opcional"
                aria-label="Segredo de assinatura do webhook"
              />
              <button type="button" className="btn g sm" onClick={() => setShowWebhookSecret((v) => !v)}>
                {showWebhookSecret ? "Ocultar" : "Mostrar"}
              </button>
              <button
                type="button"
                className="btn s sm"
                disabled={!s}
                onClick={() => update({ meetingWebhookSecret: webhookSecretDraft })}
              >
                Salvar
              </button>
            </div>
          </div>
          </>)}
          {webhooks.length > 0 && (
            <div className="wr-subblock">
              <span className="eyebrow">Envios recentes</span>
              <div className="wh-list">
                {webhooks.slice(0, 8).map((d) => (
                  <div className="wh-row" key={d.id}>
                    <div>
                      <b>{WEBHOOK_STATE_LABELS[d.state] ?? d.state}</b>{d.lastStatusCode ? ` · HTTP ${d.lastStatusCode}` : ""}
                      <div style={{ color: "var(--ink-3)" }}>{d.webhookURL}{d.lastError ? ` — ${d.lastError}` : ""}</div>
                    </div>
                    <button
                      type="button"
                      className="btn g sm"
                      onClick={() => void call("webhooks.retry", { id: d.id }).then(setWebhooks)}
                    >
                      Tentar de novo
                    </button>
                  </div>
                ))}
              </div>
            </div>
          )}
          </SettingsSection>

          {!isWindowsPlatform() && <LocalSyncCard />}
          {!isWindowsPlatform() && <AppleNotesCard />}
        </SettingsAdvanced>
      </div>
    </section>
  );
}

/** Delivery states the webhook queue stores ("pending" | "delivered" | "failed"), as shown on screen. */
const WEBHOOK_STATE_LABELS: Record<string, string> = {
  pending: "Pendente",
  delivered: "Entregue",
  failed: "Falhou",
};

const ACCOUNT_KIND: Record<CalendarState["accounts"][number]["kind"], string> = {
  google: "Google", icloud: "iCloud", exchange: "Exchange", local: "Neste computador", other: "Agenda",
};

/** Calendar: connect it, and see which accounts (Google, iCloud, Exchange)
 *  Entrelinhas reads. Accounts come from macOS Calendar's Internet Accounts. */
function CalendarRow({ onChanged }: { onChanged: () => void }) {
  const [cal, setCal] = useState<CalendarState | null>(null);
  const [busy, setBusy] = useState(false);
  const refresh = useCallback(() => call("calendar.state").then(setCal).catch(() => undefined), []);
  useEffect(() => {
    refresh();
    // Coming back from System Settings after allowing access.
    const onFocus = () => { refresh(); };
    addEventListener("focus", onFocus);
    return () => removeEventListener("focus", onFocus);
  }, [refresh]);

  const connect = async () => {
    setBusy(true);
    try { setCal(await call("calendar.connect")); onChanged(); } finally { setBusy(false); }
  };

  const on = cal?.status === "authorized";
  const hasGoogle = cal?.accounts.some((a) => a.kind === "google");
  const today = cal ? (cal.eventsToday === 0 ? "Nenhuma reunião hoje" : cal.eventsToday === 1 ? "1 reunião hoje" : `${cal.eventsToday} reuniões hoje`) : "";
  return (
    <div className="set set-cal" id="sec-calendar">
      <div className="set-cal-main">
        <div>
          <b>Agenda</b>
          <small>
            {!cal ? "Verificando…"
              : on ? `${today}. Títulos, pessoas e links das reuniões vêm daqui.`
              : cal.status === "denied" ? byPlatform("O acesso está desligado. Ative em Privacidade e Segurança › Calendários.", "O acesso está desligado. Ative nas Configurações do Windows, em Privacidade e segurança › Calendário.")
              : "Veja as reuniões de hoje, quem participa e os links para entrar."}
          </small>
        </div>
        {on ? (
          <span className="set-badge on"><span className="set-dot" aria-hidden="true" />Conectada</span>
        ) : (
          <button className="btn s sm" type="button" onClick={connect} disabled={!cal || busy}>
            {cal?.status === "denied" ? "Abrir configurações de privacidade" : "Conectar agenda"}
          </button>
        )}
      </div>
      {on && (
        <div className="cal-accts">
          {cal.accounts.length > 0 && (
            <ul>
              {cal.accounts.map((a, i) => {
                const glyph = a.kind === "google" ? siGooglecalendar : a.kind === "icloud" ? siIcloud : null;
                const kind = a.kind !== "other" && a.kind !== "local" && !a.title.toLowerCase().includes(ACCOUNT_KIND[a.kind].toLowerCase()) ? ACCOUNT_KIND[a.kind] : null;
                return (
                  <li key={i}>
                    <span className="cal-ic" aria-hidden="true">
                      {glyph
                        ? <svg viewBox="0 0 24 24" width={14} height={14} fill={a.kind === "google" ? `#${glyph.hex}` : "currentColor"}><path d={glyph.path} /></svg>
                        : <Icons.calendar />}
                    </span>
                    <span className="cal-name">{a.title}{kind && <span className="cal-kind"> · {kind}</span>}</span>
                    <span className="cal-n">{a.calendars === 1 ? "1 agenda" : `${a.calendars} agendas`}</span>
                  </li>
                );
              })}
            </ul>
          )}
          <div className="cal-foot">
            <small>{cal.accounts.length === 0 ? "Ainda não há contas de agenda neste computador." : hasGoogle ? byPlatform("As contas vêm das Contas de Internet do macOS.", "As contas vêm de Email e contas, no Windows.") : byPlatform("O Google Agenda entra pelas Contas de Internet do macOS.", "O Google Agenda entra por Email e contas, no Windows.")}</small>
            <button className="btn g sm" type="button" onClick={() => call("calendar.openAccounts")}>
              {hasGoogle ? "Gerenciar contas…" : "Adicionar conta Google…"}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

/** Apple Notes backup: incremental, duplicate-free backup of every completed meeting. */
function AppleNotesCard() {
  const [st, setSt] = useState<AppleNotesStatus | null>(null);
  const [folderDraft, setFolderDraft] = useState("Entrelinhas Meetings");
  const [actionErr, setActionErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(() => {
    return call("appleNotes.status")
      .then((res) => {
        setSt(res);
        setFolderDraft(res.folderName);
        setActionErr(null);
      })
      .catch((e) => setActionErr(errorText(e)));
  }, []);

  useEffect(() => {
    refresh();
    const unsub = onPush((e) => {
      if (e.name === "appleNotes.changed") {
        setSt(e.payload);
      }
    });
    const onFocus = () => { refresh(); };
    addEventListener("focus", onFocus);
    return () => {
      unsub();
      removeEventListener("focus", onFocus);
    };
  }, [refresh]);

  const configure = async (patch: {
    enabled?: boolean;
    folderName?: string;
    accountName?: string;
    includeTranscript?: boolean;
  }) => {
    setActionErr(null);
    setSt((prev) => (prev ? { ...prev, ...patch } : prev));
    try {
      const next = await call("appleNotes.configure", patch);
      setSt(next);
      setFolderDraft(next.folderName);
    } catch (e) {
      setActionErr(errorText(e));
      refresh();
    }
  };

  const commitFolder = () => {
    const trimmed = folderDraft.trim() || "Entrelinhas Meetings";
    setFolderDraft(trimmed);
    if (st && trimmed !== st.folderName) {
      configure({ folderName: trimmed });
    }
  };

  const syncAll = async () => {
    commitFolder();
    setBusy(true);
    setActionErr(null);
    try {
      const next = await call("appleNotes.syncAll", { force: false });
      setSt(next);
    } catch (e) {
      setActionErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const openFolder = async () => {
    commitFolder();
    setActionErr(null);
    try {
      await call("appleNotes.openFolder");
    } catch (e) {
      setActionErr(errorText(e));
    }
  };

  const pct = st && st.progressTotal > 0 ? Math.min(100, Math.round((st.progressCompleted / st.progressTotal) * 100)) : 0;
  const badgeLabel = !st
    ? "Verificando…"
    : st.isSyncing
      ? (st.progressTotal > 0 ? `Sincronizando ${st.progressCompleted}/${st.progressTotal}` : "Verificando…")
      : st.permissionStatus === "denied"
        ? "Precisa de permissão"
        : st.enabled
          ? `${st.syncedCount}/${st.totalCount} no backup`
          : "Desligado";

  const statusLine = !st
    ? "Verificando o Apple Notes…"
    : st.isSyncing
      ? (st.progressTotal > 0
        ? `Fazendo backup de ${st.progressCompleted} de ${st.progressTotal} reuniões…`
        : "Procurando mudanças nas reuniões…")
      : st.lastSummary
        ? st.lastSummary
        : st.totalCount > 0
          ? `${st.syncedCount} de ${st.totalCount} reuniões com backup em “${st.folderName}”.`
          : "Ainda não há reuniões terminadas para o backup.";

  const shownError = actionErr ?? st?.lastError ?? null;

  return (
    <SettingsSection id="sec-apple-notes-backup" title="Backup no Apple Notes" action={<><span className={"set-badge" + (st?.enabled && st.permissionStatus !== "denied" ? " on" : "")}>
          <span className="set-dot" aria-hidden="true" />
          {badgeLabel}
        </span></>}>

      <div className="set">
        <div>
          <b>Sincronizar reuniões com o Apple Notes</b>
          <small>
            Faz backup das reuniões terminadas, editadas e importadas no Apple Notes. Atualiza as notas no lugar, sem duplicar, e nunca apaga backups.
          </small>
        </div>
        <Switch.Root
          className="sw"
          checked={Boolean(st?.enabled)}
          disabled={!st}
          onCheckedChange={(v) => configure({ enabled: v })}
          aria-label="Sincronizar reuniões com o Apple Notes"
        >
          <Switch.Thumb className="sw-th" />
        </Switch.Root>
      </div>

      <div className="set">
        <div>
          <b>Pasta no Notes</b>
          <small>Pasta exclusiva no Apple Notes para o backup das suas reuniões.</small>
        </div>
        <input
          className="set-input"
          type="text"
          aria-label="Nome da pasta no Apple Notes"
          placeholder="Entrelinhas Meetings"
          disabled={!st}
          value={folderDraft}
          onChange={(e) => setFolderDraft(e.target.value)}
          onBlur={commitFolder}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.currentTarget.blur();
            }
          }}
        />
      </div>

      {st && st.availableAccounts.length > 0 && (
        <div className="set">
          <div>
            <b>Conta do Apple Notes</b>
            <small>Escolha a conta do Notes que guarda o backup das reuniões.</small>
          </div>
          <span className="set-select-wrap">
            <select
              className="set-select"
              aria-label="Conta do Apple Notes"
              value={st.accountName}
              onChange={(e) => configure({ accountName: e.target.value })}
            >
              <option value="">Conta padrão</option>
              {st.availableAccounts.map((acct) => (
                <option key={acct} value={acct}>{acct}</option>
              ))}
            </select>
            <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
          </span>
        </div>
      )}

      <div className="set">
        <div>
          <b>Incluir a transcrição completa</b>
          <small>Acrescenta a transcrição, com o nome de quem fala, abaixo da ata e das tarefas.</small>
        </div>
        <Switch.Root
          className="sw"
          checked={st?.includeTranscript ?? true}
          disabled={!st}
          onCheckedChange={(v) => configure({ includeTranscript: v })}
          aria-label="Incluir a transcrição completa no Apple Notes"
        >
          <Switch.Thumb className="sw-th" />
        </Switch.Root>
      </div>

      <div className="set">
        <div>
          <b>Status do backup</b>
          <small>{statusLine}</small>
        </div>
        <div className="notes-actions">
          {st?.isSyncing ? (
            <span className="notes-prog">
              {st.progressTotal > 0 && (
                <span className="notes-bar" aria-hidden="true">
                  <span style={{ width: `${pct}%` }} />
                </span>
              )}
              <span className="set-val">
                {st.progressTotal > 0 ? `${st.progressCompleted}/${st.progressTotal}` : "Verificando…"}
              </span>
            </span>
          ) : (
            <>
              <button className="btn p sm" type="button" disabled={!st || busy} onClick={syncAll}>
                Sincronizar agora
              </button>
              <button className="btn s sm" type="button" disabled={!st || busy} onClick={openFolder}>
                <Icons.note />
                Abrir no Notes
              </button>
            </>
          )}
        </div>
      </div>

      {st?.permissionStatus === "denied" && (
        <div className="notes-warn" role="alert">
          <span>Permita que o Entrelinhas controle o Apple Notes em Ajustes do Sistema › Privacidade e Segurança › Automação.</span>
          <button className="btn s sm" type="button" onClick={() => call("appleNotes.openPrivacy")}>
            Abrir configurações de privacidade
          </button>
        </div>
      )}

      {shownError && st?.permissionStatus !== "denied" && (
        <div className="notes-warn" role="alert">
          <span>{shownError}</span>
        </div>
      )}
    </SettingsSection>
  );
}

/** Lifetime of a pairing code; matches `LocalMeetingSyncManager.startPairingSession(ttl: 300)`. */
const LOCAL_SYNC_PAIRING_TTL_SECONDS = 300;

/** 100% offline, zero-cloud Wi-Fi & AWDL peer-to-peer meeting sync with Entrelinhas iPhone companion app. */
function LocalSyncCard() {
  const [st, setSt] = useState<LocalSyncStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [actionErr, setActionErr] = useState<string | null>(null);
  const [copiedCode, setCopiedCode] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    let alive = true;
    void call("localSync.status")
      .then((next) => {
        if (alive) setSt(next);
      })
      .catch((e) => {
        if (alive) setActionErr(errorText(e));
      });
    const off = onPush((ev) => {
      if (ev.name === "localSync.changed" && alive) {
        setSt(ev.payload);
      }
    });
    return () => {
      alive = false;
      off();
    };
  }, []);

  useEffect(() => {
    if (!st?.activePairing) return;
    setNowMs(Date.now());
    const id = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [st?.activePairing?.expiresAt]);

  const setEnabled = async (enabled: boolean) => {
    setBusy(true);
    setActionErr(null);
    try {
      const next = await call("localSync.setEnabled", { enabled });
      setSt(next);
    } catch (e) {
      setActionErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const startPairing = async () => {
    setBusy(true);
    setActionErr(null);
    setCopiedCode(false);
    try {
      const next = await call("localSync.startPairing");
      setSt(next);
    } catch (e) {
      setActionErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const cancelPairing = async () => {
    setBusy(true);
    setActionErr(null);
    try {
      const next = await call("localSync.cancelPairing");
      setSt(next);
    } catch (e) {
      setActionErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const unpairDevice = async (deviceId: string) => {
    setBusy(true);
    setActionErr(null);
    try {
      const next = await call("localSync.unpairDevice", { deviceId });
      setSt(next);
    } catch (e) {
      setActionErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const copyPairingCode = async (payloadUri: string) => {
    try {
      const res = await call("clipboard.write", { text: payloadUri });
      if (!res?.ok) {
        setActionErr("Não foi possível copiar o código de pareamento para a área de transferência. Selecione e copie o código abaixo.");
        return;
      }
      setActionErr(null);
      setCopiedCode(true);
      window.setTimeout(() => setCopiedCode(false), 2000);
    } catch (e) {
      setActionErr(errorText(e));
    }
  };

  const formatTimestamp = (iso?: string | null): string => {
    if (!iso) return "Nunca sincronizado";
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "Nunca sincronizado";
    return d.toLocaleString("pt-BR", { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
  };

  const remainingSeconds = st?.activePairing
    ? Math.max(0, Math.ceil((new Date(st.activePairing.expiresAt).getTime() - nowMs) / 1000))
    : 0;
  const countdownLabel = `${Math.floor(remainingSeconds / 60)}:${String(remainingSeconds % 60).padStart(2, "0")}`;
  const pairingExpired = Boolean(st?.activePairing) && remainingSeconds <= 0;
  // Codes live for five minutes (LocalMeetingSyncManager.startPairingSession ttl: 300).
  const remainingFraction = Math.min(1, remainingSeconds / LOCAL_SYNC_PAIRING_TTL_SECONDS);

  const badgeLabel = !st
    ? "Verificando…"
    : !st.enabled
      ? "Desligado"
      : st.isTranscribingMobileAudio
        ? "Transcrevendo"
        : st.activePairing && !pairingExpired
          ? "Pareando"
          : st.isRunning
            ? (st.pairedDevices.length > 0 ? `${st.pairedDevices.length} ${st.pairedDevices.length === 1 ? "pareado" : "pareados"}` : "Pronto")
            : "Iniciando…";

  const statusLine = !st
    ? "Verificando o serviço de sincronização local…"
    : !st.enabled
      ? "Ative para sincronizar com o Entrelinhas no iPhone por Wi-Fi e AWDL."
      : st.isTranscribingMobileAudio
        ? `Transcrevendo neste Mac uma gravação do iPhone${st.pendingTranscriptions > 1 ? ` (${st.pendingTranscriptions} na fila)` : ""}…`
        : st.lastSummary
          ? `${st.lastSummary}${st.lastSyncedAt ? ` · ${formatTimestamp(st.lastSyncedAt)}` : ""}`
          : st.lastSyncedAt
            ? `Última sincronização: ${formatTimestamp(st.lastSyncedAt)}.`
            : st.isRunning
              ? "Escutando nesta rede. Sem conta e sem nuvem."
              : "Iniciando a sincronização local…";

  const shownError = actionErr ?? st?.lastError ?? null;

  return (
    <SettingsSection id="sec-iphone-sync-offline" title="Sincronização com o iPhone (offline)" action={<><span className={"set-badge" + (st?.enabled && st.isRunning ? " on" : "")}>
          <span className="set-dot" aria-hidden="true" />
          {badgeLabel}
        </span></>}>

      <div className="set">
        <div>
          <b>Sincronizar reuniões com o iPhone</b>
          <small>
            Direto entre os aparelhos, por Wi-Fi e AWDL, com criptografia de ponta a ponta. As gravações feitas no iPhone são transcritas neste Mac e enviadas de volta.
          </small>
        </div>
        <Switch.Root
          className="sw"
          checked={Boolean(st?.enabled)}
          disabled={!st || busy}
          onCheckedChange={(v) => void setEnabled(v)}
          aria-label="Sincronizar reuniões com o iPhone"
        >
          <Switch.Thumb className="sw-th" />
        </Switch.Root>
      </div>

      <div className="set">
        <div>
          <b>{st?.pairedDevices.length ? "Parear outro iPhone" : "Parear um iPhone"}</b>
          <small>{statusLine}</small>
        </div>
        <div className="notes-actions">
          {st?.activePairing ? (
            <button className="btn s sm" type="button" disabled={busy} onClick={() => void cancelPairing()}>
              Cancelar
            </button>
          ) : (
            <button className="btn p sm" type="button" disabled={!st || !st.enabled || busy} onClick={() => void startPairing()}>
              Parear iPhone
            </button>
          )}
        </div>
      </div>

      {st?.activePairing && (
        <div className={"lsync-pair" + (pairingExpired ? " expired" : "")}>
          <div className="lsync-qr" aria-live="polite">
            {st.activePairing.qrDataUrl ? (
              <img src={st.activePairing.qrDataUrl} alt="Código QR para parear o Entrelinhas no iPhone" />
            ) : (
              <span className="lsync-qr-empty">Use o link de pareamento</span>
            )}
            {pairingExpired && (
              <div className="lsync-qr-veil">
                <span>Código expirado</span>
                <button className="btn p sm" type="button" disabled={busy} onClick={() => void startPairing()}>
                  Novo código
                </button>
              </div>
            )}
          </div>

          <div className="lsync-pair-info">
            <div className="lsync-pair-head">
              <b>Leia com o Entrelinhas no iPhone</b>
              <span className={"lsync-countdown" + (remainingSeconds > 0 && remainingSeconds <= 30 ? " low" : "")}>
                {pairingExpired ? "Expirado" : countdownLabel}
              </span>
            </div>
            <div
              className="lsync-timer"
              role="progressbar"
              aria-label="Tempo restante deste código de pareamento"
              aria-valuemin={0}
              aria-valuemax={LOCAL_SYNC_PAIRING_TTL_SECONDS}
              aria-valuenow={remainingSeconds}
            >
              <span style={{ transform: `scaleX(${remainingFraction})` }} />
            </div>
            <ol className="lsync-steps">
              <li>Abra o Entrelinhas no iPhone e vá em <b>Sincronizar</b>.</li>
              <li>Toque em <b>Parear com o Mac</b> e aponte a câmera para este código.</li>
            </ol>
            <div className="lsync-code">
              <code>{st.activePairing.payloadUri}</code>
              <button
                className="btn g icon"
                type="button"
                aria-label={copiedCode ? "Copiado" : "Copiar link de pareamento"}
                data-tip={copiedCode ? "Copiado" : "Copiar link de pareamento"}
                onClick={() => void copyPairingCode(st.activePairing!.payloadUri)}
              >
                {copiedCode ? <Icons.check /> : <Icons.copy />}
              </button>
            </div>
            <small className="lsync-hint">Sem câmera ou usando o Simulator? Cole este link em “Não consegue ler?” no iPhone.</small>
          </div>
        </div>
      )}

      {st && st.pairedDevices.length > 0 && (
        <div className="wr-subblock">
          <span className="eyebrow">iPhones pareados</span>
          <ul className="lsync-devices">
            {st.pairedDevices.map((dev) => (
              <li className="lsync-dev-row" key={dev.deviceId}>
                <span className="lsync-dev-ic" aria-hidden="true"><Icons.phone /></span>
                <div className="lsync-dev-main">
                  <b>{dev.deviceName}</b>
                  <small>
                    {dev.lastSyncedAt ? `Sincronizado em ${formatTimestamp(dev.lastSyncedAt)}` : "Ainda não sincronizado"} · pareado em {formatTimestamp(dev.pairedAt)}
                  </small>
                </div>
                <button
                  className="btn g sm"
                  type="button"
                  disabled={busy}
                  onClick={() => void unpairDevice(dev.deviceId)}
                >
                  Desparear
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}

      {shownError && (
        <div className="notes-warn" role="alert">
          <span>{shownError}</span>
        </div>
      )}
    </SettingsSection>
  );
}

function SelfEmailsEditor({
  emails,
  detected,
  disabled,
  onChange,
}: {
  emails: string[];
  detected: string[];
  disabled: boolean;
  onChange: (next: string[]) => void;
}) {
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const detectedSet = new Set(detected.map((e) => e.toLowerCase()));

  const add = (raw: string) => {
    const clean = raw.trim().toLowerCase();
    if (!clean || !clean.includes("@")) return;
    if (!emails.some((e) => e.toLowerCase() === clean)) {
      onChange([...emails, clean]);
    }
    setDraft("");
  };

  return (
    <div style={{ flex: "1 1 260px", maxWidth: 340 }}>
      <div className="tag-box" onClick={() => inputRef.current?.focus()}>
        {emails.map((email) => (
          <span key={email} className="tag-chip" title={detectedSet.has(email.toLowerCase()) ? "Detectado automaticamente" : "Adicionado à mão"}>
            <span>{email}</span>
            <button
              type="button"
              disabled={disabled}
              aria-label={`Remover ${email}`}
              onClick={() => onChange(emails.filter((e) => e !== email))}
            >
              <Icons.x />
            </button>
          </span>
        ))}
        <input
          ref={inputRef}
          disabled={disabled}
          value={draft}
          placeholder={emails.length ? "Adicionar e-mail…" : "voce@empresa.com"}
          aria-label="Adicionar seu endereço de e-mail"
          onChange={(e) => {
            const v = e.target.value;
            if (v.endsWith(",") || v.endsWith(" ")) add(v.slice(0, -1));
            else setDraft(v);
          }}
          onBlur={() => { if (draft.trim()) add(draft); }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              add(draft);
            }
            if (e.key === "Backspace" && !draft && emails.length) {
              onChange(emails.slice(0, -1));
            }
          }}
        />
      </div>
    </div>
  );
}

function parseCustomTemplateSections(rawPrompt: string, fallbackTitle: string): MeetingTemplateSectionDTO[] {
  const trimmed = rawPrompt.trim();
  if (!trimmed) {
    return [{
      id: "custom-main",
      title: fallbackTitle,
      guidance: "Resuma os pontos principais, as decisões e os próximos passos.",
      kind: "custom",
    }];
  }
  const chunks = trimmed.includes("\n")
    ? trimmed.split(/\r?\n+/)
    : trimmed.split(/\s*,\s*/);
  // The starts of words, so "sistema" is not a "tema".
  const says = (title: string, starts: string) => new RegExp(`(^|[^\\p{L}])(${starts})`, "iu").test(title);
  const inferKind = (title: string): string => {
    if (says(title, "decis|delibera|decision")) return "decisions";
    if (says(title, "tarefa|pendência|próximos? passo|encaminhamento|combinados|action|next step|to-?do\\b")) return "action_items";
    if (says(title, "pergunta|dúvida|em aberto|question|open ")) return "questions";
    if (says(title, "risco|bloqueio|impedimento|blocker|risk")) return "blockers";
    if (says(title, "resumo|visão geral|summary|overview")) return "overview";
    if (says(title, "tópico|tema|assunto|topic")) return "topics";
    return "custom";
  };
  const sections: MeetingTemplateSectionDTO[] = chunks
    .map((line) => line.replace(/^[-*\d.)\s]+/, "").trim())
    .filter(Boolean)
    .map((line, i) => {
      const colon = line.indexOf(":");
      const title = (colon > 0 ? line.slice(0, colon) : line).trim() || `Seção ${i + 1}`;
      const guidance = (colon > 0 ? line.slice(colon + 1) : line).trim() || title;
      return {
        id: `custom-${i + 1}`,
        title,
        guidance,
        kind: inferKind(title),
      };
    });
  return sections.length > 0 ? sections : [{
    id: "custom-main",
    title: fallbackTitle,
    guidance: "Resuma os pontos principais, as decisões e os próximos passos.",
    kind: "custom",
  }];
}
