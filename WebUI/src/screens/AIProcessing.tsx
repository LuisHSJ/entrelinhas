import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Switch } from "@base-ui/react/switch";
import {
  call,
  onPush,
  type AIBYOKProvider,
  type AIEngineResolution,
  type AIProcessingMode,
  type AIStatus,
  type AISubscriptionCLI,
  type AITestResult,
  type AIUpdate,
  type BuiltinAIStatus,
  type DetectedCLI,
  type LocalAIPreset,
} from "../bridge";
import { Icons } from "../components/Icons";
import { notifyAIChanged } from "../components/AIStatusPill";
import { ProviderLogo } from "../components/BrandLogos";
import { byPlatform, isWindowsPlatform } from "../platform";
import "../screens.css";
import "./ai-processing.css";
import { SettingsAdvanced, SettingsHead, SettingsRow, SettingsSection } from "../components/SettingsLayout";
import { AIAppsSection } from "./AIApps";
import { revealAnchor } from "../settingsNav";
import { ConfirmButton } from "../components/ConfirmButton";
import { WITHOUT_CARD } from "../components/LocalSetup";

// Settings › AI: one page for every AI choice. On the page: the engine in use
// (and who handles dictation vs Meetings & Ask), AI cleanup, the four engines
// you can connect, AI apps over MCP, and voice commands. In Advanced: CLI
// preferences, a custom base URL, and the less common command settings.

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");

type ModeSpec = { id: AIProcessingMode; label: string; hint: string; logo: () => ReactNode };
const ALL_MODES: ModeSpec[] = [
  { id: "auto", label: "Automático", hint: "Usa o melhor que houver: sua chave de API, depois o Ollama ou o LM Studio se estiverem abertos, depois uma CLI de assinatura conectada, depois a IA do Entrelinhas (com um modelo baixado) e, por fim, as regras locais.", logo: () => <span className="aip-glyph"><Icons.target /></span> },
  { id: "apple", label: "Apple Intelligence", hint: "Integrada ao macOS. Privada, rápida, sem nada para configurar.", logo: () => <ProviderLogo id="apple-intelligence" size={18} /> },
  { id: "cli", label: "CLI de assinatura", hint: "Usa o Claude Code, o Codex CLI (ChatGPT) ou o Gemini CLI em que você já entrou, para reuniões e perguntas. O ditado continua instantâneo.", logo: () => <span className="aip-logo-pair"><ProviderLogo id="claude-code" size={14} /><ProviderLogo id="codex" size={14} /><ProviderLogo id="gemini" size={14} /></span> },
  { id: "local_ai", label: "IA local", hint: "Um modelo que roda neste computador: a IA do Entrelinhas, ou um seu no Ollama ou no LM Studio.", logo: () => <span className="aip-logo-pair"><ProviderLogo id="ollama" size={15} /><ProviderLogo id="lmstudio" size={15} /></span> },
  { id: "byok", label: "Sua chave de API", hint: "Anthropic, OpenAI, Google Gemini ou OpenRouter, com cobrança na sua própria conta.", logo: () => <ProviderLogo id="gemini" size={18} /> },
  { id: "offline", label: "Regras locais, sem IA", hint: "Sem modelo de IA. Pontuação básica e respostas por palavra-chave, totalmente offline.", logo: () => <span className="aip-glyph"><Icons.cpu /></span> },
];

/** Apple Intelligence is macOS-only: Windows shows the other five, and Auto's hint drops it. */
function modesForPlatform(): ModeSpec[] {
  if (!isWindowsPlatform()) return ALL_MODES;
  return ALL_MODES
    .filter((m) => m.id !== "apple")
    .map((m) => (m.id === "auto" ? { ...m, hint: "Usa sua chave de API, depois o Ollama ou o LM Studio, depois uma CLI de assinatura conectada e, por fim, a IA do Entrelinhas." } : m));
}
const MODES = modesForPlatform();

const PROVIDERS: { id: AIBYOKProvider; label: string; short: string; keyPlaceholder: string }[] = [
  { id: "anthropic", label: "Anthropic", short: "Anthropic", keyPlaceholder: "sk-ant-…" },
  { id: "openai", label: "OpenAI", short: "OpenAI", keyPlaceholder: "sk-…" },
  { id: "gemini", label: "Google Gemini", short: "Gemini", keyPlaceholder: "AIza…" },
  { id: "openrouter", label: "OpenRouter", short: "OpenRouter", keyPlaceholder: "sk-or-…" },
  { id: "custom", label: "Personalizado (compatível com OpenAI)", short: "Personalizado", keyPlaceholder: "Chave de API" },
];

const CLI_SPECS: { id: Exclude<AISubscriptionCLI, "auto">; label: string; short: string; logo: string }[] = [
  { id: "claude", label: "Claude Code", short: "Claude", logo: "claude-code" },
  { id: "codex", label: "Codex CLI (ChatGPT)", short: "Codex", logo: "codex" },
  { id: "gemini", label: "Gemini CLI", short: "Gemini", logo: "gemini" },
];

function resolveSelectedCLI(s: AIStatus | null): DetectedCLI | null {
  if (!s) return null;
  const list = s.cli.detected;
  if (s.cli.preferred !== "auto") {
    return list.find((d) => d.id === s.cli.preferred) ?? null;
  }
  for (const id of ["claude", "codex", "gemini"]) {
    const hit = list.find((d) => d.id === id);
    if (hit) return hit;
  }
  return list[0] ?? null;
}

const PRESETS: { id: LocalAIPreset; label: string }[] = [
  { id: "ollama", label: "Ollama" },
  { id: "lm_studio", label: "LM Studio" },
  { id: "custom", label: "Personalizado" },
];

export function AIProcessingScreen({ onBack }: { onBack?: () => void; /** @deprecated AI apps are on this page now. */ onOpenMCP?: () => void }) {
  const [s, setS] = useState<AIStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [test, setTest] = useState<AITestResult | null>(null);
  const seq = useRef(0);
  const testSeq = useRef(0);

  const load = useCallback(async (busyKey?: string) => {
    const n = ++seq.current;
    if (busyKey) setBusy(busyKey);
    try {
      const r = await call("ai.status");
      if (n === seq.current) {
        setS(r);
        setError(null);
      }
    } catch (e) {
      if (n === seq.current) setError(errorText(e));
    } finally {
      if (busyKey) setBusy((b) => (b === busyKey ? null : b));
    }
  }, []);
  useEffect(() => { void load(); }, [load]);
  // A model download reports progress as models.changed; the status carries it.
  useEffect(() => onPush((e) => { if (e.name === "models.changed") void load(); }), [load]);

  /** Sends a patch; the reply is the resolved status, so "Active right now" follows every change. */
  const update = useCallback(async (patch: AIUpdate, key = "update") => {
    const n = ++seq.current;
    testSeq.current += 1;
    setTest(null);
    setError(null);
    setBusy(key);
    try {
      const next = await call("ai.update", patch);
      if (n === seq.current) setS(next);
      notifyAIChanged();
      return true;
    } catch (e) {
      if (n === seq.current) setError(errorText(e));
      return false;
    } finally {
      setBusy((b) => (b === key ? null : b));
    }
  }, []);

  const clearKey = async (target: "byok" | "local_ai") => {
    const n = ++seq.current;
    testSeq.current += 1;
    setTest(null);
    const key = `clear-${target}`;
    setBusy(key);
    setError(null);
    try {
      const next = await call("ai.clearKey", { target });
      if (n === seq.current) setS(next);
      notifyAIChanged();
    } catch (e) {
      if (n === seq.current) setError(errorText(e));
    } finally {
      setBusy((b) => (b === key ? null : b));
    }
  };

  const localModelAction = async (method: LocalModelMethod, id: string) => {
    const n = ++seq.current;
    const key = `${method}-${id}`;
    setBusy(key);
    setError(null);
    try {
      const next = method === "ai.cancelLocalModel" ? await call(method) : await call(method, { id });
      if (n === seq.current) setS(next);
      notifyAIChanged();
    } catch (e) {
      if (n === seq.current) setError(errorText(e));
    } finally {
      setBusy((b) => (b === key ? null : b));
    }
  };

  const runTest = async () => {
    const t = ++testSeq.current;
    setBusy("test");
    setTest(null);
    try {
      const res = await call("ai.test");
      if (t !== testSeq.current) return;
      setTest(res);
      // A test can find a local server that just started: refresh status without overriding newer edits.
      await load();
    } catch (e) {
      if (t === testSeq.current) {
        setTest({ ok: false, engine: "", latencyMs: 0, models: [], message: errorText(e) });
      }
    } finally {
      setBusy((b) => (b === "test" ? null : b));
    }
  };

  const provider = PROVIDERS.find((p) => p.id === s?.byok.provider) ?? PROVIDERS[0]!;
  const detectedCLIs = s?.cli.detected ?? [];
  const activeCLI = resolveSelectedCLI(s);

  // Progressive disclosure: a setup section opens on its own when its mode is picked.
  const [openSections, setOpenSections] = useState<Set<SetupSection>>(new Set());
  const lastMode = useRef<AIProcessingMode | null>(null);
  useEffect(() => {
    if (!s || s.mode === lastMode.current) return;
    lastMode.current = s.mode;
    const sec = s.mode === "local_ai" && s.localAI.preset === "entrelinhas" ? "builtin" : SECTION_FOR_MODE[s.mode];
    if (sec) setOpenSections((prev) => (prev.has(sec) ? prev : new Set(prev).add(sec)));
  }, [s]);
  const toggleSection = (id: SetupSection) =>
    setOpenSections((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });

  const pickMode = (m: AIProcessingMode) => {
    if (!s || s.mode === m) return;
    setTest(null);
    setS((prev) => (prev ? { ...prev, mode: m } : prev));
    void update({ mode: m }, "mode");
  };

  const dictationResolved: AIEngineResolution | null = s
    ? (s.dictationCleanupEnabled ? s.resolvedDictation : { engineId: "off", label: "Desligado", detail: "Os ditados são colados exatamente como transcritos." })
    : null;

  // In the 100% local mode, what talks to the cloud isn't on offer.
  const localOnly = Boolean(s?.cloudBlocked);
  const modes = localOnly ? MODES.filter((m) => m.id !== "cli" && m.id !== "byok") : MODES;
  const modeSpec = MODES.find((m) => m.id === (s?.mode ?? "auto")) ?? MODES[0]!;
  const modeNeeds = s ? modeNote(s.mode, s) : null;

  return (
    <section className="col set-page ai-page">
      <SettingsHead
        title="IA"
        sub="Quem arruma seus ditados e escreve as atas das reuniões, e quais apps e agentes podem usar o Entrelinhas. Tudo fica neste computador, a menos que você conecte uma IA na nuvem."
        onBack={onBack}
      />

      {error && (
        <div className="scr-err" role="alert">
          <span>{error}</span>
          <button className="btn g sm" type="button" onClick={() => void load()}>Tentar de novo</button>
        </div>
      )}

      <div className="set-body">
        {/* ── the engine in use, and who handles what ────────────────── */}
        <SettingsSection id="sec-notes-ask-engine" title="IA em uso" description={localOnly && modeSpec.id === "auto" ? "Modo 100% local: usa o Ollama ou o LM Studio, se um deles estiver aberto neste computador; senão, a IA do Entrelinhas." : modeSpec.id === "auto" ? "No modo automático, o Entrelinhas usa a melhor IA que você conectou." : modeSpec.hint}>
          <SettingsRow
            title="Modo"
            description={
              <span aria-live="polite">
                {s
                  ? <>Ditado: {dictationResolved?.label ?? "…"} · Reuniões e perguntas: {s.resolvedMeetings.label}{modeNeeds ? ` · ${modeNeeds}` : ""}</>
                  : "Verificando quais IAs estão prontas…"}
              </span>
            }
          >
            <span className="wr-link-acts">
              <Select
                label="IA em uso"
                value={s?.mode ?? "auto"}
                disabled={!s}
                onChange={(v) => pickMode(v as AIProcessingMode)}
                options={modes.map((m) => ({ value: m.id, label: m.label }))}
              />
              <button className="btn s" type="button" disabled={!s || busy === "test"} onClick={runTest}>
                {busy === "test" ? <><span className="ai-spin" aria-hidden="true" />Testando…</> : "Testar"}
              </button>
            </span>
          </SettingsRow>
          {/* A stable live region: rendered empty first so each result is announced. */}
          <div className="ai-test-live" role="status">{test && <TestResult r={test} />}</div>

          <div className="set" id="sec-ai-cleanup">
            <div>
              <b>Arrumar ditados com IA</b>
              <small>Corrige pontuação, vícios de linguagem e formatação antes de colar.</small>
            </div>
            <Switch.Root
              className="sw"
              checked={Boolean(s?.dictationCleanupEnabled)}
              disabled={!s}
              onCheckedChange={(v) => {
                setS((prev) => (prev ? { ...prev, dictationCleanupEnabled: v } : prev));
                void update({ dictationCleanupEnabled: v }, "cleanup");
              }}
              aria-label="Arrumar ditados com IA"
            >
              <Switch.Thumb className="sw-th" />
            </Switch.Root>
          </div>
        </SettingsSection>

        {/* ── connect an engine, one row each ───────────────────────── */}
        <SettingsSection id="sec-connect-an-engine" title="Conectar uma IA" description={localOnly ? "O modo 100% local está ligado: chaves de API e CLIs de assinatura ficam de fora até você desligá-lo em Privacidade." : "Abra uma opção para adicionar uma chave, um servidor ou uma CLI."} cardClassName="aip-setup">
          {!isWindowsPlatform() && <div className="aip-row">
            <span className="aip-logo" aria-hidden="true"><ProviderLogo id="apple-intelligence" size={20} /></span>
            <span className="aip-row-w">
              <b>Apple Intelligence</b>
              <small>
                {s && !s.appleIntelligence.available && s.appleIntelligence.reason
                  ? s.appleIntelligence.reason
                  : "Integrada ao macOS, roda de forma privada no Apple Silicon. Nada para configurar."}
              </small>
            </span>
            {s && (s.appleIntelligence.available
              ? <span className="set-badge on"><span className="set-dot" aria-hidden="true" />Pronta</span>
              : <span className="set-badge"><span className="set-dot" aria-hidden="true" />Indisponível</span>)}
          </div>}

          {!localOnly && <Disclosure
            id="cli"
            open={openSections.has("cli")}
            onToggle={toggleSection}
            logo={<ProviderLogo id={activeCLI?.id === "gemini" ? "gemini" : activeCLI?.id === "codex" ? "codex" : "claude-code"} size={20} />}
            title="CLIs de assinatura (Claude, Codex, Gemini)"
            summary={detectedCLIs.length
              ? `${detectedCLIs.map((c) => c.name).join(" · ")} · só reuniões e perguntas`
              : s
                ? "Claude Code, Codex CLI ou Gemini CLI não detectados"
                : "Verificando…"}
            status={s && (detectedCLIs.length > 0
              ? <span className="set-badge on"><span className="set-dot" aria-hidden="true" />{detectedCLIs.length} {detectedCLIs.length === 1 ? "encontrada" : "encontradas"}</span>
              : <span className="set-badge">Nenhuma encontrada</span>)}
          >
            <p className="aip-plain">
              Usa sua assinatura do Claude Code, Codex (ChatGPT) ou Gemini CLI, em que você já entrou, numa sessão isolada para reuniões e perguntas. O ditado nunca espera por uma CLI.
            </p>
            <div className="aip-cli-grid" role="list" aria-label="CLIs de assinatura detectadas">
              {CLI_SPECS.map((spec) => {
                const hit = detectedCLIs.find((d) => d.id === spec.id);
                return (
                  <span
                    key={spec.id}
                    role="listitem"
                    className={"aip-cli-chip" + (hit ? " on" : "")}
                    data-tip={hit ? `Instalada em ${hit.path}` : `${spec.label} não encontrada no PATH`}
                  >
                    <ProviderLogo id={spec.logo} size={14} />
                    <span>{spec.short}</span>
                    <span className={"set-dot" + (hit ? " on" : "")} aria-hidden="true" />
                    <small>{hit ? "Pronta" : "Ausente"}</small>
                  </span>
                );
              })}
            </div>
          </Disclosure>}

          {s?.localAI.builtin && (
            <BuiltinSection
              b={s.localAI.builtin}
              inUse={(s.mode === "local_ai" || s.mode === "auto") && s.localAI.preset === "entrelinhas"}
              localOnly={localOnly}
              open={openSections.has("builtin")}
              onToggle={toggleSection}
              busy={busy}
              onUse={(id) => void update({
                // Automático already uses it; only a mode that would ignore the choice is changed.
                ...(s.mode === "auto" || s.mode === "local_ai" ? {} : { mode: "local_ai" as const }),
                localAIPreset: "entrelinhas", localAIBuiltinModel: id,
              }, `use-${id}`)}
              onAction={(method, id) => void localModelAction(method, id)}
            />
          )}

          <Disclosure
            id="local_ai"
            open={openSections.has("local_ai")}
            onToggle={toggleSection}
            logo={<span className="aip-logo-pair"><ProviderLogo id="ollama" size={16} /><ProviderLogo id="lmstudio" size={16} /></span>}
            title="Ollama / LM Studio"
            summary={!s ? "Verificando…"
              : s.localAI.reachable && s.localAI.preset !== "entrelinhas" ? `${presetLabel(s.localAI.preset)} rodando · ${s.localAI.detectedModels.length} modelo${s.localAI.detectedModels.length === 1 ? "" : "s"}`
              : "Ollama ou LM Studio neste computador — não está rodando"}
            status={s && (s.localAI.reachable && s.localAI.preset !== "entrelinhas"
              ? <span className="set-badge on"><span className="set-dot" aria-hidden="true" />Rodando</span>
              : <span className="set-badge">Desligado</span>)}
          >
            <p className="aip-plain">Um modelo que você mesmo roda. Gratuito, privado e tão capaz quanto o modelo que você baixar.</p>
            <div className="set">
              <div>
                <b>App</b>
                <small>Abra o app e depois atualize a lista de modelos abaixo.</small>
              </div>
              <Seg
                label="App de IA local"
                value={s?.localAI.preset ?? "ollama"}
                disabled={!s}
                onChange={(v) => void update({ localAIPreset: v as LocalAIPreset }, "preset")}
                options={PRESETS.map((p) => ({ value: p.id, label: p.label }))}
              />
            </div>
            <div className="set">
              <div>
                <b>Modelo</b>
                <small>{s?.localAI.detectedModels.length ? "Modelos que seu servidor já baixou." : "Atualize para listar os modelos que seu servidor já baixou."}</small>
              </div>
              <span className="ai-ctl">
                {s && s.localAI.detectedModels.length > 0 ? (
                  <Select
                    label="Modelo local"
                    value={s.localAI.model}
                    onChange={(v) => void update({ localAIModel: v }, "model")}
                    options={[
                      { value: "", label: `Primeiro disponível (${s.localAI.detectedModels[0]})` },
                      ...(!s.localAI.model || s.localAI.detectedModels.includes(s.localAI.model) ? [] : [{ value: s.localAI.model, label: `${s.localAI.model} (não encontrado)` }]),
                      ...s.localAI.detectedModels.map((m) => ({ value: m, label: m })),
                    ]}
                  />
                ) : (
                  <TextSetting
                    label="Modelo local"
                    value={s?.localAI.model ?? ""}
                    placeholder={s?.localAI.preset === "ollama" ? "llama3.2" : "local-model"}
                    disabled={!s}
                    mono
                    narrow
                    onCommit={(v) => update({ localAIModel: v }, "model")}
                  />
                )}
                <button
                  className="btn g sm icon ai-refresh"
                  type="button"
                  aria-label="Atualizar modelos"
                  title="Atualizar modelos"
                  disabled={!s || busy === "refresh"}
                  onClick={() => void load("refresh")}
                >
                  <span className={busy === "refresh" ? "ai-spin" : "ai-refresh-ic"} aria-hidden="true"><RefreshIcon /></span>
                </button>
              </span>
            </div>
            <details className="aip-adv">
              <summary>Avançado</summary>
              <div className="set">
                <div>
                  <b>Endereço do servidor</b>
                  <small>Compatível com OpenAI. localhost ou qualquer URL https://.</small>
                </div>
                <TextSetting
                  label="Endereço do servidor"
                  value={s?.localAI.endpointUrl ?? ""}
                  disabled={!s}
                  mono
                  onCommit={(v) => update({ localAIEndpointUrl: v }, "endpoint")}
                />
              </div>
              <div className="set">
                <div>
                  <b>Chave de API <span className="ai-opt">opcional</span></b>
                  <small>Só se o seu servidor pedir. Fica guardada com segurança neste computador.</small>
                </div>
                <KeySetting
                  label="Chave de API da IA local"
                  hasKey={Boolean(s?.localAI.hasKey)}
                  hint={s?.localAI.keyHint ?? null}
                  placeholder="Token Bearer"
                  disabled={!s}
                  busy={busy === "localKey" || busy === "clear-local_ai"}
                  onSave={(k) => update({ localAIApiKey: k }, "localKey")}
                  onRemove={() => clearKey("local_ai")}
                />
              </div>
            </details>
          </Disclosure>

          {!localOnly && <Disclosure
            id="byok"
            open={openSections.has("byok")}
            onToggle={toggleSection}
            logo={<ProviderLogo id={providerLogoId(s?.byok.provider ?? "anthropic")} size={20} />}
            title="Sua própria chave de API"
            summary={s?.byok.hasKey ? `Chave salva (${provider.label}) · cobrança na sua conta` : "Anthropic, OpenAI, Google Gemini ou OpenRouter"}
            status={s && (s.byok.hasKey
              ? <span className="set-badge on"><span className="set-dot" aria-hidden="true" />Chave salva</span>
              : <span className="set-badge">Sem chave</span>)}
          >
            <p className="aip-plain">As solicitações vão deste computador direto para o provedor. Sua chave fica {byPlatform("no seu Keychain", "no armazenamento local criptografado (Windows DPAPI)")}.</p>
            <div className="set">
              <div>
                <b>Provedor</b>
                <small>Onde você tem conta.</small>
              </div>
              <div className="aip-providers" role="radiogroup" aria-label="Provedor">
                {PROVIDERS.map((p) => {
                  const on = (s?.byok.provider ?? "anthropic") === p.id;
                  return (
                    <button
                      key={p.id}
                      type="button"
                      role="radio"
                      aria-checked={on}
                      className="aip-prov"
                      disabled={!s}
                      onClick={() => !on && void update({ byokProvider: p.id }, "provider")}
                    >
                      <ProviderLogo id={providerLogoId(p.id)} size={14} />
                      {p.short}
                    </button>
                  );
                })}
              </div>
            </div>
            <div className="set">
              <div>
                <b>Chave de API</b>
                <small>O Entrelinhas nunca mais vai mostrá-la.</small>
              </div>
              <KeySetting
                label={`Chave de API (${provider.label})`}
                hasKey={Boolean(s?.byok.hasKey)}
                hint={s?.byok.keyHint ?? null}
                placeholder={provider.keyPlaceholder}
                disabled={!s}
                busy={busy === "byokKey" || busy === "clear-byok"}
                onSave={(k) => update({ byokApiKey: k }, "byokKey")}
                onRemove={() => clearKey("byok")}
              />
            </div>
            <details className="aip-adv" open={s?.byok.provider === "custom" || undefined}>
              <summary>Avançado</summary>
              <div className="set">
                <div>
                  <b>Modelo</b>
                  <small>{s?.byok.defaultModel ? <>Deixe vazio para usar <span className="mono">{s.byok.defaultModel}</span>.</> : "O nome do modelo que seu endpoint oferece."}</small>
                </div>
                <TextSetting
                  label="Modelo"
                  value={s?.byok.model ?? ""}
                  placeholder={s?.byok.defaultModel || "nome-do-modelo"}
                  disabled={!s}
                  mono
                  onCommit={(v) => update({ byokModel: v }, "byokModel")}
                />
              </div>
            </details>
          </Disclosure>}
        </SettingsSection>

        {localOnly ? (
          <SettingsSection id="sec-ai-apps" title="Conectar apps de IA">
            <p className="aip-plain">Os apps de IA (Claude, ChatGPT, Cursor e outros) mandam o que leem para os servidores deles. Com o modo 100% local ligado, eles não têm acesso ao Entrelinhas.</p>
          </SettingsSection>
        ) : <AIAppsSection />}

        {/* Only cloud options live here. */}
        {!localOnly && <SettingsAdvanced>
          <SettingsSection id="sec-cli-options" title="Opções da CLI de assinatura" description="Qual CLI conectada cuida de reuniões e perguntas, e se o modo automático pode usá-la.">
          <div className="set">
            <div>
              <b>CLI preferida</b>
              <small>{activeCLI ? `Usando ${activeCLI.name} em ${activeCLI.path}` : "Deixe no automático ou escolha uma CLI instalada."}</small>
            </div>
            <Seg
              label="CLI de assinatura preferida"
              value={s?.cli.preferred ?? "auto"}
              disabled={!s}
              onChange={(v) => void update({ preferredCLI: v as AISubscriptionCLI }, "preferredCLI")}
              options={[
                { value: "auto", label: "Automático" },
                ...CLI_SPECS.map((c) => ({ value: c.id, label: c.short })),
              ]}
            />
          </div>
          <div className="set">
            <div>
              <b>Usar CLI de assinatura no modo automático</b>
              <small>No modo automático, reuniões e perguntas usam uma CLI de assinatura conectada se a sua chave de API e a IA local não estiverem ativas.</small>
            </div>
            <Switch.Root
              className="sw"
              checked={Boolean(s?.useCLIInAuto)}
              disabled={!s}
              onCheckedChange={(v) => {
                setS((prev) => (prev ? { ...prev, useCLIInAuto: v } : prev));
                void update({ useCLIInAuto: v }, "cliAuto");
              }}
              aria-label="Usar CLI de assinatura no modo automático para reuniões e perguntas"
            >
              <Switch.Thumb className="sw-th" />
            </Switch.Root>
          </div>
          </SettingsSection>

          <SettingsSection id="sec-custom-base-url" title="URL base personalizada" description="Para um endpoint compatível com OpenAI, usada quando o provedor da sua chave de API é Personalizado.">
            <div className="set">
              <div>
                <b>URL base</b>
                <small>{s?.byok.provider === "custom" ? "Um endpoint /v1 compatível com OpenAI via https://." : "Para usar, escolha Personalizado em Sua própria chave de API."}</small>
              </div>
              <TextSetting
                label="URL base"
                value={s?.byok.baseUrl ?? ""}
                placeholder="https://api.example.com/v1"
                disabled={!s || s.byok.provider !== "custom"}
                mono
                onCommit={(v) => update({ byokBaseUrl: v }, "byokBase")}
              />
            </div>
          </SettingsSection>

          <SettingsSection id="sec-transcript-chat" title="Converse com suas transcrições">
            <div className="set">
              <div>
                <b>Apps de IA</b>
                <small>Claude Desktop, ChatGPT, Codex e Cursor podem buscar nas suas reuniões e ditados.</small>
              </div>
              <button className="btn g sm ai-mcp" type="button" onClick={() => revealAnchor("sec-ai-apps")}>
                <Icons.mcpLogo size={13} />Conectar apps de IA<Icons.chev />
              </button>
            </div>
          </SettingsSection>

        </SettingsAdvanced>}
      </div>
    </section>
  );
}

// ── pieces ────────────────────────────────────────────────────────────────

type SetupSection = "cli" | "builtin" | "local_ai" | "byok";
const SECTION_FOR_MODE: Partial<Record<AIProcessingMode, SetupSection>> = { cli: "cli", local_ai: "local_ai", byok: "byok" };

const presetLabel = (p: LocalAIPreset) => PRESETS.find((x) => x.id === p)?.label ?? "Servidor local";

function providerLogoId(p: AIBYOKProvider): string {
  return p === "anthropic"
    ? "anthropic"
    : p === "openai"
      ? "openai"
      : p === "gemini"
        ? "gemini"
        : p === "openrouter"
          ? "openrouter"
          : "custom";
}

/** What a mode still needs, so a pick never silently falls back. */
function modeNote(m: AIProcessingMode, s: AIStatus | null): string | null {
  if (!s) return null;
  if (m === "apple" && !s.appleIntelligence.available) return "Indisponível neste computador";
  if (m === "cli" && s.cli.detected.length === 0) return "Instale antes o Claude Code, o Codex CLI ou o Gemini CLI";
  if (m === "local_ai") return localAINote(s);
  if (m === "byok" && !s.byok.hasKey) return "Adicione uma chave abaixo";
  return null;
}

/** A setup section: one summary line, details behind a button. */
function Disclosure({ id, open, onToggle, logo, title, summary, status, children }: {
  id: SetupSection; open: boolean; onToggle: (id: SetupSection) => void;
  logo: ReactNode; title: string; summary: string; status?: ReactNode; children: ReactNode;
}) {
  const bodyId = `aip-sec-${id}`;
  return (
    <div className={"aip-sec" + (open ? " open" : "")}>
      <button type="button" className="aip-row aip-sec-h" aria-expanded={open} aria-controls={bodyId} onClick={() => onToggle(id)}>
        <span className="aip-logo" aria-hidden="true">{logo}</span>
        <span className="aip-row-w">
          <b>{title}</b>
          <small>{summary}</small>
        </span>
        {status}
        <span className="aip-chev" aria-hidden="true"><Icons.chevDown /></span>
      </button>
      {open && <div className="aip-sec-body" id={bodyId}>{children}</div>}
    </div>
  );
}
const gb = (bytes: number) => `${(bytes / 1e9).toFixed(1).replace(".", ",")} GB`;

/** What the local AI still needs: a model downloaded, or Ollama / LM Studio open. */
function localAINote(s: AIStatus): string | null {
  if (s.localAI.reachable) return null;
  return s.localAI.preset === "entrelinhas" ? "Baixe um modelo da IA do Entrelinhas" : "Abra o Ollama ou o LM Studio";
}

type LocalModelMethod = "ai.installLocalModel" | "ai.cancelLocalModel" | "ai.removeLocalModel";

const downloadedPct = (b: BuiltinAIStatus) =>
  b.installing ? Math.floor((b.installing.doneBytes / Math.max(1, b.installing.totalBytes)) * 100) : 0;

/** The section's one line, and its badge: downloading, in use, downloaded or not yet. */
function builtinState(b: BuiltinAIStatus, inUse: boolean): { summary: string; badge: ReactNode } {
  const installed = b.models.filter((m) => m.installed);
  const selected = installed.find((m) => m.id === b.selected);
  if (b.installing) {
    const name = b.models.find((m) => m.id === b.installing?.id)?.name ?? "";
    return { summary: `Baixando o ${name} · ${downloadedPct(b)}%`, badge: <span className="set-badge">{downloadedPct(b)}%</span> };
  }
  if (inUse && selected) {
    return { summary: `${selected.name} · escreve as atas neste computador`, badge: <span className="set-badge on"><span className="set-dot" aria-hidden="true" />Em uso</span> };
  }
  if (installed.length > 0) {
    return { summary: `${installed.map((m) => m.name).join(" · ")} baixado`, badge: <span className="set-badge">Baixado</span> };
  }
  return { summary: "Gemma 4, do Google: atas sem internet e sem nada para instalar", badge: <span className="set-badge">Não baixado</span> };
}

/** The Entrelinhas' own AI: a Gemma 4 model the app downloads and runs itself, for notes and questions. */
function BuiltinSection({ b, inUse, localOnly, open, onToggle, busy, onUse, onAction }: {
  b: BuiltinAIStatus; inUse: boolean; localOnly: boolean; open: boolean; onToggle: (id: SetupSection) => void; busy: string | null;
  onUse: (id: string) => void;
  onAction: (method: LocalModelMethod, id: string) => void;
}) {
  const { summary, badge } = builtinState(b, inUse);
  return (
    <Disclosure id="builtin" open={open} onToggle={onToggle} logo={<span className="aip-glyph"><Icons.cpu /></span>} title="IA do Entrelinhas" summary={summary} status={badge}>
      <p className="aip-plain">
        O Entrelinhas baixa um modelo e roda sozinho, sem você instalar mais nada. Ele escreve as atas e responde às perguntas sem que a reunião saia do computador; o ditado continua instantâneo, com as regras locais.
        {b.memoryGb > 0 && <> Este PC tem {b.memoryGb} GB de memória.</>}
      </p>
      {b.lowMemory && <p className="aip-plain aip-warn">Com menos de 12 GB de memória, a ata pode demorar muito ou não caber.</p>}
      {!b.lowMemory && b.graphics === "none" && <p className="aip-plain aip-warn">{WITHOUT_CARD}</p>}
      {!b.serverFound && <p className="aip-plain aip-warn">Esta instalação veio sem o servidor de IA local; reinstale o Entrelinhas para usar.</p>}
      {b.models.map((m) => (
        <BuiltinModelRow key={m.id} b={b} m={m} using={inUse && b.selected === m.id && m.installed} busy={busy} onUse={onUse} onAction={onAction} />
      ))}
      {!localOnly && <p className="aip-plain aip-foot">No modo Automático, uma CLI de assinatura conectada (como o Claude Code) continua na frente; a IA do Entrelinhas entra quando não há outra.</p>}
    </Disclosure>
  );
}

function BuiltinModelRow({ b, m, using, busy, onUse, onAction }: {
  b: BuiltinAIStatus; m: BuiltinAIStatus["models"][number]; using: boolean; busy: string | null;
  onUse: (id: string) => void;
  onAction: (method: LocalModelMethod, id: string) => void;
}) {
  const installing = b.installing?.id === m.id ? b.installing : null;
  const err = b.error?.id === m.id ? b.error.message : null;
  return (
    <div className="set aip-local-model">
      <div>
        <b>
          {m.name}
          {m.id === b.recommended && <span className="aip-rec">Recomendado para este PC</span>}
        </b>
        <small>{m.description} {gb(m.sizeBytes)}.</small>
        {installing && (
          <span className="mdl-prog aip-local-prog" role="progressbar" aria-label={`Download do ${m.name}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={downloadedPct(b)}>
            <span className="mdl-bar"><span style={{ width: `${downloadedPct(b)}%` }} /></span>
            <small>{gb(installing.doneBytes)} de {gb(installing.totalBytes)}</small>
          </span>
        )}
        {err && <small className="aip-local-err" role="alert">{err}</small>}
      </div>
      <span className="ai-ctl">
        <BuiltinModelActions b={b} m={m} using={using} busy={busy} onUse={onUse} onAction={onAction} />
      </span>
    </div>
  );
}

/** "Apagar" asks once more before throwing away gigabytes; the question goes away by itself. */
function ConfirmRemove({ label, disabled, onConfirm }: { label: string; disabled: boolean; onConfirm: () => void }) {
  return <ConfirmButton className="btn g sm ai-rm" question={label} disabled={disabled} onConfirm={onConfirm}>Apagar</ConfirmButton>;
}

function BuiltinModelActions({ b, m, using, busy, onUse, onAction }: {
  b: BuiltinAIStatus; m: BuiltinAIStatus["models"][number]; using: boolean; busy: string | null;
  onUse: (id: string) => void;
  onAction: (method: LocalModelMethod, id: string) => void;
}) {
  if (b.installing?.id === m.id) {
    return <button className="btn g sm" type="button" onClick={() => onAction("ai.cancelLocalModel", "")}>Cancelar</button>;
  }
  if (!m.installed) {
    const leftover = m.leftoverBytes ?? 0;
    return (
      <>
        <button className="btn s sm" type="button" disabled={Boolean(b.installing) || busy === `ai.installLocalModel-${m.id}`} onClick={() => onAction("ai.installLocalModel", m.id)}>
          <Icons.download />{leftover > 0 ? "Continuar" : "Baixar"}
        </button>
        {leftover > 0 && !b.installing && (
          <button className="btn g sm ai-rm" type="button" disabled={busy === `ai.removeLocalModel-${m.id}`} onClick={() => onAction("ai.removeLocalModel", m.id)}>
            Apagar o que foi baixado ({gb(leftover)})
          </button>
        )}
      </>
    );
  }
  return (
    <>
      {using
        ? <span className="set-badge on"><span className="set-dot" aria-hidden="true" />Em uso</span>
        : <button className="btn s sm" type="button" disabled={!b.serverFound || busy === `use-${m.id}`} onClick={() => onUse(m.id)}>Usar</button>}
      <ConfirmRemove label={`Apagar ${gb(m.sizeBytes)}?`} disabled={busy === `ai.removeLocalModel-${m.id}`} onConfirm={() => onAction("ai.removeLocalModel", m.id)} />
    </>
  );
}

function TestResult({ r }: { r: AITestResult }) {
  return (
    <div className={"ai-test" + (r.ok ? "" : " err")}>
      <div className="ai-test-top">
        {r.ok ? <Icons.check /> : <Icons.x />}
        {r.ok ? <b>{r.engine}</b> : <b>Não foi possível conectar</b>}
        {r.ok && <span className="ai-test-ms">{r.latencyMs.toLocaleString("pt-BR")} ms</span>}
      </div>
      <p>{r.message}</p>
      {r.ok && r.models.length > 0 && (
        <ul className="ai-models" aria-label="Modelos encontrados">
          {r.models.map((m) => <li key={m}>{m}</li>)}
        </ul>
      )}
    </div>
  );
}

function Select({ label, value, options, disabled, onChange }: {
  label: string; value: string; options: { value: string; label: string }[]; disabled?: boolean; onChange: (v: string) => void;
}) {
  return (
    <span className="set-select-wrap">
      <select className="set-select" aria-label={label} value={value} disabled={disabled} onChange={(e) => onChange(e.target.value)}>
        {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
      </select>
      <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
    </span>
  );
}

function Seg({ label, value, options, disabled, onChange }: {
  label: string; value: string; options: { value: string; label: string }[]; disabled?: boolean; onChange: (v: string) => void;
}) {
  return (
    <div className="set-seg" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.value} type="button" className="set-seg-btn" aria-pressed={value === o.value} disabled={disabled} onClick={() => value !== o.value && onChange(o.value)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

/** A text field that saves on Enter or blur, and only when it changed. Esc puts it back. */
function TextSetting({ label, value, placeholder, disabled, mono, narrow, onCommit }: {
  label: string; value: string; placeholder?: string; disabled?: boolean; mono?: boolean; narrow?: boolean;
  onCommit: (v: string) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState(value);
  const [invalid, setInvalid] = useState(false);
  useEffect(() => { setDraft(value); setInvalid(false); }, [value]);
  const commit = async () => {
    if (draft.trim() === value.trim()) return;
    const ok = await onCommit(draft.trim());
    setInvalid(!ok);
  };
  return (
    <input
      className={"ai-input" + (mono ? " mono" : "") + (narrow ? " narrow" : "")}
      aria-label={label}
      aria-invalid={invalid || undefined}
      value={draft}
      placeholder={placeholder}
      disabled={disabled}
      spellCheck={false}
      autoCorrect="off"
      autoCapitalize="off"
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") { e.preventDefault(); (e.target as HTMLInputElement).blur(); }
        if (e.key === "Escape") { e.stopPropagation(); setDraft(value); setInvalid(false); }
      }}
    />
  );
}

/** A Keychain key: masked hint and Remove once saved, a password field and Save before. */
function KeySetting({ label, hasKey, hint, placeholder, disabled, busy, onSave, onRemove }: {
  label: string; hasKey: boolean; hint: string | null; placeholder: string; disabled?: boolean; busy?: boolean;
  onSave: (k: string) => Promise<boolean>; onRemove: () => void;
}) {
  const [draft, setDraft] = useState("");
  const [replacing, setReplacing] = useState(false);
  const [empty, setEmpty] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => { if (!hasKey) setReplacing(false); }, [hasKey]);
  useEffect(() => { if (replacing) input.current?.focus(); }, [replacing]);
  const save = async () => {
    // Validate on submit: an empty Save points back at the field instead of doing nothing.
    if (!draft.trim()) { setEmpty(true); input.current?.focus(); return; }
    setEmpty(false);
    if (await onSave(draft.trim())) { setDraft(""); setReplacing(false); }
  };

  if (hasKey && !replacing) {
    return (
      <span className="ai-ctl">
        <span className="ai-key-saved" title="Guardada com segurança neste computador">
          <KeyIcon />
          <span className="mono">{hint ?? "••••"}</span>
        </span>
        <button className="btn g sm" type="button" disabled={disabled || busy} onClick={() => setReplacing(true)}>Trocar</button>
        <ConfirmButton className="btn g sm ai-rm" question="Remover a chave?" disabled={disabled || busy} onConfirm={onRemove}>Remover</ConfirmButton>
      </span>
    );
  }
  return (
    <form className="ai-ctl" onSubmit={(e) => { e.preventDefault(); void save(); }}>
      <input
        ref={input}
        className="ai-input mono narrow"
        type="password"
        name={label}
        aria-label={label}
        aria-invalid={empty || undefined}
        value={draft}
        placeholder={placeholder}
        disabled={disabled}
        autoComplete="off"
        spellCheck={false}
        onChange={(e) => { setDraft(e.target.value); if (empty) setEmpty(false); }}
        onKeyDown={(e) => { if (e.key === "Escape" && replacing) { e.stopPropagation(); setDraft(""); setReplacing(false); } }}
      />
      {replacing && <button className="btn g sm" type="button" onClick={() => { setDraft(""); setReplacing(false); setEmpty(false); }}>Cancelar</button>}
      <button className="btn s sm" type="submit" disabled={disabled || busy}>{busy ? "Salvando…" : "Salvar"}</button>
    </form>
  );
}

function RefreshIcon(): ReactNode {
  return (
    <svg className="ico" viewBox="0 0 16 16" width={14} height={14} fill="none" stroke="currentColor" strokeWidth={1.4} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M13 8a5 5 0 1 1-1.5-3.55M13 2.5v2.8h-2.8" />
    </svg>
  );
}

function KeyIcon(): ReactNode {
  return (
    <svg className="ico" viewBox="0 0 16 16" width={12} height={12} fill="none" stroke="currentColor" strokeWidth={1.4} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <circle cx="5.5" cy="10.5" r="3" /><path d="m7.6 8.4 5.4-5.4M11 5l1.6 1.6M9.6 6.4l1.2 1.2" />
    </svg>
  );
}
