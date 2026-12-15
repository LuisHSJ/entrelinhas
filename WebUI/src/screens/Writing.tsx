import { useCallback, useEffect, useState } from "react";
import { byPlatform, isWindowsPlatform } from "../platform";
import { Switch } from "@base-ui/react/switch";
import { call, type FullSettings, type PersonalizationStatus, type SmartLinkDTO } from "../bridge";
import { Icons } from "../components/Icons";
import { LOCAL_MEMORY_DISCLOSURE, PersonalizationPrivacyCard, PersonalizationResetRow } from "../components/PersonalizationControls";
import "../screens.css";
import { PresetSegmented, SettingsRow, SettingsSection } from "../components/SettingsLayout";
import { WRITING_STYLE_OPTIONS, writingStylePatch, writingStyleState } from "../mergedControls";
import { ConfirmButton } from "../components/ConfirmButton";

// Settings › Dictation: the one Writing style row on the page, and the writing
// options folded into Dictation's Advanced section (text cleanup, per-app
// style, email sign-off, smart links and personalization memory).

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");

type Update = (patch: Partial<Record<string, boolean | number | string | string[] | null>>) => Promise<void>;

const POLISH_OPTIONS = [
  { id: "verbatim", label: "Literal" },
  { id: "clean", label: "Limpo" },
  { id: "polished", label: "Refinado" },
] as const;

const FINISHING_OPTIONS = [
  { id: "fast", label: "Rápido" },
  { id: "balanced", label: "Equilibrado" },
  { id: "thorough", label: "Cuidadoso" },
] as const;

/** Dictation › Writing style: Verbatim, Clean or Polish everywhere, or Custom when apps differ. */
export function WritingStyleRow({ s, onUpdate }: { s: FullSettings | null; onUpdate: Update }) {
  const value = writingStyleState(s);
  return (
    <SettingsRow
      id="sec-writing-style"
      icon={<Icons.pen />}
      title="Estilo de escrita"
      description={
        value === "custom"
          ? "Seus apps usam estilos diferentes. Escolha um para usar em todos, ou ajuste cada um em Avançado."
          : "Literal mantém cada palavra; Limpo corrige erros; Refinado reescreve de leve para soar como texto escrito."
      }
    >
      <PresetSegmented label="Estilo de escrita" value={value} options={WRITING_STYLE_OPTIONS} disabled={!s} onChange={(v) => void onUpdate(writingStylePatch(v))} />
    </SettingsRow>
  );
}

/** Dictation › Advanced: everything about how dictated text is written. */
export function WritingAdvanced({ s, onUpdate }: { s: FullSettings | null; onUpdate: Update }) {
  const [links, setLinks] = useState<SmartLinkDTO[]>([]);
  const [pers, setPers] = useState<PersonalizationStatus | null>(null);
  const [trigger, setTrigger] = useState("");
  const [url, setUrl] = useState("");
  const [label, setLabel] = useState("");
  const [signoffDraft, setSignoffDraft] = useState(s?.emailSignoffName ?? "");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setSignoffDraft(s?.emailSignoffName ?? "");
  }, [s?.emailSignoffName]);

  const loadExtras = useCallback(() => {
    Promise.all([call("smartLinks.list"), call("personalization.status")])
      .then(([l, p]) => {
        setLinks(l);
        setPers(p);
        setError(null);
      })
      .catch((e) => setError(errorText(e)));
  }, []);

  useEffect(() => {
    loadExtras();
  }, [loadExtras]);

  const renderToggle = (key: keyof FullSettings, title: string, desc: string) => (
    <div className="set" key={String(key)}>
      <div>
        <b>{title}</b>
        <small>{desc}</small>
      </div>
      <Switch.Root
        className="sw"
        checked={Boolean(s?.[key])}
        disabled={!s}
        onCheckedChange={(v) => onUpdate({ [key]: v })}
        aria-label={title}
      >
        <Switch.Thumb className="sw-th" />
      </Switch.Root>
    </div>
  );

  const renderSegmented = (
    key: keyof FullSettings,
    title: string,
    desc: string,
    options: readonly { id: string; label: string }[],
  ) => (
    <div className="set" key={String(key)}>
      <div>
        <b>{title}</b>
        <small>{desc}</small>
      </div>
      <div className="set-seg" role="group" aria-label={title}>
        {options.map((opt) => (
          <button
            key={opt.id}
            type="button"
            className="set-seg-btn"
            aria-pressed={s?.[key] === opt.id}
            disabled={!s}
            onClick={() => onUpdate({ [key]: opt.id })}
          >
            {opt.label}
          </button>
        ))}
      </div>
    </div>
  );

  const addLink = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!trigger.trim() || !url.trim()) return;
    setBusy(true);
    setError(null);
    try {
      setLinks(await call("smartLinks.add", { trigger: trigger.trim(), url: url.trim(), label: label.trim() || undefined, isEnabled: true }));
      setTrigger("");
      setUrl("");
      setLabel("");
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {error && (
        <div className="scr-err" role="alert">
          <span>{error}</span>
          <button className="btn g sm" type="button" onClick={loadExtras}>Tentar de novo</button>
        </div>
      )}
        <SettingsSection id="sec-text-cleanup" title="Limpeza do texto" description="Pequenas correções aplicadas a todo ditado.">
          {renderToggle("autoPunctuationEnabled", "Pontuar", "Insere pontos, vírgulas e pontos de interrogação automaticamente. Para quebrar o texto, diga “nova linha”, “novo parágrafo” ou “novo tópico”.")}
          {renderToggle("removeFillersEnabled", "Remover vícios de linguagem", "Tira “hã”, “é…”, “tipo” e outros sons de hesitação.")}
          {renderToggle("removeFalseStartsEnabled", "Remover recomeços", "Limpa frases recomeçadas no meio e autocorreções.")}
          {renderToggle("itnEnabled", "Converter números falados", "Transforma números, datas e horas falados em algarismos.")}
          {renderToggle("bulletPointsEnabled", "Listas com marcadores", "Formata listas faladas como itens com marcadores.")}
          {!isWindowsPlatform() && renderToggle("vocabularyBoostEnabled", "Reforço do vocabulário", "Favorece no reconhecimento as palavras do seu dicionário e os nomes aprendidos.")}
        </SettingsSection>

        <SettingsSection
          id="sec-writing-style-per-app"
          title={byPlatform("Estilo de escrita por app", "Reescrever com a voz")}
          description={byPlatform(
            "Defina um estilo diferente para mensagens, e-mail e todo o resto. Estilos diferentes aparecem como Personalizado acima.",
            "Comandos falados sobre um texto já escrito.",
          )}
        >
          {!isWindowsPlatform() && renderSegmented("polishLevelChat", "Mensagens", "Slack, WhatsApp e outros apps de conversa.", POLISH_OPTIONS)}
          {!isWindowsPlatform() && renderSegmented("polishLevelEmail", "E-mail", "Janelas de escrever e-mail detectadas.", POLISH_OPTIONS)}
          {!isWindowsPlatform() && renderSegmented("polishLevelOther", "Todo o resto", "Documentos, anotações e outros lugares onde você escreve.", POLISH_OPTIONS)}
          {!isWindowsPlatform() && renderSegmented("dictationFinishingMode", "Velocidade de finalização", "Tempo máximo para o polimento na nuvem antes de entregar o texto local.", FINISHING_OPTIONS)}
          {renderToggle("selectionTransformEnabled", "Reescrever o texto selecionado", "Selecione um texto, aperte o atalho e fale um comando como “deixe isto mais curto”.")}
        </SettingsSection>

        {!isWindowsPlatform() && <SettingsSection title="Despedida do e-mail" description="Uma despedida acrescentada aos e-mails ditados." id="sec-email-footer">
          <div className="set">
            <div>
              <b>Nome na despedida</b>
              <small>Deixe vazio para usar seu nome de exibição.</small>
            </div>
            <input
              className="ai-input set-text-input"
              type="text"
              value={signoffDraft}
              placeholder={s?.userDisplayName ?? "Seu nome"}
              onChange={(e) => setSignoffDraft(e.target.value)}
              onBlur={() => onUpdate({ emailSignoffName: signoffDraft })}
              aria-label="Nome na despedida"
            />
          </div>
          {!isWindowsPlatform() && renderToggle("emailSignatureEnabled", "Adicionar rodapé do Entrelinhas", "Acrescentado nas janelas de escrever e-mail detectadas.")}
        </SettingsSection>}

        <SettingsSection title="Links inteligentes" description={<>Diga uma frase-gatilho para ela virar um link em Markdown ou um endereço simples durante o ditado.</>} id="smart-links">

          <form className="wr-link-form" onSubmit={addLink}>
            <input
              className="ai-input"
              placeholder="Quando eu disser (ex.: link de agendamento)"
              value={trigger}
              onChange={(e) => setTrigger(e.target.value)}
              aria-label="Frase-gatilho"
            />
            <input
              className="ai-input"
              placeholder="URL (https://…)"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              aria-label="URL de destino"
            />
            <input
              className="ai-input"
              placeholder="Rótulo (opcional)"
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              aria-label="Rótulo exibido"
            />
            <button className="btn p sm" type="submit" disabled={busy || !trigger.trim() || !url.trim()}>Adicionar</button>
          </form>

          {links.length > 0 && (
            <div className="wr-links-list">
              {links.map((lk) => (
                <div className="set" key={lk.id}>
                  <div>
                    <b>{lk.trigger}</b>
                    <small>{lk.url}</small>
                  </div>
                  <div className="wr-link-acts">
                    <Switch.Root
                      className="sw"
                      checked={lk.isEnabled}
                      onCheckedChange={(v) => call("smartLinks.update", { id: lk.id, isEnabled: v }).then(setLinks)}
                      aria-label={`Ativar ${lk.trigger}`}
                    >
                      <Switch.Thumb className="sw-th" />
                    </Switch.Root>
                    <ConfirmButton
                      className="btn g sm"
                      question="Excluir?"
                      onConfirm={() => void call("smartLinks.delete", { id: lk.id }).then(setLinks)}
                      aria-label={`Excluir ${lk.trigger}`}
                    >
                      <Icons.trash />
                    </ConfirmButton>
                  </div>
                </div>
              ))}
            </div>
          )}
        </SettingsSection>

        {pers?.debugDiagnosticsAvailable ? (
          <SettingsSection title="Memória de personalização" description={LOCAL_MEMORY_DISCLOSURE} action={<><button className="btn g sm" type="button" onClick={loadExtras}>Atualizar</button></>} id="personalization">

            <div className="wr-stats">
              <div className="wr-stat">
                <b>{pers.eligibleTermsCount}</b>
                <small>Termos elegíveis</small>
              </div>
              <div className="wr-stat">
                <b>{pers.eligibleHabitsCount}</b>
                <small>Hábitos de escrita</small>
              </div>
              <div className="wr-stat">
                <b>{pers.eligibleFormattingCount}</b>
                <small>Regras de formatação</small>
              </div>
              <div className="wr-stat">
                <b>{pers.outcomesNoEditText}</b>
                <small>Sem edição depois</small>
              </div>
            </div>

            {pers.entities.length > 0 && (
              <div className="wr-subblock">
                <span className="eyebrow">Termos aprendidos</span>
                {pers.entities.slice(0, 12).map((ent) => (
                  <div className="set" key={ent.id}>
                    <div>
                      <b>{ent.value}</b>
                      <small>{ent.type} · {ent.scope} · {Math.round(ent.confidence * 100)}% de confiança</small>
                    </div>
                    <div className="wr-link-acts">
                      <button
                        className={"btn sm " + (ent.isUserPinned ? "p" : "s")}
                        type="button"
                        onClick={() => call("personalization.toggleEntity", { id: ent.id, action: "pin" }).then(setPers)}
                      >
                        {ent.isUserPinned ? "Fixado" : "Fixar"}
                      </button>
                      <button
                        className="btn g sm"
                        type="button"
                        onClick={() => call("personalization.toggleEntity", { id: ent.id, action: "suppress" }).then(setPers)}
                      >
                        {ent.isSuppressed ? "Reativar" : "Desativar"}
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}

            {pers.formatPreferences.length > 0 && (
              <div className="wr-subblock">
                <span className="eyebrow">Regras de formatação</span>
                {pers.formatPreferences.map((fp) => (
                  <div className="set" key={fp.id}>
                    <div>
                      <b>{fp.category} ({fp.scope})</b>
                      <small>Prefere: {fp.preferredValue}</small>
                    </div>
                    <button
                      className="btn s sm"
                      type="button"
                      onClick={() => call("personalization.togglePreference", { id: fp.id, isSuppressed: !fp.isSuppressed }).then(setPers)}
                    >
                      {fp.isSuppressed ? "Ativar" : "Desativar"}
                    </button>
                  </div>
                ))}
              </div>
            )}

            <PersonalizationResetRow
              onReset={async () => {
                setError(null);
                try {
                  setPers(await call("personalization.reset"));
                } catch (e) {
                  setError(errorText(e));
                  throw e;
                }
              }}
            />
          </SettingsSection>
        ) : (
          <PersonalizationPrivacyCard
            pers={pers}
            onReset={async () => {
              setError(null);
              try {
                setPers(await call("personalization.reset"));
              } catch (e) {
                setError(errorText(e));
                throw e;
              }
            }}
          />
        )}
    </>
  );
}
