import { useEffect, useRef, useState } from "react";
import { Switch } from "@base-ui/react/switch";
import { call, onPush, type PasteDiagnosticReport } from "../../bridge";
import { Icons } from "../../components/Icons";
import { PresetSegmented, SettingsAdvanced, SettingsHead, SettingsRow, SettingsSection } from "../../components/SettingsLayout";
import { APP_THEMES, applyAppTheme, asAppTheme } from "../../theme";
import { updateStatusLine, useAppUpdate } from "../../components/AppUpdate";
import { byPlatform } from "../../platform";
import { Keys } from "../../components/Keys";
import type { SettingsPage, SettingsView } from "../../settingsNav";
import { LabsSection } from "../Labs";
import { MicCheck, PasteResult, SettingsError, ToggleRow, micStatusOk } from "./shared";
import { errorText, useFullSettings } from "./useFullSettings";

const MIC_CHECK_MS = 2500;

type ScopedNotice = { kind: "ok" | "err"; text: string } | null;

/** Settings › General. On the page: updates, startup, Dock, sounds, Help,
 *  Check my setup, and backups. Advanced holds beta builds, volume, sidebar
 *  shortcuts, the welcome guide, the diagnostic report and Labs. */
export function GeneralSettings({
  onBack,
  onOpenImport,
  onNavigate,
}: {
  onBack?: () => void;
  onOpenImport: () => void;
  onNavigate: (page: SettingsPage | SettingsView, anchor?: string | null) => void;
}) {
  const { s, error, setError, load, update } = useFullSettings();
  const [diagSent, setDiagSent] = useState(false);
  const diagTimer = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (diagTimer.current !== null) window.clearTimeout(diagTimer.current);
    };
  }, []);

  const exportDiagnostics = async () => {
    setError(null);
    try {
      // ok=false: the user closed the save dialog, so nothing was exported.
      if (!(await call("app.exportDiagnostics")).ok) return;
      setDiagSent(true);
      if (diagTimer.current !== null) window.clearTimeout(diagTimer.current);
      diagTimer.current = window.setTimeout(() => setDiagSent(false), 2000);
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <section className="col set-page">
      <SettingsHead title="Geral" sub="Inicialização, aparência, sons e backups." onBack={onBack} />
      <SettingsError error={error} onRetry={() => void load()} />

      <div className="set-body">
        <SettingsSection id="sec-app" title="App" description="Como o Entrelinhas abre e soa.">
          <ToggleRow s={s} k="launchAtLogin" update={update} title="Abrir ao entrar no sistema" description="Pronto assim que você apertar a tecla de ativação." />
          <ToggleRow
            s={s}
            k="showInDock"
            update={update}
            title={byPlatform("Mostrar no Dock", "Mostrar na barra de tarefas")}
            description={byPlatform("Desligue para o Entrelinhas ficar só na barra de menus.", "Desligue para o Entrelinhas ficar só na bandeja do sistema.")}
          />
          <ToggleRow s={s} k="soundsEnabled" update={update} title="Sons de aviso" description="Um toque discreto quando a gravação começa e para." />
        </SettingsSection>

        <SettingsSection id="sec-appearance" title="Aparência" description="As cores da janela. O indicador e as legendas ficam sempre em vidro escuro.">
          <SettingsRow title="Tema" description="Sistema acompanha o tema claro ou escuro do Windows.">
            <PresetSegmented
              label="Tema"
              value={s ? asAppTheme(s.appTheme) : null}
              options={APP_THEMES}
              disabled={!s}
              onChange={(next) => { applyAppTheme(next); void update({ appTheme: next }); }}
            />
          </SettingsRow>
        </SettingsSection>

        <UpdatesSection s={s} update={update} />

        <CheckMySetup onError={(m) => setError(m)} />

        <AppShortcuts onOpenDictation={() => onNavigate("dictation")} />

        <BackupCard onOpenImport={onOpenImport} />

        <SettingsAdvanced>
          {s?.soundsEnabled && <SettingsSection id="sec-sound-volume" title="Volume dos sons">
            <SettingsRow title="Volume dos sons" description="Volume dos toques de início e fim.">
              <div className="set-slider-wrap">
                <input
                  className="set-slider"
                  type="range"
                  min={0}
                  max={1}
                  step={0.05}
                  aria-label="Volume dos sons"
                  disabled={!s}
                  value={s?.soundsVolume ?? 0.5}
                  onChange={(e) => void update({ soundsVolume: Number(e.target.value) })}
                />
                <span className="set-slider-val">{Math.round((s?.soundsVolume ?? 0.5) * 100)}%</span>
              </div>
            </SettingsRow>
          </SettingsSection>}

          <SettingsSection id="sec-sidebar" title="Atalhos da barra lateral" description="Quais atalhos aparecem na barra lateral. Início sempre aparece.">
            {(
              [
                ["dictation", "Ditados", "Seus ditados recentes, num relance."],
                ["command", "Comandos", "Comandos de voz enviados para ferramentas de programação com IA."],
                ["meeting", "Reuniões", "Chamadas gravadas e eventos da agenda."],
                ["memo", "Memos", "Memos de voz curtos, gravados sem as mãos."],
              ] as const
            ).map(([key, label, hint]) => {
              const hiddenList = s?.sidebarHiddenShortcuts ?? [];
              const visible = !hiddenList.includes(key);
              return (
                <SettingsRow key={key} title={label} description={hint}>
                  <Switch.Root
                    className="sw"
                    aria-label={label}
                    checked={visible}
                    disabled={!s}
                    onCheckedChange={(checked) => {
                      void update({ sidebarHiddenShortcuts: checked ? hiddenList.filter((x) => x !== key) : [...new Set([...hiddenList, key])] });
                    }}
                  >
                    <Switch.Thumb className="sw-th" />
                  </Switch.Root>
                </SettingsRow>
              );
            })}
          </SettingsSection>

          <SettingsSection id="sec-welcome-guide" title="Guia de boas-vindas">
            <SettingsRow title="Rever o guia de boas-vindas" description="Permissões, configuração da tecla de ativação e um teste de voz.">
              <button className="btn s sm" type="button" onClick={() => void call("onboarding.reopen", { step: "welcome" })}>Rever…</button>
            </SettingsRow>
          </SettingsSection>

          <SettingsSection id="sec-diagnostic-report" title="Relatório de diagnóstico" description="Só se o suporte pedir.">
            <SettingsRow title="Exportar relatório de diagnóstico" description="Um arquivo de texto para anexar a um pedido de suporte. Você escolhe onde salvar; nada é enviado.">
              <button className="btn s sm" type="button" onClick={() => void exportDiagnostics()}>
                {diagSent ? <><Icons.check />Exportado</> : "Exportar…"}
              </button>
            </SettingsRow>
            <div className="diag-cols">
              <div>
                <small className="diag-h">Incluído</small>
                <ul className="diag-list">
                  <li>Registros do app dos últimos 30 minutos</li>
                  <li>{byPlatform("Versão do app, do macOS e modelo do Mac", "Versão do app, do Windows e modelo do computador")}</li>
                  <li>Modelo de fala e permissões</li>
                </ul>
              </div>
              <div>
                <small className="diag-h">Fica de fora</small>
                <ul className="diag-list">
                  <li>Suas palavras e transcrições</li>
                  <li>Comandos falados e prompts</li>
                  <li>Nomes de microfones, links e caminhos de arquivos</li>
                </ul>
              </div>
            </div>
          </SettingsSection>

          <LabsSection s={s} onUpdate={update} onNavigate={onNavigate} />
        </SettingsAdvanced>
      </div>
    </section>
  );
}

/** The window's own keyboard shortcuts. The dictation keys work in any app and are set on Ditado. */
const APP_SHORTCUTS: readonly { label: string; mac: string[]; win: string[]; also?: string }[] = [
  { label: "Menu de comandos: ir a qualquer lugar ou buscar", mac: ["⌘", "K"], win: ["Ctrl", "K"] },
  { label: "Abrir as Configurações", mac: ["⌘", ","], win: ["Ctrl", ","] },
  { label: "Mostrar ou ocultar a barra lateral", mac: ["⌘", "\\"], win: ["Ctrl", "\\"] },
  { label: "Novo projeto", mac: ["⌘", "⇧", "N"], win: ["Ctrl", "Shift", "N"] },
  { label: "Voltar das Configurações para o Início", mac: ["Esc"], win: ["Esc"] },
];

function AppShortcuts({ onOpenDictation }: { onOpenDictation: () => void }) {
  return (
    <SettingsSection id="sec-app-shortcuts" title="Atalhos de teclado" description="Valem com a janela do Entrelinhas em foco.">
      {APP_SHORTCUTS.map((sc) => (
        <SettingsRow key={sc.label} title={sc.label}>
          <Keys size="inline" keys={byPlatform(sc.mac, sc.win)} />
        </SettingsRow>
      ))}
      <SettingsRow title="Teclas de ditado, memo e comando de voz" description="Funcionam em qualquer app, mesmo com a janela fechada.">
        <button className="btn s sm" type="button" onClick={onOpenDictation}>Ver em Ditado</button>
      </SettingsRow>
    </SettingsSection>
  );
}

/** This version, whether a newer one exists, and the switch for the daily look. */
function UpdatesSection({ s, update }: Pick<ReturnType<typeof useFullSettings>, "s" | "update">) {
  const { state, check, open } = useAppUpdate();
  const version = state?.displayVersion ?? "";
  return (
    <SettingsSection id="sec-updates" title="Atualizações" description="O Entrelinhas não se atualiza sozinho: ele avisa e abre a página para você baixar.">
      <SettingsRow title={version ? `Versão ${version}` : "Versão"} description={updateStatusLine(state)}>
        {state?.available
          ? <button className="btn primary sm" type="button" onClick={open}>Baixar a {state.version}</button>
          : <button className="btn s sm" type="button" disabled={state?.checking} onClick={check}>Procurar agora</button>}
      </SettingsRow>
      <ToggleRow
        s={s}
        k="checkUpdates"
        update={update}
        title="Avisar quando houver versão nova"
        description="Uma consulta por dia ao GitHub, sem enviar nenhum dado seu."
      />
    </SettingsSection>
  );
}

/** One button that checks the microphone and auto-paste together. */
function CheckMySetup({ onError }: { onError: (message: string) => void }) {
  const [phase, setPhase] = useState<"idle" | "mic" | "paste" | "done">("idle");
  const [level, setLevel] = useState<{ level: number; status: string } | null>(null);
  const [mic, setMic] = useState<{ level: number; status: string } | null>(null);
  const [paste, setPaste] = useState<PasteDiagnosticReport | null>(null);
  const peak = useRef<{ level: number; status: string } | null>(null);
  const micOpen = useRef(false);
  const timer = useRef<number | null>(null);
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    const off = onPush((e) => {
      if (e.name !== "mic.testLevel" || !micOpen.current) return;
      setLevel(e.payload);
      const best = peak.current;
      // Keep the loudest reading, and any reading that says the mic works.
      if (!best || e.payload.level > best.level || (micStatusOk(e.payload.status) && !micStatusOk(best.status))) peak.current = e.payload;
    });
    return () => {
      alive.current = false;
      off();
      if (timer.current !== null) window.clearTimeout(timer.current);
      // Leaving the page never leaves the microphone open.
      if (micOpen.current) call("mic.testStop").catch(() => undefined);
      micOpen.current = false;
    };
  }, []);

  const runPaste = async () => {
    setPhase("paste");
    try {
      const report = await call("diagnostics.pasteTest", {});
      if (alive.current) setPaste(report);
    } catch (e) {
      if (alive.current) onError(errorText(e));
    } finally {
      if (alive.current) setPhase("done");
    }
  };

  const run = async () => {
    setMic(null);
    setPaste(null);
    setLevel(null);
    peak.current = null;
    setPhase("mic");
    try {
      micOpen.current = true;
      await call("mic.testStart");
    } catch (e) {
      micOpen.current = false;
      if (alive.current) setMic({ level: 0, status: "unavailable" });
      onError(errorText(e));
      await runPaste();
      return;
    }
    timer.current = window.setTimeout(() => {
      timer.current = null;
      micOpen.current = false;
      call("mic.testStop").catch(() => undefined);
      if (!alive.current) return;
      setMic(peak.current ?? { level: 0, status: "noSignal" });
      void runPaste();
    }, MIC_CHECK_MS);
  };

  const busy = phase === "mic" || phase === "paste";
  return (
    <SettingsSection id="sec-check-my-setup" title="Verificar minha configuração" description="Testa o microfone e depois a colagem automática, em poucos segundos.">
      <SettingsRow
        title={phase === "mic" ? "Ouvindo… diga algumas palavras" : phase === "paste" ? "Testando a colagem automática…" : "Microfone e colagem automática"}
        description="Fale normalmente enquanto ele ouve. Depois, ele cola um teste no app que você estava usando."
      >
        <button type="button" className="btn s sm" disabled={busy} onClick={() => void run()}>
          {busy ? "Verificando…" : phase === "done" ? "Verificar de novo" : "Verificar"}
        </button>
      </SettingsRow>
      {(phase === "mic" || mic || paste) && (
        <div className="sl-inline">
          {phase === "mic" ? <MicCheck level={level?.level ?? 0} status={level?.status} /> : mic && <MicCheck level={mic.level} status={mic.status} />}
          {paste && <PasteResult report={paste} />}
        </div>
      )}
    </SettingsSection>
  );
}

/** Back up settings and the dictionary to a file, or bring history in from other apps. */
function BackupCard({ onOpenImport }: { onOpenImport: () => void }) {
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<ScopedNotice>(null);

  const runBackupAction = async (key: string, fn: () => Promise<void>) => {
    setBusy(key);
    setNotice(null);
    try {
      await fn();
    } catch (e) {
      setNotice({ kind: "err", text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(null);
    }
  };

  return (
    <SettingsSection id="sec-backup-import" title="Backup e importação" description="Leve tudo para um computador novo ou traga seu histórico de outros apps. Totalmente offline.">
      <SettingsRow title="Backup das configurações e do dicionário" description="Um arquivo .entrelinhasbackup que você pode restaurar em qualquer lugar.">
        <span className="set-actions">
          <button
            className="btn s sm"
            type="button"
            disabled={busy !== null}
            onClick={() =>
              void runBackupAction("export", async () => {
                const res = await call("backup.exportLocal");
                if (!res.cancelled && res.ok) setNotice({ kind: "ok", text: res.message ?? "Backup exportado." });
              })
            }
          >
            {busy === "export" ? "Exportando…" : "Fazer backup…"}
          </button>
          <button
            className="btn g sm"
            type="button"
            disabled={busy !== null}
            onClick={() =>
              void runBackupAction("import", async () => {
                const res = await call("backup.importLocal");
                if (!res.cancelled && res.ok) setNotice({ kind: "ok", text: res.message ?? "Backup restaurado." });
              })
            }
          >
            {busy === "import" ? "Restaurando…" : "Restaurar…"}
          </button>
        </span>
      </SettingsRow>
      <SettingsRow title="Importar de outros apps" description="Histórico de ditados e reuniões de outros apps.">
        <button className="btn s sm" type="button" onClick={onOpenImport}>
          <Icons.download />
          Importar…
        </button>
      </SettingsRow>
      {notice && (
        <div className="sl-inline">
          {notice.kind === "err" ? <div className="scr-err" role="alert">{notice.text}</div> : <small role="status">{notice.text}</small>}
        </div>
      )}
    </SettingsSection>
  );
}

