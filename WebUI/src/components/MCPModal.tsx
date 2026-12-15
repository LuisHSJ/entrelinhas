import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Dialog } from "@base-ui/react/dialog";
import { Switch } from "@base-ui/react/switch";
import { Tabs } from "@base-ui/react/tabs";
import { call, onPush, type ClientLaunchResult, type MCPCheck, type MCPClientState, type MCPStatus } from "../bridge";
import { AppLogo } from "./AppLogo";
import { Icons } from "./Icons";
import { BotLogo, botPng } from "./BrandLogos";
import "../screens.css";
import "./mcp-extra.css";

const KNOWN_CLIENTS = ["Claude Code", "Claude Desktop", "Codex", "Cursor", "Windsurf"];

/** Problems first, then working, then the ones you add by hand. */
const ORDER: Record<MCPClientState, number> = { serverFailed: 0, wrongPath: 1, notRegistered: 2, ok: 3, disabled: 4, manual: 5, notInstalled: 6 };

/** Claude Code and Claude Desktop lead the list; everyone else keeps their order. */
const PINNED: Record<string, number> = { "claude-code": 0, "Claude Code": 0, "claude-desktop": 1, "Claude Desktop": 1 };
const pinRank = (r: { id: string; name: string }) => PINNED[r.id] ?? PINNED[r.name] ?? 2;

/** Ids with a glyph in BrandLogos but no bundled PNG. */
const GLYPH_ONLY = new Set(["grok"]);

type LaunchNote = { id: string; ok: boolean; text: string };

function launchText(r: ClientLaunchResult): string {
  if (r.message?.trim()) return r.message.trim();
  if (!r.opened) return `Não foi possível abrir ${r.clientName}`;
  return r.copiedToClipboard ? `${r.clientName} aberto · prompt copiado` : `${r.clientName} aberto`;
}

/** Apps without their own Mac app borrow their maker's logo. */
const LOGO_ALIAS: Record<string, string> = {
  "Claude Code": "Claude", "ChatGPT": "Codex", "VS Code": "Visual Studio Code",
};
const logoName = (name: string) => LOGO_ALIAS[name] ?? name;

type ClientRow = { id: string; name: string; bundleId?: string; installed: boolean; auto: boolean; configPath?: string | null; manualHint?: string | null; supportsDeepLink?: boolean; i: number };

const checkedLabel = (iso: string) => new Date(iso).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

type SnippetTab = "json" | "claude" | "codex";

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");

function useCopiedState() {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    };
  }, []);

  const copy = useCallback(async (key: string, text: string) => {
    if (!text) return;
    try {
      const res = await call("clipboard.write", { text });
      if (!res?.ok) return;
      setCopiedKey(key);
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(() => {
        setCopiedKey((curr) => (curr === key ? null : curr));
      }, 1800);
    } catch {
      // ignore clipboard write failure
    }
  }, []);

  return { copiedKey, copy };
}

export function MCPSetupContent({ active = true, title }: { active?: boolean; title?: ReactNode }) {
  const [status, setStatus] = useState<MCPStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<SnippetTab>("json");
  const { copiedKey, copy } = useCopiedState();
  const [check, setCheck] = useState<MCPCheck | null>(null);
  const [checking, setChecking] = useState(false);

  // Refresh = re-register every installed client, then start the server the
  // way a client would and ask for its tools, so "Working" means working.
  const runCheck = useCallback(async () => {
    setChecking(true);
    try {
      setCheck(await call("mcp.check"));
      setStatus(await call("mcp.status"));
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setChecking(false);
    }
  }, []);

  // "Set up" on one row touches only that app's config.
  const setUpOne = useCallback(async (id: string) => {
    setChecking(true);
    try {
      setCheck(await call("mcp.register", { id }));
      setStatus(await call("mcp.status"));
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setChecking(false);
    }
  }, []);

  const load = useCallback(() => {
    return call("mcp.status")
      .then((s) => {
        setStatus(s);
        setError(null);
      })
      .catch((e) => setError(errorText(e)));
  }, []);

  // Check once each time the setup opens.
  useEffect(() => { if (active) void runCheck(); }, [active, runCheck]);

  useEffect(() => {
    if (!active) return;
    load();
    return onPush((e) => {
      if (e.name === "mcp.changed") {
        if (e.payload) setStatus(e.payload);
        else load();
      }
    });
  }, [active, load]);

  const toggleEnabled = async (enabled: boolean) => {
    setBusy(true);
    setError(null);
    setStatus((prev) => (prev ? { ...prev, enabled } : prev));
    try {
      const next = await call("mcp.setEnabled", { enabled });
      setStatus(next);
      // Registration finishes in the background; check once it has.
      setTimeout(() => void runCheck(), 600);
    } catch (e) {
      setError(errorText(e));
      load();
    } finally {
      setBusy(false);
    }
  };

  const registered = new Set(status?.registeredClients ?? []);
  const installedNames = status?.installedClients ? new Set(status.installedClients) : null;
  const latest = check ?? status?.lastCheck ?? null;
  const checks = new Map((latest?.clients ?? []).map((c) => [c.name, c]));
  const rows: ClientRow[] = status?.clients?.length
    ? status.clients.map((c, i) => ({ id: c.id, name: c.name, bundleId: c.bundleIds[0], installed: c.installed, auto: c.auto, configPath: c.configPath, manualHint: c.manualHint, supportsDeepLink: c.supportsDeepLink, i }))
    : (status?.knownClients?.length ? status.knownClients : KNOWN_CLIENTS).map((name, i) => ({ id: name, name, installed: installedNames ? installedNames.has(name) : true, auto: true, i }));
  const stateOf = (r: ClientRow): MCPClientState => {
    const c = checks.get(r.name);
    if (c) return c.state;
    if (!r.installed) return "notInstalled";
    if (!r.auto) return "manual";
    return registered.has(r.name) ? "ok" : "notRegistered";
  };
  const withState = rows.map((r) => ({ ...r, state: stateOf(r) }));
  const onMac = withState.filter((r) => r.state !== "notInstalled").sort((a, b) => pinRank(a) - pinRank(b) || ORDER[a.state] - ORDER[b.state] || a.i - b.i);
  const elsewhere = withState.filter((r) => r.state === "notInstalled");
  const [showAll, setShowAll] = useState(false);
  const [howFor, setHowFor] = useState<string | null>(null);
  const [launching, setLaunching] = useState<string | null>(null);
  const [note, setNote] = useState<LaunchNote | null>(null);
  const noteTimer = useRef<number | null>(null);
  useEffect(() => () => { if (noteTimer.current !== null) window.clearTimeout(noteTimer.current); }, []);

  // Open / chat: deep link, app or CLI, whichever Swift can reach.
  const openClient = async (r: ClientRow) => {
    setLaunching(r.id);
    let next: LaunchNote;
    try {
      const res = await call("mcp.openClient", { id: r.id });
      next = { id: r.id, ok: res.opened, text: launchText(res) };
    } catch (e) {
      next = { id: r.id, ok: false, text: errorText(e) };
    } finally {
      setLaunching(null);
    }
    setNote(next);
    if (noteTimer.current !== null) window.clearTimeout(noteTimer.current);
    noteTimer.current = window.setTimeout(() => setNote((n) => (n === next ? null : n)), 2500);
  };


  const snippets: { id: SnippetTab; label: string; hint: string; code: string }[] = [
    {
      id: "json",
      label: "MCP JSON",
      hint: "Configuração do Claude Desktop, Cursor ou Windsurf",
      code: status?.configJson ?? "",
    },
    {
      id: "claude",
      label: "Claude Code CLI",
      hint: "Execute uma vez no terminal",
      code: status?.claudeCliCommand ?? "",
    },
    {
      id: "codex",
      label: "Codex TOML",
      hint: "Adicione em ~/.codex/config.toml",
      code: status?.codexToml ?? "",
    },
  ];

  const off = status ? !status.enabled : false;
  const command = status?.command ?? status?.scriptPath ?? null;
  const fix = onMac.filter((r) => ["notRegistered", "wrongPath"].includes(r.state)).length;
  const refreshTip = checking ? "Verificando…" : latest ? `Verificado às ${checkedLabel(latest.checkedAt)}` : "Verificar conexões";

  const row = (r: (typeof withState)[number], faded = false) => {
    const c = checks.get(r.name);
    const pending = checking && !c && r.auto && !faded;
    const open = howFor === r.id;
    const isRex = r.id === "rex";
    const canOpen = !faded && r.state !== "serverFailed";
    const rowNote = note?.id === r.id ? note : null;
    return (
      <li key={r.id} className={"mcp-row s-" + r.state + (faded ? " faded" : "") + (open ? " open" : "")}>
        <ClientLogo id={r.id} name={r.name} bundleId={r.bundleId} />
        <span className="mcp-row-name">
          {r.name}
          {rowNote && <small className={"mcp-launch-note" + (rowNote.ok ? "" : " bad")} role="status">{rowNote.text}</small>}
        </span>
        <span className="mcp-row-end">
          {canOpen && (
            <button
              className="mcp-row-btn mcp-open"
              type="button"
              onClick={() => void openClient(r)}
              disabled={launching !== null}
              aria-label={`Abrir ${r.name}`}
              title={r.supportsDeepLink ? `Abrir uma conversa em ${r.name}` : `Abrir ${r.name}`}
            >
              <Icons.chat />{launching === r.id ? "Abrindo…" : r.supportsDeepLink ? "Conversar" : "Abrir"}
            </button>
          )}
          {off ? null
            : isRex ? <button className="mcp-row-btn" type="button" aria-expanded={open} onClick={() => setHowFor(open ? null : r.id)}>Como</button>
            : faded ? null
            : pending ? <span className="mcp-row-note">…</span>
            : r.state === "ok" ? <span className="mcp-row-ok" title="Pronto: configurado, e o Entrelinhas responde"><Icons.check /></span>
            : r.state === "manual" ? <button className="mcp-row-btn" type="button" aria-expanded={open} onClick={() => setHowFor(open ? null : r.id)}>Como</button>
            : r.state === "notRegistered" || r.state === "wrongPath" ? <button className="mcp-row-btn" type="button" title={c?.detail} onClick={() => void setUpOne(r.id)} disabled={checking || off}>Configurar</button>
            : r.state === "serverFailed" ? <span className="mcp-row-note bad" title={c?.detail}>Sem resposta</span>
            : r.state === "disabled" ? <span className="mcp-row-note" title={c?.detail}>Desligado</span>
            : null}
        </span>
        {open && isRex && (
          <div className="mcp-row-how">
            <RexHow command={command} copiedKey={copiedKey} copy={copy} />
          </div>
        )}
        {open && !isRex && (
          <div className="mcp-row-how">
            <p>{c?.state === "manual" && r.auto ? c.detail : r.manualHint ?? "Adicione um servidor MCP local (stdio) nas configurações do app com este comando."}</p>
            <button className="btn s sm" type="button" onClick={() => copy(`how:${r.id}`, command ?? "")} disabled={!command}>
              {copiedKey === `how:${r.id}` ? <><Icons.check />Copiado</> : <><Icons.copy />Copiar comando</>}
            </button>
          </div>
        )}
      </li>
    );
  };

  return (
    <div className="mcp-block">
      <div className="mcp-bar">
        {title ?? <span className="mcp-bar-l">Permitir que apps de IA busquem no Entrelinhas</span>}
        <span className="mcp-bar-r">
          <button className="mcp-icon-btn" type="button" onClick={() => void runCheck()} disabled={checking || !status || off} aria-label={`Atualizar. ${refreshTip}`} data-tip={refreshTip}>
            <span className={"mcp-refresh-ic" + (checking ? " spin" : "")}><RefreshGlyph /></span>
          </button>
          <Switch.Root className="sw" checked={!!status?.enabled} disabled={!status || busy} onCheckedChange={toggleEnabled} aria-label="Permitir que apps de IA busquem no Entrelinhas">
            <Switch.Thumb className="sw-th" />
          </Switch.Root>
        </span>
      </div>

      {error && (
        <div className="scr-err" role="alert">
          <span>{error}</span>
          <button className="btn g sm" type="button" onClick={load}>Tentar de novo</button>
        </div>
      )}
      {!off && latest && !latest.serverOK && (
        <p className="mcp-alert" role="alert"><span className="mcp-light bad" aria-hidden="true" />{latest.serverDetail}</p>
      )}
      {!off && fix > 1 && (
        <p className="mcp-alert"><span className="mcp-light warn" aria-hidden="true" />{fix} apps ainda não estão configurados.
          <button className="mcp-link" type="button" onClick={() => void runCheck()} disabled={checking}>Configurar todos</button></p>
      )}

      {off && <p className="mcp-empty">Desligado. Ligue e o Entrelinhas se adiciona a estes apps.</p>}
      {onMac.length === 0 ? (
        <p className="mcp-empty">Ainda não há apps de IA neste computador.</p>
      ) : (
        <ul className="mcp-list" aria-busy={checking}>{onMac.map((r) => row(r))}</ul>
      )}

      {elsewhere.length > 0 && (
        <div className="mcp-more">
          <button className="mcp-link" type="button" aria-expanded={showAll} onClick={() => setShowAll((v) => !v)}>
            {showAll ? "Ocultar outros apps" : `Mais ${elsewhere.length} apps compatíveis com o Entrelinhas`}
          </button>
          {showAll && <ul className="mcp-list">{elsewhere.map((r) => row(r, true))}</ul>}
        </div>
      )}

      <details className="mcp-manual">
        <summary className="mcp-link">Configuração manual</summary>
        <div className="mcp-manual-body">
          <div className="mcp-path">
            <span title={command ?? undefined}>{command ?? "Ative para instalar o comando"}</span>
            {command && (
              <button className="btn g sm mcp-copy" type="button" onClick={() => copy("path", command)}>
                {copiedKey === "path" ? <><Icons.check />Copiado</> : <><Icons.copy />Copiar</>}
              </button>
            )}
          </div>
          <Tabs.Root value={tab} onValueChange={(v) => setTab(v as SnippetTab)}>
            <Tabs.List className="tabs mcp-tabs">
              {snippets.map((sn) => <Tabs.Tab key={sn.id} className="tab" value={sn.id}>{sn.label}</Tabs.Tab>)}
              <Tabs.Indicator className="tab-ind" />
            </Tabs.List>
            {snippets.map((sn) => (
              <Tabs.Panel key={sn.id} value={sn.id} className="mcp-tab-panel">
                <div className="mcp-code-head">
                  <span className="mcp-code-hint">{sn.hint}</span>
                  <button className="btn s sm mcp-copy" type="button" disabled={!sn.code} onClick={() => copy(sn.id, sn.code)}>
                    {copiedKey === sn.id ? <><Icons.check />Copiado</> : <><Icons.copy />Copiar</>}
                  </button>
                </div>
                <pre className="mcp-pre" tabIndex={0} role="region" aria-label={`Configuração ${sn.label}`}><code>{sn.code || "Carregando…"}</code></pre>
              </Tabs.Panel>
            ))}
          </Tabs.Root>
        </div>
      </details>
    </div>
  );
}

/**
 * Rex (superlogical.com/rex) is a terminal that runs agents in its panes; it has no
 * MCP settings of its own. Entrelinhas reaches it through the agent in the pane, so the
 * setup is that agent's own command, at user scope so it works in every folder.
 */
type RexAgent = "claude" | "codex";
function RexHow({ command, copiedKey, copy }: { command: string | null; copiedKey: string | null; copy: (key: string, text: string) => void }) {
  const [agent, setAgent] = useState<RexAgent>("claude");
  const cmd = !command ? "" : agent === "claude" ? `claude mcp add -s user entrelinhas -- ${command}` : `codex mcp add entrelinhas -- ${command}`;
  const key = `rex:${agent}`;
  return (
    <>
      <p>Os agentes no Rex usam a própria configuração. Execute isto uma vez em qualquer painel do Rex.</p>
      <div className="set-seg" role="group" aria-label="Agente no Rex">
        <button type="button" className="set-seg-btn" aria-pressed={agent === "claude"} onClick={() => setAgent("claude")}>Claude Code</button>
        <button type="button" className="set-seg-btn" aria-pressed={agent === "codex"} onClick={() => setAgent("codex")}>Codex</button>
      </div>
      <div className="mcp-rex-cmd mcp-rex-inline">
        <code>{cmd || "Ative para instalar o comando"}</code>
        <button className="btn g sm mcp-copy" type="button" disabled={!cmd} onClick={() => copy(key, cmd)}>
          {copiedKey === key ? <><Icons.check />Copiado</> : <><Icons.copy />Copiar</>}
        </button>
      </div>
    </>
  );
}

/** The app's official icon, bundled; brand glyph as a fallback. */
const MONO = new Set(["codex", "cline", "zed", "pi", "kilo-code", "continue", "anythingllm", "void", "goose"]);
function ClientLogo({ id, name, bundleId }: { id: string; name: string; bundleId?: string }) {
  const src = botPng(id);
  return (
    <span className={"mcp-logo" + (MONO.has(id) || GLYPH_ONLY.has(id) ? " mono" : "")} aria-hidden="true">
      {src ? <img src={src} width={24} height={24} alt="" draggable={false} />
        : GLYPH_ONLY.has(id) ? <BotLogo id={id} name={name} size={20} />
        : <AppLogo source={{ bundleId, appName: logoName(name) }} size={24} />}
    </span>
  );
}

function RefreshGlyph() {
  return (
    <svg className="ico" viewBox="0 0 16 16" width={13} height={13} fill="none" stroke="currentColor"
      strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M13 8a5 5 0 1 1-1.5-3.55M13 2.5v3h-3" />
    </svg>
  );
}

export function MCPModal({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const popupRef = useRef<HTMLDivElement>(null);

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup
          className="mcp-dlg"
          ref={popupRef}
          initialFocus={(type) => (type === "keyboard" ? true : popupRef.current)}
        >
          <div className="mcp-head">
            <div>
              <Dialog.Title className="h2 sm">Conectar apps de IA (MCP)</Dialog.Title>
              <Dialog.Description className="mcp-sub">
                Permita que apps de IA busquem no seu acervo do Entrelinhas por uma conexão local. Tudo o que um app lê pode ser enviado aos servidores de IA dele.
              </Dialog.Description>
            </div>
            <Dialog.Close className="btn g sm icon" aria-label="Fechar">
              <Icons.x />
            </Dialog.Close>
          </div>

          <MCPSetupContent active={open} />

          <div className="dlg-a">
            <Dialog.Close className="btn g">Concluir</Dialog.Close>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
