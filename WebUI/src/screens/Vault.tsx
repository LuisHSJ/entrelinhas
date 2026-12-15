import { useCallback, useEffect, useState } from "react";
import { call, onPush, type VaultInfo } from "../bridge";
import { Icons } from "../components/Icons";
import { VaultWelcome } from "../components/Welcome";
import { revealLabel, thisDevice } from "../platform";
import "../screens.css";

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");

function PlugGlyph() {
  return (
    <svg className="ico" viewBox="0 0 16 16" width={15} height={15} fill="none" stroke="currentColor"
      strokeWidth={1.4} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M6 2.5v3M10 2.5v3M4.5 5.5h7v2a3.5 3.5 0 0 1-7 0v-2ZM8 11v2.5" />
    </svg>
  );
}

export function VaultScreen({
  onOpenImport,
  onOpenMcp,
  onOpenSettings,
  onOpenPrivacy,
}: {
  onOpenImport: () => void;
  onOpenMcp: () => void;
  onOpenSettings: () => void;
  onOpenPrivacy?: () => void;
}) {
  const [info, setInfo] = useState<VaultInfo | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    return call("vault.info")
      .then((res) => {
        setInfo(res);
        setError(null);
      })
      .catch((e) => setError(errorText(e)));
  }, []);

  useEffect(() => {
    load();
    return onPush((e) => {
      if (e.name === "feed.changed") {
        load();
      } else if (e.name === "mcp.changed") {
        if (e.payload) {
          const mcp = e.payload;
          setInfo((prev) => (prev ? { ...prev, mcpEnabled: mcp.enabled, mcpActive: mcp.active } : prev));
        } else {
          load();
        }
      }
    });
  }, [load]);

  const reveal = async () => {
    setError(null);
    try {
      await call("vault.reveal");
    } catch (e) {
      setError(errorText(e));
    }
  };

  const revealArchive = async () => {
    setError(null);
    try {
      await call("vault.revealArchive");
    } catch (e) {
      setError(errorText(e));
    }
  };

  const retentionText = !info
    ? "—"
    : info.historyRetentionDays <= 0
      ? "Para sempre"
      : `${info.historyRetentionDays} ${info.historyRetentionDays === 1 ? "dia" : "dias"}`;

  const mcpLabel = !info ? "Verificando…" : info.mcpActive ? "Ativo" : info.mcpEnabled ? "Ligado" : "Desligado";

  return (
    <section className="col">
      <div className="scr-head">
        <div className="scr-head-main">
          <h1>Acervo</h1>
          <p className="scr-sub">
            Seus ditados, reuniões e memos de voz ficam guardados localmente no {thisDevice()}.
          </p>
        </div>
      </div>

      {error && (
        <div className="scr-err" role="alert">
          <span>{error}</span>
          <button className="btn g sm" type="button" onClick={load}>Tentar de novo</button>
        </div>
      )}

      <VaultWelcome onReveal={reveal} />

      <div className="vault-grid">
        <div className="vault-stat">
          <div className="vault-stat-top">
            <span className="eyebrow">Ditados</span>
            <Icons.dictation />
          </div>
          <span className="vault-stat-num">{info ? info.dictationCount.toLocaleString("pt-BR") : "—"}</span>
        </div>

        <div className="vault-stat">
          <div className="vault-stat-top">
            <span className="eyebrow">Reuniões</span>
            <Icons.meeting />
          </div>
          <span className="vault-stat-num">{info ? info.meetingCount.toLocaleString("pt-BR") : "—"}</span>
        </div>

        <div className="vault-stat">
          <div className="vault-stat-top">
            <span className="eyebrow">Memos</span>
            <Icons.memo />
          </div>
          <span className="vault-stat-num">{info ? info.memoCount.toLocaleString("pt-BR") : "—"}</span>
        </div>
      </div>

      <div className="vault-stack">
        <div className="set-card">
          <span className="eyebrow">Local do acervo</span>
          <div className="vault-path-row">
            <span className="vault-path">{info?.workspacePath ?? "Carregando…"}</span>
            <button className="btn s sm" type="button" disabled={!info} onClick={reveal}>
              <Icons.folder />
              {revealLabel()}
            </button>
          </div>

          <div className="vault-meta">
            <div className="vault-meta-cell">
              <small>Retenção do histórico</small>
              <b>{retentionText}</b>
            </div>
            <div className="vault-meta-cell">
              <small>Apps de IA</small>
              <span className={"set-badge" + (info?.mcpActive ? " on" : "")}>
                <span className="set-dot" aria-hidden="true" />
                {mcpLabel}
              </span>
            </div>
          </div>
        </div>

        <div className="set-card">
          <span className="eyebrow">Ações rápidas</span>
          <div className="vault-actions">
            <button type="button" className="vault-action" onClick={onOpenImport}>
              <span className="vault-action-ico"><Icons.download /></span>
              <span className="vault-action-w">
                <b>Importar de…</b>
                <small>Traga o histórico de outros apps</small>
              </span>
              <span className="vault-action-chev"><Icons.chev /></span>
            </button>

            <button type="button" className="vault-action" onClick={onOpenMcp}>
              <span className="vault-action-ico"><PlugGlyph /></span>
              <span className="vault-action-w">
                <b>Conectar apps de IA</b>
                <small>Claude Code, Codex, Cursor, Windsurf</small>
              </span>
              <span className="vault-action-chev"><Icons.chev /></span>
            </button>

            <button type="button" className="vault-action" onClick={onOpenSettings}>
              <span className="vault-action-ico"><Icons.gear /></span>
              <span className="vault-action-w">
                <b>Abrir Configurações</b>
                <small>Atalhos, áudio, memos e reuniões</small>
              </span>
              <span className="vault-action-chev"><Icons.chev /></span>
            </button>

            <button type="button" className="vault-action" onClick={revealArchive}>
              <span className="vault-action-ico"><Icons.folder /></span>
              <span className="vault-action-w">
                <b>Abrir pasta de transcrições</b>
                <small>Veja as transcrições salvas em Markdown no disco</small>
              </span>
              <span className="vault-action-chev"><Icons.chev /></span>
            </button>

            <button type="button" className="vault-action" onClick={onOpenPrivacy ?? onOpenSettings}>
              <span className="vault-action-ico"><Icons.shield /></span>
              <span className="vault-action-w">
                <b>Privacidade e API local</b>
                <small>Retenção ({retentionText}), apps excluídos, servidor local</small>
              </span>
              <span className="vault-action-chev"><Icons.chev /></span>
            </button>
          </div>
        </div>
      </div>
    </section>
  );
}
