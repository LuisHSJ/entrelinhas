import { useCallback, useEffect, useState } from "react";
import { Switch } from "@base-ui/react/switch";
import { call, type FullSettings, type PrivacyExcludedApps } from "../bridge";
import { Icons } from "../components/Icons";
import { LocalSetup } from "../components/LocalSetup";
import { LooseRecordingsRow } from "../components/LooseRecordings";
import "../screens.css";
import { PresetSegmented, SettingsAdvanced, SettingsHead, SettingsRow, SettingsSection } from "../components/SettingsLayout";
import { keepAudioPatch, keepAudioState, ON_OFF_OPTIONS } from "../mergedControls";

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");

const RETENTION_OPTIONS = [
  { days: 30, label: "30 dias" },
  { days: 90, label: "90 dias" },
  { days: 180, label: "180 dias" },
  { days: 36500, label: "Para sempre" },
] as const;

export function PrivacyScreen({
  s,
  onUpdate,
  onBack,
  onClearedWorkspace,
}: {
  s: FullSettings | null;
  onUpdate: (patch: Partial<Record<string, boolean | number | string | string[] | null>>) => Promise<void>;
  onBack?: () => void;
  onClearedWorkspace: () => void;
}) {
  const [excluded, setExcluded] = useState<PrivacyExcludedApps | null>(null);
  const [newBundle, setNewBundle] = useState("");
  const [confirmClear, setConfirmClear] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [cleared, setCleared] = useState(false);
  const [copiedCurl, setCopiedCurl] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadPrivacyData = useCallback(() => {
    call("privacy.excludedApps")
      .then((ex) => {
        setExcluded(ex);
        setError(null);
      })
      .catch((e) => setError(errorText(e)));
  }, []);

  useEffect(() => {
    loadPrivacyData();
  }, [loadPrivacyData, s?.hipaaMode]);

  const addBundle = async (bundleId: string) => {
    if (!bundleId.trim()) return;
    setError(null);
    try {
      setExcluded(await call("privacy.addExcludedApp", { bundleId: bundleId.trim() }));
      setNewBundle("");
    } catch (e) {
      setError(errorText(e));
    }
  };

  const removeBundle = async (bundleId: string) => {
    setError(null);
    try {
      setExcluded(await call("privacy.removeExcludedApp", { bundleId }));
    } catch (e) {
      setError(errorText(e));
    }
  };
  const clearWorkspace = async () => {
    setClearing(true);
    setError(null);
    try {
      await call("workspace.clear");
      setConfirmClear(false);
      setCleared(true);
      onClearedWorkspace();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setClearing(false);
    }
  };

  const port = s?.localAPIPort ?? 19222;
  const apiUrl = `http://127.0.0.1:${port}`;
  const curlExample = `curl -s ${apiUrl}/search?q=roadmap`;

  const hipaa = Boolean(s?.hipaaMode);
  const localOnly = Boolean(s?.localOnlyMode);
  const audio = keepAudioState(s);

  return (
    <section className="col set-page">
      <SettingsHead title="Privacidade" sub="O que o Entrelinhas guarda e o que ele lê." onBack={onBack} />

      {error && (
        <div className="scr-err" role="alert">
          <span>{error}</span>
          <button className="btn g sm" type="button" onClick={loadPrivacyData}>Tentar de novo</button>
        </div>
      )}

      <div className="set-body">
        <SettingsSection id="sec-local-only" title="Modo 100% local" description="Nada do que você fala, ouve ou escreve sai deste computador.">
          <div className="set">
            <div>
              <b>Só neste computador</b>
              <small>
                {localOnly
                  ? "Ligado. Interpretação, IAs na nuvem, apps de IA, webhooks para fora e a busca automática de atualizações estão desligados. As chaves e escolhas ficam guardadas para quando você desligar o modo."
                  : "Desliga tudo o que usa a nuvem: interpretação, IAs com chave ou assinatura, apps de IA, webhooks para fora e a busca automática de atualizações. Ditado, reuniões, atas e legendas ao vivo continuam, feitos aqui."}
              </small>
            </div>
            <Switch.Root
              className="sw"
              checked={localOnly}
              disabled={!s}
              onCheckedChange={(v) => void onUpdate({ localOnlyMode: v })}
              aria-label="Modo 100% local"
            >
              <Switch.Thumb className="sw-th" />
            </Switch.Root>
          </div>
          {localOnly && <LocalSetup />}
        </SettingsSection>

        <SettingsSection id="sec-your-data" title="Seus dados" description="Tudo fica neste computador.">
          <div className="set">
            <div>
              <b>Tempo de histórico</b>
              <small>Apaga sozinho os itens mais antigos que esse prazo, com a gravação e o arquivo em Markdown.</small>
            </div>
            <span className="set-select-wrap">
              <select
                className="set-select"
                aria-label="Tempo de histórico"
                disabled={!s}
                value={String(s?.historyRetentionDays ?? 90)}
                onChange={(e) => onUpdate({ historyRetentionDays: Number(e.target.value) })}
              >
                {RETENTION_OPTIONS.map((opt) => (
                  <option key={opt.days} value={String(opt.days)}>{opt.label}</option>
                ))}
              </select>
              <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
            </span>
          </div>

          <SettingsRow
            id="sec-keep-audio"
            title="Guardar gravações de áudio"
            description={
              audio === "custom"
                ? (s?.saveAudioEnabled ? "Personalizado: o áudio de ditados e memos é guardado; o de reuniões, não." : "Personalizado: o áudio de reuniões é guardado; o de ditados e memos, não.")
                : "Guarda o áudio de ditados, memos e reuniões para você ouvir de novo e refazer a transcrição."
            }
          >
            <PresetSegmented label="Guardar gravações de áudio" value={audio} options={ON_OFF_OPTIONS} disabled={!s} onChange={(v) => void onUpdate(keepAudioPatch(v))} />
          </SettingsRow>

          <LooseRecordingsRow refresh={cleared} />

          <div className="set">
            <div>
              <b>Contexto do app</b>
              <small>Anexa aos ditados o nome do app ativo, o título da janela e o endereço (URL).</small>
            </div>
            <Switch.Root
              className="sw"
              checked={Boolean(s?.contextMetadataEnabled)}
              disabled={!s}
              onCheckedChange={(v) => onUpdate({ contextMetadataEnabled: v })}
              aria-label="Contexto do app"
            >
              <Switch.Thumb className="sw-th" />
            </Switch.Root>
          </div>

        </SettingsSection>

        {/* Nothing here turns it on: it comes from a settings file or a backup that already had it. */}
        {hipaa && (
          <SettingsSection id="sec-sharing" title="Modo restrito" description="Definido pela sua organização.">
            <SettingsRow
              id="sec-hipaa"
              title="Modo restrito"
              description="Nada sai deste computador: o contexto da tela, a IA na nuvem e os envios ficam desligados."
            >
              <span className="set-badge on">
                <span className="set-dot" aria-hidden="true" />
                Ligado
              </span>
            </SettingsRow>
          </SettingsSection>
        )}

        <SettingsSection id="sec-danger-zone" title="Zona de perigo" description="Não dá para desfazer." cardClassName="danger-zone">
          <div className="set">
            <div>
              <b>Apagar dados locais</b>
              <small>Remove todos os ditados, memos e reuniões, com as gravações, o histórico do diário, o arquivo em Markdown e as estatísticas, e também o vocabulário, os links, as pastas, as regras de organização e as vozes reconhecidas. Ficam as configurações e as chaves.</small>
            </div>
            {confirmClear ? (
              <div className="wr-link-acts">
                <button className="btn sm danger" type="button" disabled={clearing} onClick={clearWorkspace}>
                  {clearing ? "Apagando…" : "Confirmar"}
                </button>
                <button className="btn g sm" type="button" disabled={clearing} onClick={() => setConfirmClear(false)}>
                  Cancelar
                </button>
              </div>
            ) : (
              <button className="btn sm danger-o" type="button" onClick={() => { setCleared(false); setConfirmClear(true); }}>
                Apagar…
              </button>
            )}
          </div>
          {cleared && <small role="status">Dados locais apagados.</small>}
        </SettingsSection>
        <SettingsAdvanced>
          <SettingsSection id="sec-workspace-folders" title="Pastas do acervo" description="Abra a pasta local do Entrelinhas ou o arquivo em Markdown no Explorador de Arquivos.">
          <div className="set">
            <div>
              <b>Acervo e arquivo</b>
              <small>Abra a pasta local do Entrelinhas ou o arquivo em Markdown no Explorador de Arquivos.</small>
            </div>
            <div className="wr-link-acts">
              <button className="btn s sm" type="button" onClick={() => call("vault.reveal")}>Acervo</button>
              <button className="btn s sm" type="button" onClick={() => call("vault.revealArchive")}>Arquivo</button>
            </div>
          </div>
          </SettingsSection>

          <SettingsSection id="sec-context-capture" title="Captura de contexto" description="O que o Entrelinhas pode ler do app em que você está.">
          <div className="set">
            <div>
              <b>Contexto da tela</b>
              <small>
                {s?.hipaaMode
                  ? "Indisponível com o modo restrito ligado."
                  : !s?.contextMetadataEnabled
                    ? "Ative primeiro o Contexto do app para montar uma linha do tempo local das suas atividades."
                    : "Anota, a cada minuto, o app em uso e o título da janela. Fica só neste computador; não lê o conteúdo nem tira foto da tela."}
              </small>
            </div>
            <Switch.Root
              className="sw"
              checked={Boolean(s?.ambientContextEnabled)}
              disabled={!s || !s.contextMetadataEnabled || Boolean(s.hipaaMode)}
              onCheckedChange={(v) => onUpdate({ ambientContextEnabled: v })}
              aria-label="Contexto da tela"
            >
              <Switch.Thumb className="sw-th" />
            </Switch.Root>
          </div>

          <div className="wr-subblock">
            <span className="eyebrow">Apps ignorados</span>
            <p className="set-card-desc">O Entrelinhas nunca lê o que está nestes apps: nem para o contexto da tela, nem o texto em volta de onde você dita. Campos de senha nunca são lidos, em app nenhum.</p>
            <div className="wr-link-form">
              <input
                className="ai-input"
                placeholder="Nome do app ou do programa (ex.: chrome.exe)"
                value={newBundle}
                onChange={(e) => setNewBundle(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter") addBundle(newBundle); }}
                aria-label="App a ignorar"
              />
              <button className="btn s sm" type="button" disabled={!newBundle.trim()} onClick={() => addBundle(newBundle)}>
                Ignorar
              </button>
            </div>

            {(excluded?.runningApps.length ?? 0) > 0 && (
              <div className="pr-chips">
                {excluded!.runningApps.slice(0, 8).map((app) => (
                  <button key={app.bundleId} type="button" className="md-ask-chip" onClick={() => addBundle(app.bundleId)}>
                    + {app.name}
                  </button>
                ))}
              </div>
            )}

            <div className="wr-links-list">
              {(excluded?.excluded ?? []).map((app) => (
                <div className="set" key={app.bundleId}>
                  <div>
                    <b>{app.name}</b>
                    <small>{app.bundleId}</small>
                  </div>
                  <button className="btn g sm" type="button" onClick={() => removeBundle(app.bundleId)} aria-label={`Remover ${app.bundleId}`}>
                    <Icons.x />
                  </button>
                </div>
              ))}
            </div>
          </div>
          </SettingsSection>

        <SettingsSection id="sec-local-http-api" title="API HTTP local" description="Deixa outros programas deste computador buscarem no seu acervo." action={<><span className={"set-badge" + (s?.localAPIRunning ? " on" : "")}>
              <span className="set-dot" aria-hidden="true" />
              {s?.localAPIRunning ? `127.0.0.1:${port}` : "Desligada"}
            </span></>}>
          <div className="set">
            <div>
              <b>Ativar a API HTTP local</b>
              <small>
                {localOnly
                  ? "Desligada pelo modo 100% local: quem usa esta porta costuma ser um app de IA, que manda o que lê para a nuvem."
                  : "Abre a busca e o contexto do acervo só para este computador (127.0.0.1), com senha de acesso (token Bearer)."}
              </small>
            </div>
            <Switch.Root
              className="sw"
              checked={Boolean(s?.localAPIEnabled) && !localOnly}
              disabled={!s || localOnly}
              onCheckedChange={(v) => onUpdate({ localAPIEnabled: v })}
              aria-label="Ativar a API HTTP local"
            >
              <Switch.Thumb className="sw-th" />
            </Switch.Root>
          </div>
          <div className="set">
            <code className="pr-code">{curlExample}</code>
            <button
              className="btn s sm"
              type="button"
              onClick={() => {
                call("clipboard.write", { text: curlExample }).then(() => {
                  setCopiedCurl(true);
                  window.setTimeout(() => setCopiedCurl(false), 1600);
                });
              }}
            >
              {copiedCurl ? "Copiado" : "Copiar cURL"}
            </button>
          </div>
        </SettingsSection>

        </SettingsAdvanced>
      </div>
    </section>
  );
}
