import { Fragment, useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Switch } from "@base-ui/react/switch";
import { call, onPush, type OnboardingSnapshot } from "../bridge";
import { Icons } from "../components/Icons";
import { Keycap, keyName, keySpec } from "../components/Keys";
import { Mark } from "../components/Mark";
import { startDownloads, type LocalPart } from "../components/LocalSetup";
import { LocalStep, LocalStepActions } from "./OnboardingLocal";
import { ModelPrep } from "./OnboardingModelPrep";
import "../screens.css";
import { displayKeyLabel, shortKey, triggerOptionLabel } from "../hotkeys";
import { byPlatform, isWindowsPlatform, localizeCopy } from "../platform";

// First run, from first principles: one promise, the access we truly need, whether
// anything may use the cloud, then one real dictation. Step keys stay `welcome`,
// `permissions`, `local`, `practice` and `done` so native analytics and tests keep matching.

type StepId = "welcome" | "permissions" | "local" | "practice" | "done";
type PermissionKind = "microphone" | "accessibility" | "inputMonitoring";

const STEP_LABEL: Record<StepId, string> = {
  welcome: "Boas-vindas",
  permissions: "Acesso",
  local: "Privacidade",
  practice: "Testar",
  done: "Pronto",
};

export const PRACTICE_SENTENCE = "Testando o Entrelinhas — isso é muito mais rápido do que digitar.";
const METER_BARS = 24;

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");

/** The trigger as keycaps: "Right Alt" → one cap, "Ctrl + Shift + Space" → three. */
export function triggerKeys(label: string | undefined): string[] {
  const text = shortKey(label?.trim() || "fn");
  // "FN / Globe" is one key; "+" joins a chord.
  const parts = text.includes("+") ? text.split(/\s*\+\s*/).filter(Boolean) : [text];
  return parts.length ? parts : ["fn"];
}

/** The steps this person will actually see. Access only appears when something
 *  is missing, or once they have been there, so nobody clicks through a page of
 *  "Allowed". */
export function visibleSteps(requiredGranted: boolean, sawPermissions: boolean, current: string): StepId[] {
  const showPerms = !requiredGranted || sawPermissions || current === "permissions";
  return showPerms ? ["welcome", "permissions", "local", "practice", "done"] : ["welcome", "local", "practice", "done"];
}

/** Where "Back" goes from each step, skipping an Access step that was never shown. */
export function previousStep(current: string, showsPermissions: boolean): StepId | null {
  switch (current) {
    case "permissions": return "welcome";
    case "local": return showsPermissions ? "permissions" : "welcome";
    case "practice": return "local";
    case "done": return "practice";
    default: return null;
  }
}

/** A one-click better trigger when fn is unreliable on this keyboard. */
function fallbackTrigger(snap: OnboardingSnapshot): { id: string; label: string } | null {
  const preferred = snap.triggerOptions.find((o) => o.id === "rightOption" || o.id === "rightAlt")
    ?? snap.triggerOptions.find((o) => /right (option|alt)|alt direito/i.test(o.label));
  if (!preferred || preferred.id === snap.triggerKey) return null;
  return preferred;
}

function Stepper({ steps, current }: { steps: StepId[]; current: string }) {
  const at = Math.max(0, steps.indexOf(current as StepId));
  return (
    <ol className="onb-steps" aria-label="Progresso da configuração">
      {steps.map((id, i) => {
        const state = i < at ? "done" : i === at ? "current" : "todo";
        return (
          <li key={id} className="onb-step" data-state={state} aria-current={state === "current" ? "step" : undefined}>
            <span className="onb-step-mark" aria-hidden="true">{state === "done" ? <Icons.check /> : null}</span>
            <span className="onb-step-label">{STEP_LABEL[id]}</span>
            {state === "done" && <span className="sr-only">, concluído</span>}
          </li>
        );
      })}
    </ol>
  );
}

/** The trigger drawn as the physical key(s); pressed while recording. */
function TriggerCaps({ label, on, size = "hero" }: { label: string | undefined; on?: boolean; size?: "hero" | "row" }) {
  const keys = triggerKeys(label);
  return (
    <span className={"keys onb-caps" + (size === "hero" ? " onb-caps-hero" : "")} data-on={on || undefined}>
      {keys.map((k, i) => (
        <Fragment key={i}>
          {i > 0 && <span className="keys-plus"><span aria-hidden="true">+</span><span className="sr-only"> mais </span></span>}
          <Keycap k={keySpec(k)} on={on} />
        </Fragment>
      ))}
    </span>
  );
}

function Chord({ keys }: { keys: string[] }) {
  return (
    <span className="keys onb-caps">
      {keys.map((k, i) => (
        <Fragment key={i}>
          {i > 0 && <span className="keys-plus"><span aria-hidden="true">+</span><span className="sr-only"> mais </span></span>}
          <Keycap k={keySpec(k)} />
        </Fragment>
      ))}
    </span>
  );
}

function Meter({ levels }: { levels: number[] }) {
  return (
    <div className="onb-meter" role="meter" aria-label="Nível do microfone" aria-valuemin={0} aria-valuemax={100}
      aria-valuenow={Math.round((levels[levels.length - 1] ?? 0) * 100)}>
      {levels.map((l, i) => (
        <span key={i} className="onb-meter-bar" style={{ height: `${Math.round(12 + Math.min(1, l) * 88)}%` }} />
      ))}
    </div>
  );
}

function Tag({ tone, children }: { tone: "req" | "opt" | "ok"; children: ReactNode }) {
  return <span className="onb-tag" data-tone={tone}>{children}</span>;
}

export function Onboarding() {
  const [snap, setSnap] = useState<OnboardingSnapshot | null>(null);
  const [levels, setLevels] = useState<number[]>(() => Array(METER_BARS).fill(0));
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [agentAccess, setAgentAccess] = useState(true);
  const [sawPermissions, setSawPermissions] = useState(false);
  /** What the 100% local mode still has to download. */
  const [left, setLeft] = useState<LocalPart[]>([]);
  const agentTouched = useRef(false);
  const padRef = useRef<HTMLTextAreaElement>(null);
  const windows = isWindowsPlatform();

  const apply = useCallback((next: OnboardingSnapshot) => {
    setSnap(next);
    if (!agentTouched.current) setAgentAccess(next.agentAccessEnabled);
    if (next.step === "permissions") setSawPermissions(true);
  }, []);

  const load = useCallback(() => {
    return call("onboarding.state")
      .then((res) => { apply(res); setError(null); })
      .catch((e) => setError(errorText(e)));
  }, [apply]);

  useEffect(() => {
    load().then(() => call("app.ready").catch(() => undefined));
    return onPush((e) => {
      if (e.name === "onboarding.changed") {
        if (e.payload) apply(e.payload);
      } else if (e.name === "mic.level") {
        const level = e.payload.active === false ? 0 : Math.max(0, Math.min(1, e.payload.level));
        setLevels((prev) => [...prev.slice(1), level]);
      } else if (e.name === "models.changed") {
        load();
      }
    });
  }, [load, apply]);

  /** Every action goes through here: one in flight at a time, errors shown, never stuck busy. */
  const run = async (key: string, fn: () => Promise<OnboardingSnapshot | void | unknown>) => {
    setBusy(key);
    setError(null);
    try {
      const res = await fn();
      if (res && typeof res === "object" && "step" in (res as object)) apply(res as OnboardingSnapshot);
      return true;
    } catch (e) {
      setError(errorText(e));
      return false;
    } finally {
      setBusy(null);
    }
  };

  const setStep = (step: StepId) => run(`step:${step}`, () => call("onboarding.setStep", { step }));
  const setLocalOnly = (enabled: boolean) => run("local", () => call("onboarding.setLocalOnly", { enabled }));
  const leaveLocal = (withDownloads: boolean) => run("step:practice", async () => {
    const failed = withDownloads ? await startDownloads(left) : null;
    if (failed) throw new Error(failed);
    return call("onboarding.setStep", { step: "practice" });
  });
  const requestPermission = (kind: PermissionKind) => run(`perm:${kind}`, () => call("onboarding.requestPermission", { kind }));
  const selectTrigger = (trigger: string) => run("trigger", () => call("onboarding.selectTrigger", { trigger }));
  const selectMic = (selection: string) => run("mic", () => call("onboarding.selectMic", { selection }));
  const downloadModel = () => run("model", () => call("onboarding.downloadModel"));
  const checkMicAgain = () => run("refresh", async () => {
    await call("mic.refresh");
    return call("onboarding.state");
  });
  const skipPractice = () => run("skip", async () => {
    const after = await call("onboarding.skipPractice");
    // macOS stays on the step and unlocks Continue; Windows jumps ahead. Land on Done either way.
    return after.step === "done" ? after : call("onboarding.setStep", { step: "done" });
  });
  const finish = () => run("finish", () => call("onboarding.finish", { enableAgentAccess: agentAccess && !snap?.localOnly }));

  const current = (snap?.step ?? "welcome") as StepId;
  const perms = snap?.permissions;
  const requiredGranted = Boolean(perms?.microphone && perms?.accessibility);
  const steps = visibleSteps(requiredGranted, sawPermissions, current);
  const back = previousStep(current, steps.includes("permissions"));
  const triggerLabel = snap ? displayKeyLabel(snap.triggerKeyLabel) : undefined;
  // Spoken name for copy: "fn", "Right Option", "Right Alt", "Ctrl + Shift + Space".
  const triggerName = triggerKeys(triggerLabel).map((k) => keyName(keySpec(k), windows ? "pc" : "mac")).join(" + ");
  const memoAvailable = !triggerKeys(triggerLabel).some((k) => keySpec(k).id === "control");
  const hold = (snap?.hotkeyMode ?? "hold") !== "toggle";
  const model = snap?.model;
  const pct = Math.round(Math.max(0, Math.min(1, model?.progress ?? 0)) * 100);
  const recording = Boolean(snap?.isRecording);
  const finishing = Boolean(snap?.isFinishingCapture);
  const practiceReady = Boolean(model?.ready);
  const hasPreview = Boolean(snap?.practicePreview);
  const noMics = (snap?.availableMics.length ?? 0) === 0;
  const micAttention = Boolean(snap?.lastFailureWasMicrophoneStart) || noMics;

  // Practice: keep the pad focused so text dictated into this window lands
  // somewhere visible instead of beeping at nothing.
  useEffect(() => {
    if (current === "practice" && practiceReady && !recording && !finishing && !hasPreview) {
      padRef.current?.focus({ preventScroll: true });
    }
  }, [current, practiceReady, recording, finishing, hasPreview]);

  // Clear the meter between takes so a new attempt starts from silence.
  useEffect(() => {
    if (!recording) setLevels(Array(METER_BARS).fill(0));
  }, [recording]);

  const getStarted = () => setStep(requiredGranted ? "local" : "permissions");

  return (
    <div className="onb-shell" data-step={current} data-ready={snap ? "" : undefined}>
      <header className="onb-top" data-drag>
        <Stepper steps={steps} current={current} />
      </header>

      <main className="onb-main">
        <div className="onb-body">
          {error && (
            <div className="scr-err onb-err" role="alert">
              <span>{error}</span>
              <button type="button" className="btn g sm" onClick={() => setError(null)}>Fechar</button>
            </div>
          )}

          {current === "welcome" && (
            <section className="onb-stage onb-welcome" aria-labelledby="onb-h">
              <div className="onb-mark" aria-hidden="true"><Mark size={40} /></div>
              <h1 id="onb-h" className="onb-title">O que é dito, escrito.</h1>
              <p className="onb-lead">
                O Entrelinhas digita o que você fala em qualquer app. O ditado é transcrito neste computador: sua voz não sai dele.
              </p>
              <ul className="onb-points">
                <li><Icons.memo /><span><b>Fale em vez de digitar</b><small>Segure uma tecla, fale e solte. O texto aparece onde está o cursor.</small></span></li>
                <li><Icons.shield /><span><b>Privado por padrão</b><small>Ditados, memos e reuniões são transcritos aqui, sem conta. A nuvem só entra se você deixar, e você escolhe daqui a pouco.</small></span></li>
                <li><Icons.vault /><span><b>Memos e reuniões também</b><small>Tudo fica salvo no seu próprio acervo, neste computador.</small></span></li>
              </ul>
              {model && !model.ready && (model.isDownloading || model.statusText) && !model.error && (
                <p className="onb-quiet" aria-live="polite">
                  <span className="onb-spin" aria-hidden="true" />
                  {model.isDownloading ? `Preparando o ${model.displayName} em segundo plano · ${pct}%` : `Carregando o ${model.displayName}…`}
                </p>
              )}
              {model?.ready && (
                <p className="onb-quiet"><Icons.check />O {model.displayName} está pronto</p>
              )}
            </section>
          )}

          {current === "permissions" && (
            <section className="onb-stage" aria-labelledby="onb-h">
              <h1 id="onb-h" className="onb-title">
                {windows ? (perms?.microphone ? "Microfone conectado" : "Conecte um microfone") : requiredGranted ? "Tudo certo" : "Duas permissões rápidas"}
              </h1>
              <p className="onb-lead">
                {windows
                  ? "O Entrelinhas precisa de um microfone que ele tenha permissão para usar. Nada é gravado até você apertar sua tecla."
                  : "Para o Entrelinhas ouvir você e digitar por você. Nada é gravado até você apertar sua tecla."}
              </p>

              <div className="onb-perms">
                <PermissionRow
                  icon={<Icons.mic />}
                  title="Microfone"
                  required
                  granted={Boolean(perms?.microphone)}
                  desc={windows ? "Conecte um microfone ou permita o acesso ao microfone nas Configurações do Windows." : "Ouve sua voz para que ela seja transcrita neste Mac."}
                  hint={windows
                    ? "Conectou um microfone ou mudou a configuração? Verifique de novo."
                    : perms?.microphoneNotDetermined ? null : "Ative o Entrelinhas em Microfone, nos Ajustes do Sistema. A gente percebe na hora."}
                  action={perms?.microphoneNotDetermined && !windows ? "Permitir" : "Abrir configurações"}
                  busy={busy === "perm:microphone"}
                  onAction={() => requestPermission("microphone")}
                  extra={windows && !perms?.microphone ? (
                    <button type="button" className="btn s sm" disabled={busy === "refresh"} onClick={checkMicAgain}>
                      {busy === "refresh" ? "Verificando…" : "Verificar de novo"}
                    </button>
                  ) : null}
                />
                {!windows && (
                  <PermissionRow
                    icon={<Icons.pen />}
                    title="Acessibilidade"
                    required
                    granted={Boolean(perms?.accessibility)}
                    desc="Permite que o Entrelinhas digite suas palavras no app que você está usando."
                    hint={perms?.accessibilityPromptFired ? "Ative o Entrelinhas em Acessibilidade, nos Ajustes do Sistema. A gente percebe na hora." : null}
                    action={perms?.accessibilityPromptFired ? "Abrir configurações" : "Permitir"}
                    busy={busy === "perm:accessibility"}
                    onAction={() => requestPermission("accessibility")}
                  />
                )}
                {!windows && (
                  <PermissionRow
                    icon={<Icons.shortcut />}
                    title="Monitoração de entrada"
                    granted={Boolean(perms?.inputMonitoring)}
                    desc={`Faz ${triggerName} funcionar em todos os apps, até em campos de senha.`}
                    hint={perms?.inputMonitoringPromptFired && !perms?.inputMonitoring ? "Ative o Entrelinhas em Monitoração de Entrada, nos Ajustes do Sistema." : null}
                    action={perms?.inputMonitoringPromptFired ? "Abrir configurações" : "Permitir"}
                    secondary
                    busy={busy === "perm:inputMonitoring"}
                    onAction={() => requestPermission("inputMonitoring")}
                  />
                )}
              </div>

              {requiredGranted && (
                <p className="onb-ok" role="status"><Icons.check />Tudo o que o Entrelinhas precisa está ativado.</p>
              )}
            </section>
          )}

          {current === "local" && snap && <LocalStep snap={snap} busy={busy === "local"} onPick={(v) => { void setLocalOnly(v); }} onLeft={setLeft} />}

          {current === "practice" && snap && (
            <section className="onb-stage onb-practice" aria-labelledby="onb-h">
              {!practiceReady ? (
                <ModelPrep snap={snap} pct={pct} busy={busy === "model"} onDownload={downloadModel} />
              ) : hasPreview && !recording && !finishing ? (
                <div className="onb-result" role="status">
                  <span className="onb-badge-ok" aria-hidden="true"><Icons.check /></span>
                  <h1 id="onb-h" className="onb-title">Funcionou</h1>
                  <blockquote className="onb-quote">“{snap.practicePreview}”</blockquote>
                  <p className="onb-lead">
                    {snap.deliveredAppName ? <>Enviado para <b>{snap.deliveredAppName}</b>.</> : "Capturado aqui mesmo, sem tocar no teclado."}
                    {" "}Quer tentar de novo? {hold ? "Segure" : "Aperte"} {triggerName} outra vez.
                  </p>
                </div>
              ) : snap.practiceOutcome === "already_activated" && !recording && !finishing ? (
                <div className="onb-result" role="status">
                  <span className="onb-badge-ok" aria-hidden="true"><Icons.check /></span>
                  <h1 id="onb-h" className="onb-title">Você já ditou aqui antes</h1>
                  <p className="onb-lead">Continue quando quiser ou {hold ? "segure" : "aperte"} sua tecla para testar mais uma vez.</p>
                  <TriggerCaps label={triggerLabel} />
                </div>
              ) : (
                <>
                  <h1 id="onb-h" className="onb-title">
                    {recording ? "Ouvindo…" : finishing ? "Transcrevendo…" : hold ? `Segure ${triggerName} e leia isto` : `Aperte ${triggerName} e leia isto`}
                  </h1>
                  <div className="onb-hero" data-phase={recording ? "recording" : finishing ? "finishing" : "idle"}>
                    <TriggerCaps label={triggerLabel} on={recording} />
                    {recording ? (
                      <div className="onb-live" aria-live="polite">
                        <span className="onb-live-dot" aria-hidden="true" />
                        <Meter levels={levels} />
                      </div>
                    ) : finishing ? (
                      <p className="onb-quiet" aria-live="polite"><span className="onb-spin" aria-hidden="true" />Transformando suas palavras em texto</p>
                    ) : (
                      <p className="onb-hint">
                        {hold ? "Segure a tecla, diga a frase e solte." : "Aperte uma vez, diga a frase e aperte de novo."}
                      </p>
                    )}
                  </div>
                  <p className="onb-sample">“{PRACTICE_SENTENCE}”</p>
                  {(snap.failedAttempts ?? 0) > 0 && !recording && !finishing && (
                    <p className="onb-coach" role="alert">
                      {snap.lastFailureWasMicrophoneStart
                        ? noMics
                          ? "Nenhum microfone encontrado. Conecte um e verifique de novo."
                          : "O microfone não iniciou. Escolha outro abaixo ou verifique de novo."
                        : `Não deu para ouvir nada. Continue ${hold ? "segurando" : "gravando com"} ${triggerName} por um segundo a mais enquanto fala, ou troque o microfone abaixo.`}
                    </p>
                  )}
                  <textarea
                    ref={padRef}
                    className="onb-pad"
                    rows={2}
                    aria-label="Texto de teste"
                    placeholder="Suas palavras aparecem aqui ou em qualquer app em que você clicar."
                    spellCheck={false}
                  />
                </>
              )}

              {snap.fnFallbackReason && fallbackTrigger(snap) && (
                <div className="onb-note" role="note">
                  <span>{localizeCopy(snap.fnFallbackReason)}</span>
                  <button type="button" className="btn s sm" disabled={busy === "trigger"}
                    onClick={() => selectTrigger(fallbackTrigger(snap)!.id)}>
                    Usar {displayKeyLabel(fallbackTrigger(snap)!.label)}
                  </button>
                </div>
              )}

              <div className="onb-controls">
                <label className="onb-ctl">
                  <span className="onb-ctl-label">Tecla</span>
                  <span className="set-select-wrap">
                    <select className="set-select" aria-label="Tecla de ativação" value={snap.triggerKey}
                      disabled={busy === "trigger" || recording}
                      onChange={(e) => selectTrigger(e.target.value)}>
                      {snap.triggerOptions.map((opt) => (
                        <option key={opt.id} value={opt.id}>{triggerOptionLabel(opt.label)}</option>
                      ))}
                    </select>
                    <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
                  </span>
                </label>
                {(snap.showsMicrophonePicker || micAttention) && (
                  <label className="onb-ctl" data-attention={micAttention || undefined}>
                    <span className="onb-ctl-label">Microfone</span>
                    <span className="set-select-wrap">
                      <select className="set-select" aria-label="Microfone" value={snap.selectedMic}
                        disabled={busy === "mic" || recording}
                        onChange={(e) => selectMic(e.target.value)}>
                        <option value="automatic">Automático</option>
                        <option value="systemDefault">Padrão do sistema</option>
                        {snap.availableMics.map((m) => (
                          <option key={m.uid} value={m.uid}>{m.name}</option>
                        ))}
                      </select>
                      <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
                    </span>
                    {micAttention && (
                      <button type="button" className="btn s sm" disabled={busy === "refresh"} onClick={checkMicAgain}>
                        {busy === "refresh" ? "Verificando…" : "Verificar de novo"}
                      </button>
                    )}
                  </label>
                )}
              </div>
            </section>
          )}

          {current === "done" && (
            <section className="onb-stage onb-done" aria-labelledby="onb-h">
              <span className="onb-badge-ok" aria-hidden="true"><Icons.check /></span>
              <h1 id="onb-h" className="onb-title">Tudo pronto</h1>
              <p className="onb-lead">
                {byPlatform("O Entrelinhas fica na barra de menus.", "O Entrelinhas fica na bandeja do sistema.")} Estes atalhos funcionam em qualquer app:
              </p>
              <dl className="onb-shortcuts">
                <div><dt>Ditar em qualquer lugar</dt><dd><span className="onb-verb">{hold ? "Segure" : "Aperte"}</span><Chord keys={triggerKeys(triggerLabel)} /></dd></div>
                {memoAvailable && (
                  <div><dt>Memo de voz</dt><dd><span className="onb-verb">{hold ? "Segure" : "Aperte"}</span><Chord keys={[...triggerKeys(triggerLabel), "Control"]} /></dd></div>
                )}
                <div><dt>Reuniões</dt><dd><span className="onb-auto">Entre numa chamada e o Entrelinhas se oferece para fazer a ata</span></dd></div>
              </dl>

              <p className="onb-lead onb-more-lead">Além do ditado, dentro do app:</p>
              <dl className="onb-shortcuts onb-more">
                <div><dt>Gravar uma reunião</dt><dd><span className="onb-auto">Botão Gravar, no topo da janela: transcrição e ata no final</span></dd></div>
                {snap?.localOnly ? (
                  <>
                  <div><dt>Legendas ao vivo</dt><dd><span className="onb-auto">Botão Ao vivo: legendas traduzidas durante a chamada</span></dd></div>
                  <div><dt>Modo 100% local</dt><dd><span className="onb-auto">Configurações › Privacidade: veja os modelos baixados ou desligue o modo</span></dd></div>
                  </>
                ) : (
                  <>
                    <div><dt>Legendas e interpretação</dt><dd><span className="onb-auto">Botão Ao vivo: legendas traduzidas durante a chamada</span></dd></div>
                    <div><dt>IA para as atas</dt><dd><span className="onb-auto">Configurações › IA: escolha quem escreve as atas e responde perguntas</span></dd></div>
                  </>
                )}
              </dl>

              {!snap?.localOnly && (snap?.detectedAgentClients.length ?? 0) > 0 && (
                <div className="set-card onb-agent">
                  <div className="set">
                    <div>
                      <b id="onb-agent-t">Deixar ferramentas de programação com IA usarem o Entrelinhas</b>
                      <small>MCP e API local para {snap?.detectedAgentClients.join(", ")}. Mude quando quiser nas Configurações.</small>
                    </div>
                    <Switch.Root
                      className="sw"
                      checked={agentAccess}
                      onCheckedChange={(v) => { agentTouched.current = true; setAgentAccess(v); }}
                      aria-labelledby="onb-agent-t"
                    >
                      <Switch.Thumb className="sw-th" />
                    </Switch.Root>
                  </div>
                </div>
              )}
            </section>
          )}
        </div>
      </main>

      <footer className="onb-foot">
        <div className="onb-foot-l">
          {back && (
            <button className="btn g" type="button" disabled={busy !== null && busy !== "refresh"} onClick={() => setStep(back)}>
              Voltar
            </button>
          )}
        </div>
        <div className="onb-foot-r">
          {/* The test dictation is a good idea, never a gate: it can always be left for later. */}
          {current === "practice" && !snap?.canContinuePractice && (
            <button className="btn g" type="button" disabled={busy === "skip"} onClick={skipPractice}
              data-tip="Você pode testar o ditado depois, de qualquer lugar">
              Pular por enquanto
            </button>
          )}
          {current === "welcome" && (
            <button className="btn p" type="button" disabled={!snap || busy !== null} onClick={getStarted}>
              Começar
            </button>
          )}
          {current === "permissions" && (
            <button className="btn p" type="button" disabled={!requiredGranted || busy !== null} onClick={() => setStep("local")}
              data-tip={requiredGranted ? undefined : windows ? "Conecte um microfone primeiro" : "Permita Microfone e Acessibilidade primeiro"}>
              Continuar
            </button>
          )}
          {current === "local" && (
            <LocalStepActions missing={Boolean(snap?.localOnly) && left.length > 0} disabled={!snap || busy !== null} onContinue={(download) => { void leaveLocal(download); }} />
          )}
          {current === "practice" && (
            <button className="btn p" type="button" disabled={!snap?.canContinuePractice || busy !== null} onClick={() => setStep("done")}
              data-tip={snap?.canContinuePractice ? undefined : "Dite uma vez para continuar"}>
              Continuar
            </button>
          )}
          {current === "done" && (
            <button className="btn p" type="button" disabled={busy !== null} onClick={finish}>
              {busy === "finish" ? "Abrindo o Entrelinhas…" : "Começar a usar o Entrelinhas"}
            </button>
          )}
        </div>
      </footer>
    </div>
  );
}

function PermissionRow({ icon, title, desc, hint, required, secondary, granted, action, busy, onAction, extra }: {
  icon: ReactNode; title: string; desc: string; hint: string | null; required?: boolean; secondary?: boolean;
  granted: boolean; action: string; busy: boolean; onAction: () => void; extra?: ReactNode;
}) {
  return (
    <div className="onb-perm" data-granted={granted || undefined} data-optional={!required || undefined}>
      <span className="onb-perm-ic" aria-hidden="true">{icon}</span>
      <div className="onb-perm-text">
        <b>{title}{required ? <Tag tone="req">Obrigatório</Tag> : <Tag tone="opt">Opcional</Tag>}</b>
        <small>{desc}</small>
        {!granted && hint && <small className="onb-perm-hint">{hint}</small>}
      </div>
      <div className="onb-perm-act">
        {granted ? (
          <Tag tone="ok"><Icons.check />Permitido</Tag>
        ) : (
          <>
            {extra}
            <button className={"btn sm " + (secondary ? "s" : "p")} type="button" disabled={busy} onClick={onAction}>{action}</button>
          </>
        )}
      </div>
    </div>
  );
}
