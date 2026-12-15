import { cloneElement, useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { errorMessage, notify, reportError } from "./components/AppErrors";
import { UpdateNotice } from "./components/AppUpdate";
import { Tabs } from "@base-ui/react/tabs";
import { ImportDialog } from "./components/Import";
import { COMMANDS_HIDDEN, SettingsScreen, sidebarPageFor, type SettingsPage } from "./screens/Settings";
import { SettingsSearchField, SettingsSidebarNav, SettingsSubviewHeader, firstSettingsMatch, useSlashToFocus } from "./components/SettingsLayout";
import { resolveSettingsRoute, revealAnchor, settingsRouteFromNav, settingsRouteFromSearch, type SettingsView } from "./settingsNav";
import { languageLabel, normalizePrimedLanguages } from "./modelRecommend";
import { VaultScreen } from "./screens/Vault";
import { InsightsScreen } from "./screens/Insights";
import { SpeechModelsScreen } from "./screens/SpeechModels";
import { VocabularyScreen } from "./screens/Vocabulary";
import { AIProcessingScreen } from "./screens/AIProcessing";
import { CommandsScreen } from "./screens/Commands";
import { IndicatorsScreen } from "./screens/IndicatorMuseum";
import { indicatorsRedirect } from "./indicatorMuseum";
import {
  call,
  isNative,
  onPush,
  type AICommandFolderBinding,
  type AudioSource,
  type ClientLaunchResult,
  type CommandTarget,
  type CommandWebhookDTO,
  type CompanySummary,
  type EntityRuleUndo,
  type FeedItem,
  type FullSettings,
  type FeedKind,
  type FolderSummary,
  type HideableSection,
  type HomeSnapshot,
  type MCPStatus,
  type PersonSummary,
  type ProjectTemplateSummary,
  type SidebarOrder,
  type SidebarSection,
  type SidebarSortMode,
  type TagSummary,
  type WebNavigationRoute,
} from "./bridge";
import { applySidebarOrderUpdate, DEFAULT_SIDEBAR_ORDER, normalizeSidebarOrder, sortSidebarItems } from "./sidebarOrder";
import { Icons } from "./components/Icons";
import { Mark } from "./components/Mark";
import { BrandMark } from "./components/AppLogo";
import { MeetingController, openMeetingCard } from "./components/MeetingController";
import { LiveToolsButton, type LiveSettingsAnchor } from "./components/LiveTools";
import { captionsState, interpretState, useLiveTools } from "./liveTools";
import { Keys } from "./components/Keys";
import { BotLogo } from "./components/BrandLogos";
import { commandBot, commandSidebarTooltip, describeCommandConnection, folderDisplay } from "./commands";
import { announceSettingsChanged, useHotkeyInfo } from "./hotkeys";
import { liveElapsed, useMeetings } from "./meetings";
import { CommandPalette, type Command } from "./components/CommandPalette";
import {
  AppContextMenuHost,
  type MenuEntry,
  type MenuSpec,
  type ResolveContextMenu,
} from "./components/ContextMenu";
import { FilingRulesDialog } from "./components/FilingRulesDialog";
import {
  AssignCompanyToProjectDialog,
  buildItemMenuSpec,
  buildProjectMenuSpec,
  CompanyMark,
  DeleteFolderDialog,
  DeleteItemDialog,
  DeleteTagDialog,
  Faces,
  FolderNameDialog,
  ITEM_MIME,
  ItemMenu,
  MeetingOrganizePopover,
  MergeCompanyDialog,
  NewCompanyDialog,
  sidebarHiddenMenuEntries,
  SidebarLibrary,
  sidebarSortMenuEntries,
  TagDialog,
  TagRenameDialog,
  type AppSummary,
  type Scope,
} from "./components/Organize";
import {
  LARGE_IMPACT_THRESHOLD,
  canonicalCompanyId,
  computeCompanyProjectDropImpact,
  currentTagMutationGen,
  enqueueAutoTag,
  findCompanyProjectRule,
  getProjectMeetings,
  groupCompaniesByProject,
  meetingDestination,
  meetingTagTip,
  reconcileSnapshotTags,
  type AutoTagFeedback,
  type CompanyProjectDropImpact,
} from "./organization";
import { displayName } from "./brands";
import { MeetingDetailScreen } from "./screens/MeetingDetail";
import { emailDomain } from "./components/PersonFace";
import { CompanyScreen, isUnfiledRecentMeeting, PersonScreen, ProjectScreen, UnfiledScreen } from "./screens/Entity";
import { HomeWelcome, SectionWelcome } from "./components/Welcome";
import { isYoungVault } from "./welcome";
import { buildFeedGroups, formatFeedTime, rowHoverMeta } from "./homeFeed";
import { HomeFeedGroup } from "./components/HomeFeedGroup";
import "./organize.css";
import { WinCaption } from "./components/WinCaption";
import { byPlatform, isWindowsPlatform, modShortcut } from "./platform";

export type VisibleFeedKind = FeedKind;
type Filter = "all" | FeedKind;
// Vocabulary and AI apps (MCP) are Settings pages; see SETTINGS_PAGES.
type View = "feed" | "vault" | "insights" | "settings" | "meeting" | "project" | "company" | "person" | "unfiled";

const KIND_LABEL: Record<FeedKind, string> = { dictation: "Ditado", command: "Comando", meeting: "Reunião", memo: "Memo" };
/** How long a deleted item can still be brought back. */
const UNDO_DELETE_MS = 7000;

// ── formatting ────────────────────────────────────────────────────────────

const time = formatFeedTime;

/** "#hire" → "hire": a search for tags only. null when the query isn't a tag search. */
const tagQuery = (q: string): string | null => (q.trim().startsWith("#") ? q.trim().replace(/^#+/, "").toLowerCase() : null);

export function duration(seconds: number | null): string {
  // Fractional seconds would show as "0:29.918139".
  const s = Math.round(seconds ?? 0);
  if (s <= 0) return "";
  if (s < 60) return `0:${String(s).padStart(2, "0")}`;
  const m = Math.floor(s / 60);
  if (m < 60) return s < 600 ? `${m}:${String(s % 60).padStart(2, "0")}` : `${m}m`;
  const h = Math.floor(m / 60);
  return m % 60 ? `${h}h ${m % 60}m` : `${h}h`;
}

function greeting(): string {
  const h = new Date().getHours();
  return h < 5 ? "Boa noite" : h < 12 ? "Bom dia" : h < 18 ? "Boa tarde" : "Boa noite";
}

// ── pieces ────────────────────────────────────────────────────────────────

/** How long the tag button's tooltip says what a right-click auto-tag did. */
const AUTO_TAG_FEEDBACK_MS = 2400;

/** A meeting's project at rest, on the right of its row ("Hiring", "+1" when there are more).
 *  Left out on that project's own page, where it would only repeat the title. */
function RowProjectChip({ it, folders, hideFolderId }: { it: FeedItem; folders: FolderSummary[]; hideFolderId?: string }) {
  if (it.kind !== "meeting") return null;
  const names = (it.folderIds ?? [])
    .filter((id) => id !== hideFolderId)
    .map((id) => folders.find((f) => f.id === id)?.name)
    .filter((n): n is string => Boolean(n));
  const [first, ...rest] = names;
  if (!first) return null;
  return (
    <span className="proj-chip" title={names.join(", ")}>
      <Icons.folder />
      <span>{first}</span>
      {rest.length > 0 && <span className="proj-chip-more">+{rest.length}</span>}
    </span>
  );
}

export function Row({
  it,
  open,
  onToggle,
  onOpenTranscript,
  onAsk,
  folders,
  companies = [],
  allTags = [],
  selfEmails,
  showCompanyLabels = false,
  hideFolderId,
  commandTargets,
  commandsEnabled,
  onOpenScope = () => undefined,
  onNewFolder,
  onEditTags,
  onDelete,
  onAutoTagged,
}: {
  it: FeedItem;
  open: boolean;
  onToggle: () => void;
  onOpenTranscript?: () => void;
  onAsk?: () => void;
  folders: FolderSummary[];
  companies?: CompanySummary[];
  allTags?: TagSummary[];
  selfEmails?: Set<string>;
  showCompanyLabels?: boolean;
  hideFolderId?: string;
  commandTargets?: CommandTarget[];
  commandsEnabled?: boolean;
  onOpenScope?: (s: Scope) => void;
  onNewFolder: (it: FeedItem) => void;
  onEditTags: (it: FeedItem) => void;
  onDelete: (it: FeedItem) => void;
  onAutoTagged: () => void;
}) {
  const isMeeting = it.kind === "meeting";
  const isCommand = it.kind === "command";
  const Icon = Icons[it.kind];
  const title = it.kind === "dictation" || isCommand ? it.text : it.title || it.text;
  const bot = isCommand ? commandBot(it, commandTargets) : null;
  const botTarget = bot ? commandTargets?.find((t) => t.id === bot.id) : undefined;
  const canRunCommand = commandsEnabled ?? !COMMANDS_HIDDEN;
  const folder = isCommand && it.folderPath ? folderDisplay(it.folderPath) : null;
  const source = { bundleId: it.bundleId, url: it.url, appName: it.appName };
  const where = displayName(source);
  const isNote = !isMeeting && !(it.kind === "memo" && Boolean(it.title));
  const hoverMeta = rowHoverMeta({
    kind: it.kind,
    durationText: duration(it.durationSeconds),
    wordCount: it.wordCount,
    where,
    botName: bot?.name ?? null,
  });

  const [copied, setCopied] = useState(false);
  const [rerun, setRerun] = useState<{ state: "busy" | "ok" | "err"; text: string } | null>(null);
  const [autoTagFeedback, setAutoTagFeedback] = useState<AutoTagFeedback | null>(null);
  const [autoTagging, setAutoTagging] = useState(false);
  const feedbackSeq = useRef(0);
  const dest = useMemo(() => (isMeeting ? meetingDestination(it, folders, companies) : null), [isMeeting, it, folders, companies]);

  useEffect(() => {
    if (!copied) return;
    const id = setTimeout(() => setCopied(false), 1400);
    return () => clearTimeout(id);
  }, [copied]);

  useEffect(() => {
    if (!rerun || rerun.state === "busy") return;
    const id = setTimeout(() => setRerun(null), 2600);
    return () => clearTimeout(id);
  }, [rerun]);

  const runAgain = async () => {
    if (!bot || rerun?.state === "busy") return;
    setRerun({ state: "busy", text: `Enviando para ${bot.name}…` });
    try {
      const res: ClientLaunchResult = await call("commands.run", { prompt: it.text, botId: bot.id, ...(it.folderPath ? { folderPath: it.folderPath } : {}) });
      setRerun({ state: res.opened ? "ok" : "err", text: res.message || (res.opened ? `Enviado para ${res.clientName}${res.copiedToClipboard ? " · prompt copiado" : ""}` : `Não foi possível abrir ${res.clientName}`) });
    } catch (e) {
      setRerun({ state: "err", text: e instanceof Error ? e.message : String(e) });
    }
  };

  useEffect(() => {
    if (!autoTagFeedback) return;
    const id = setTimeout(() => setAutoTagFeedback(null), AUTO_TAG_FEEDBACK_MS);
    return () => clearTimeout(id);
  }, [autoTagFeedback]);

  // Meetings only: a dictation is already tied to the app it went to. Swift reads
  // the meeting's stored notes and returns all its tags; the tooltip says
  // honestly what was added, if anything.
  const autoTag = async () => {
    if (!isMeeting || autoTagging) return;
    setAutoTagging(true);
    try {
      const res = await enqueueAutoTag(it.id, it.tags ?? [], () => call("org.autoTag", { itemId: it.id }));
      const seq = ++feedbackSeq.current;
      if (!res.ok) { setAutoTagFeedback({ kind: "error", seq }); return; }
      setAutoTagFeedback(res.added.length ? { kind: "added", tags: res.added, seq } : { kind: "none", seq });
      onAutoTagged();
    } finally {
      setAutoTagging(false);
    }
  };
  const autoTagAdded = autoTagFeedback?.kind === "added" && autoTagFeedback.tags.length > 0;

  return (
    <div
      className={"row" + (isNote ? " row-note" : " row-titled") + (open ? " open" : "")}
      data-item-id={it.id}
      data-ctx="item"
      data-ctx-id={it.id}
      data-row-open={open ? "1" : "0"}
      draggable={it.kind === "meeting"}
      onDragStart={it.kind === "meeting" ? (e) => { e.dataTransfer.setData(ITEM_MIME, it.id); e.dataTransfer.setData("text/plain", title); e.dataTransfer.effectAllowed = "move"; } : undefined}
    >
      <button className="row-hit" onClick={onToggle} aria-expanded={it.kind === "meeting" ? undefined : open}>
        <span className="t">{time(it.date)}</span>
        <span className="k">{bot ? <BotLogo id={bot.id} name={bot.name} preset={botTarget?.preset} size={16} /> : where ? <BrandMark source={source} fallback={<Icon />} /> : <Icon />}</span>
        <span className="w">
          <span className="ttl">{title}</span>
        </span>
        <span className="row-right">
          <RowProjectChip it={it} folders={folders} hideFolderId={hideFolderId} />
          {showCompanyLabels && dest && dest.companies.length > 0 && (
            <>
              {dest.companies.slice(0, 2).map((co) => {
                const cid = co.id || co.domain;
                return (
                  <span key={cid || co.name} className="co-chip" data-company-id={cid} title={co.name}>
                    {co.domain ? (
                      <CompanyMark domain={co.domain} name={co.name} size={13} className="co-chip-mark" />
                    ) : (
                      <span className="co-chip-mark letter" aria-hidden="true">
                        {co.name.slice(0, 1).toUpperCase()}
                      </span>
                    )}
                    <span>{co.name}</span>
                  </span>
                );
              })}
              {dest.companies.length > 2 && (
                <span className="co-chip co-chip-more" title={dest.companies.map((c) => c.name).join(", ")}>
                  +{dest.companies.length - 2}
                </span>
              )}
            </>
          )}
        </span>
      </button>
      {/* Fixed rail: same buttons in the same places on every row. The meeting-only
          tag button sits first so copy, delete and ⋯ keep one x down the list.
          It opens the Organize popover (folders and tags), so the rail never changes width. */}
      <span className="row-acts">
        {it.people && it.people.length > 0 && <Faces people={it.people} selfEmails={selfEmails} />}
        {hoverMeta && <span className={"row-meta" + (hoverMeta.mono ? " mono" : "")}>{hoverMeta.text}</span>}
        {isCommand && canRunCommand && (
          <IconTip label={rerun?.state === "busy" ? "Enviando…" : `Executar de novo em ${bot?.name ?? "seu agente"}`}>
            <button
              className="row-act"
              disabled={rerun?.state === "busy"}
              aria-label={`Executar de novo em ${bot?.name ?? "seu agente"}`}
              onClick={(e) => { e.stopPropagation(); void runAgain(); }}
            >
              {rerun?.state === "ok" ? <Icons.check /> : <Icons.repeat />}
            </button>
          </IconTip>
        )}
        {isMeeting && dest && (
          <MeetingOrganizePopover
            item={it}
            folders={folders}
            companies={companies}
            allTags={allTags}
            onOpenScope={onOpenScope}
            onNewFolder={onNewFolder}
            onChanged={onAutoTagged}
            trigger={{
              className: "row-act",
              label: "Etiquetas e projetos",
              tip: meetingTagTip(dest, autoTagFeedback),
              tipSeq: autoTagFeedback?.seq,
              busy: autoTagging,
              onContextMenu: (e) => { e.preventDefault(); e.stopPropagation(); void autoTag(); },
              children: autoTagAdded ? <Icons.check /> : <Icons.tag />,
            }}
          />
        )}
        <button
          className="row-act"
          aria-label={copied ? "Copiado" : "Copiar texto"}
          title={copied ? "Copiado" : "Copiar"}
          onClick={async (e) => {
            e.stopPropagation();
            try {
              const res = await call("item.copy", { id: it.id });
              if (res?.ok) setCopied(true);
            } catch {
              // ignore clipboard write failure
            }
          }}
        >
          {copied ? <Icons.check /> : <Icons.copy />}
        </button>
        <button
          className="row-act danger"
          aria-label={`Excluir ${KIND_LABEL[it.kind].toLowerCase()}`}
          title="Excluir"
          onClick={(e) => { e.stopPropagation(); onDelete(it); }}
        >
          <Icons.trash />
        </button>
        <ItemMenu
          item={it}
          folders={folders}
          onNewFolder={() => onNewFolder(it)}
          onEditTags={() => onEditTags(it)}
          onAutoTag={isMeeting ? autoTag : undefined}
          onDelete={onDelete}
          onOpenNotes={isMeeting ? onToggle : undefined}
          onOpenTranscript={isMeeting ? onOpenTranscript : undefined}
          onAsk={isMeeting && it.hasTranscript ? onAsk : undefined}
          expanded={open}
          onExpandToggle={!isMeeting ? () => onToggle() : undefined}
          onRunCommand={isCommand && canRunCommand && bot ? () => { void runAgain(); } : undefined}
          commandBotName={bot?.name}
          onRevealCommandFolder={isCommand && it.folderPath ? (path) => { void call("vault.reveal", { path }); } : undefined}
        />
      </span>
      {open && it.text && it.kind !== "dictation" && it.kind !== "command" && <p className="row-body">{it.text}</p>}
      {isCommand && (open || rerun) && (
        <div className="row-cmd">
          {bot && <span className="cmd-pill"><BotLogo id={bot.id} name={bot.name} preset={botTarget?.preset} size={14} />{bot.name}</span>}
          {folder && <span className="cmd-pill mono" title={it.folderPath ?? undefined}><Icons.folder />{folder.short}</span>}
          {rerun && <span className={"cmd-note" + (rerun.state === "err" ? " err" : "")} role="status">{rerun.text}</span>}
          {canRunCommand && open && !rerun && (
            <button type="button" className="btn s sm" onClick={(e) => { e.stopPropagation(); void runAgain(); }}>
              <Icons.repeat />Executar de novo
            </button>
          )}
        </div>
      )}
      {isCommand && open && (it.replyText || (it.commandSteps && it.commandSteps.length > 0)) && (
        <div className="row-cmd-reply" onClick={(e) => e.stopPropagation()}>
          {it.replyText && (
            <div className="row-cmd-reply-card">
              <div className="row-cmd-reply-head">
                <span className="eyebrow">Resposta</span>
                <button
                  type="button"
                  className="btn g sm"
                  onClick={() => { void call("clipboard.write", { text: it.replyText! }); }}
                >
                  <Icons.copy />Copiar resposta
                </button>
              </div>
              <p className="row-cmd-reply-text">{it.replyText}</p>
            </div>
          )}
          {it.commandSteps && it.commandSteps.length > 0 && (
            <details className="row-cmd-steps">
              <summary>{it.commandSteps.length} {it.commandSteps.length === 1 ? "etapa" : "etapas"}</summary>
              <ul>
                {it.commandSteps.map((st, idx) => (
                  <li key={idx}>{st}</li>
                ))}
              </ul>
            </details>
          )}
        </div>
      )}
    </div>
  );
}

const pluralRules = new Intl.PluralRules("pt-BR");
const itemCount = (n: number) => `${n} ${pluralRules.select(n) === "one" ? "item" : "itens"}`;

// ── layout ────────────────────────────────────────────────────────────────

/** Breakpoints, from content needs rather than devices:
 *  - sidebar inline from 900px (below that, content would drop under ~560px)
 *  Rows adapt to the list's own width with container queries (styles.css). */
export const BP = { sidebar: 900, panel: 1180 };

function useMinWidth(px: number): boolean {
  const q = `(min-width: ${px}px)`;
  const [match, setMatch] = useState(() => matchMedia(q).matches);
  useEffect(() => {
    const m = matchMedia(q);
    const on = () => setMatch(m.matches);
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  }, [q]);
  return match;
}

/** A button whose name shows as a tooltip (the button keeps it as its aria-label). */
function IconTip({ label, children }: { label: string; children: React.ReactElement<Record<string, unknown>> }) {
  return cloneElement(children, { "data-tip": label });
}

/** One icon in the sidebar's bottom strip. */
function SideTool({ label, current, onClick, children }: { label: string; current?: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button type="button" aria-current={current ? "page" : undefined} onClick={onClick}>
      {children}
      <span>{label}</span>
    </button>
  );
}

/** The Settings page behind the gear on each visible feed kind's tab. */
export const FILTER_SETTINGS: Record<FeedKind, { label: string; page: SettingsPage }> = {
  dictation: { label: "Configurações de ditado", page: "dictation" },
  command: { label: "Configurações de comandos", page: "commands" },
  meeting: { label: "Configurações de reuniões", page: "meetings" },
  memo: { label: "Configurações de memos", page: "memos" },
};

// ── app ───────────────────────────────────────────────────────────────────

export function App() {
  const [snapAll, setSnap] = useState<HomeSnapshot | null>(null);
  // Items deleted a moment ago: gone from every list while "Desfazer" is still on offer.
  const [hiddenIds, setHiddenIds] = useState<ReadonlySet<string>>(() => new Set());
  const snap = useMemo(
    () => (snapAll && hiddenIds.size > 0 ? { ...snapAll, items: snapAll.items.filter((i) => !hiddenIds.has(i.id)) } : snapAll),
    [snapAll, hiddenIds],
  );
  const [filter, setFilter] = useState<Filter>("all");
  const [view, setView] = useState<View>(() => {
    const p = new URLSearchParams(location.search);
    if (p.has("settings") || p.has("vocabulary") || p.has("mcp")) return "settings";
    if (p.has("vault")) return "vault";
    if (p.has("insights")) return "insights";
    if (p.get("meeting")) return "meeting";
    if (p.get("folder")) return "project";
    if (p.get("company")) return "company";
    if (p.get("person")) return "person";
    if (p.has("unfiled")) return "unfiled";
    return "feed";
  });
  // ?settings=dictation opens that page; older ids (?settings=labs, ?settings=mcp…)
  // land through LEGACY_SETTINGS_ROUTES; ?vocabulary and ?mcp still work too.
  const initialSettingsRoute = useMemo(() => settingsRouteFromSearch(location.search) ?? resolveSettingsRoute("general"), []);
  const [settingsPage, setSettingsPage] = useState<SettingsView>(initialSettingsRoute.page);
  const [scope, setScopeState] = useState<Scope>(() => {
    const p = new URLSearchParams(location.search);
    if (p.get("folder")) return { type: "folder", id: p.get("folder")! };
    if (p.get("app")) return { type: "app", key: p.get("app")!.toLowerCase() };
    if (p.get("person")) return { type: "person", key: p.get("person")! };
    if (p.get("company")) return { type: "company", domain: p.get("company")!.toLowerCase() };
    if (p.get("tag")) return { type: "tag", name: p.get("tag")! };
    if (p.has("unfiled")) return { type: "unfiled" };
    return { type: "all" };
  });
  // Sidebar: inline when the window is wide enough unless you hid it; below
  // the breakpoint it becomes a drawer over the content.
  const wide = useMinWidth(BP.sidebar);
  const [sidebarHidden, setSidebarHidden] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(() => new URLSearchParams(location.search).has("drawer"));
  const sidebarInline = wide && !sidebarHidden;
  const toggleSidebar = () => { if (wide) setSidebarHidden((h) => !h); else setDrawerOpen((o) => !o); };
  useEffect(() => { if (wide) setDrawerOpen(false); }, [wide]);
  // The narrow-window drawer is modal: focus moves into it, the page behind is
  // inert, and closing returns focus to the button that opened it.
  const sideRef = useRef<HTMLElement>(null);
  const showSidebarRef = useRef<HTMLButtonElement>(null);
  const wasDrawerOpen = useRef(false);
  useEffect(() => {
    if (drawerOpen) sideRef.current?.querySelector<HTMLElement>(".search input, .side-back")?.focus();
    else if (wasDrawerOpen.current) showSidebarRef.current?.focus();
    wasDrawerOpen.current = drawerOpen;
  }, [drawerOpen]);
  const onWindows = isWindowsPlatform();
  const sidebarKey = modShortcut("\\");
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // ⌘\ and ⌃⌘S, the Mac's "Show/Hide Sidebar"; Ctrl+\ and Ctrl+Shift+S on Windows.
      const key = e.key.toLowerCase();
      if (e.metaKey && (e.key === "\\" || (e.ctrlKey && key === "s"))) { e.preventDefault(); toggleSidebar(); }
      else if (onWindows && e.ctrlKey && !e.metaKey && !e.altKey && ((e.key === "\\" && !e.shiftKey) || (e.shiftKey && key === "s"))) { e.preventDefault(); toggleSidebar(); }
      // ⌘K (Ctrl+K on Windows): the command menu, from anywhere in the window (also closes it again).
      const modOnly = e.metaKey ? !e.ctrlKey : onWindows && e.ctrlKey;
      if (modOnly && !e.shiftKey && !e.altKey && key === "k") { e.preventDefault(); setCmdkOpen((o) => !o); }
      // ⌘⇧N (Ctrl+Shift+N on Windows): new project dialog.
      if (modOnly && e.shiftKey && !e.altKey && key === "n") { e.preventDefault(); setNewFolderFor("sidebar"); }
      // ⌘, (Ctrl+, on Windows): open Settings.
      if (modOnly && !e.shiftKey && !e.altKey && key === ",") { e.preventDefault(); openSettings("general"); }
      if (e.key === "Escape") {
        // Let open dialogs, menus, ⌘K, or components that handled Escape dismiss first.
        const overlay = document.querySelector("[role='dialog'], [role='alertdialog'], [role='menu'], [role='listbox']");
        if (e.defaultPrevented || overlay || cmdkOpen) return;
        if (drawerOpen) { setDrawerOpen(false); return; }
        // Esc leaves Settings for Home, unless it belongs to a form field.
        const t = e.target as HTMLElement | null;
        const editing = !!t?.closest?.("input, textarea, select, [contenteditable='true']");
        if (view === "settings" && !editing) goHome();
      }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  });
  const setScope = useCallback((s: Scope) => {
    if (s.type === "folder") setView("project");
    else if (s.type === "company") setView("company");
    else if (s.type === "person") setView("person");
    else if (s.type === "unfiled") setView("unfiled");
    else setView("feed");
    setScopeState(s);
    setOpenId(null);
    setDrawerOpen(false);
  }, []);
  // Settings takes over the sidebar. From the sidebar itself the drawer stays
  // open, so you see it switch and can pick a page; from anywhere else it closes.
  // The section to reveal once the page renders it; `n` re-runs the reveal when the
  // same anchor is asked for again (a second search for the same thing).
  const [settingsAnchor, setSettingsAnchor] = useState<{ id: string | null; n: number }>(() => ({ id: initialSettingsRoute.anchor, n: 0 }));
  /** Open Settings on any page id, current or older (see LEGACY_SETTINGS_ROUTES), and an optional anchor. */
  const openSettings = (page: SettingsPage | SettingsView | string = "general", { keepDrawer = false, anchor = null }: { keepDrawer?: boolean; anchor?: string | null } = {}) => {
    // The indicator pickers moved out of Dictation and Meetings into Indicator;
    // links to them (e.g. #microphone-indicator, #glassOrb) land there.
    const moved = indicatorsRedirect(page, anchor);
    const route = moved ? { page: moved.page, anchor: moved.anchor } : resolveSettingsRoute(page, anchor);
    setSettingsAnchor((prev) => ({ id: route.anchor, n: prev.n + 1 }));
    setSettingsPage(route.page);
    setView("settings");
    if (!keepDrawer) setDrawerOpen(false);
    mainScroll.current?.scrollTo({ top: 0 });
  };
  // Land on a section ("Search settings…" hits, deep links) once its page has rendered it,
  // opening any collapsed Advanced section around it.
  useEffect(() => {
    const id = settingsAnchor.id;
    if (view !== "settings" || !id) return;
    let frame = 0;
    let tries = 0;
    const seek = () => {
      if (revealAnchor(id)) return;
      if (++tries < 120) frame = requestAnimationFrame(seek);
    };
    frame = requestAnimationFrame(seek);
    return () => cancelAnimationFrame(frame);
  }, [view, settingsPage, settingsAnchor]);
  const goHome = () => { setScope({ type: "all" }); setFilter("all"); setQuery(""); };
  // The sidebar's two modes. Going into Settings slides in from the right,
  // coming back from the left; the first render doesn't animate.
  const sideMode = view === "settings" ? "settings" : "home";
  const [prevSideMode, setPrevSideMode] = useState(sideMode);
  const [sideAnim, setSideAnim] = useState<"fwd" | "back" | null>(null);
  if (prevSideMode !== sideMode) { setPrevSideMode(sideMode); setSideAnim(sideMode === "settings" ? "fwd" : "back"); }
  const [newFolderFor, setNewFolderFor] = useState<FeedItem | "sidebar" | null>(null);
  const [renaming, setRenaming] = useState<FolderSummary | null>(null);
  const [rulesFolder, setRulesFolder] = useState<FolderSummary | null>(null);
  const [renamingTag, setRenamingTag] = useState<TagSummary | null>(null);
  const [deletingTag, setDeletingTag] = useState<TagSummary | null>(null);
  const [mergingCompany, setMergingCompany] = useState<CompanySummary | null>(null);
  const [creatingCompanyFor, setCreatingCompanyFor] = useState<PersonSummary | "sidebar" | null>(null);
  const [pendingCompanyAction, setPendingCompanyAction] = useState<{ companyId: string; action: "link-person" | "add-domain" } | null>(null);
  const [pendingCompanyAssign, setPendingCompanyAssign] = useState<{
    company: CompanySummary;
    targetFolder: FolderSummary;
    previousFolder: FolderSummary | null;
    impact: CompanyProjectDropImpact;
  } | null>(null);
  const [assignCompanyBusy, setAssignCompanyBusy] = useState(false);
  const [sidebarRuleNotice, setSidebarRuleNotice] = useState<{
    id: number;
    message: string;
    undo?: EntityRuleUndo | null;
    undoBusy?: boolean;
  } | null>(null);
  const sidebarRuleTimerRef = useRef<number | null>(null);
  const sidebarRuleNoticeIdRef = useRef(0);
  const [skipSmallCompanyAssignConfirm, setSkipSmallCompanyAssignConfirm] = useState<boolean>(() => {
    try { return localStorage.getItem("resonant.skipSmallCompanyAssignConfirm.v1") === "1"; } catch { return false; }
  });
  const [collapsedProjectFolders, setCollapsedProjectFolders] = useState<Set<string>>(() => {
    try {
      const saved = localStorage.getItem("resonant.collapsedProjectCompanies.v1");
      return saved ? new Set(JSON.parse(saved) as string[]) : new Set();
    } catch {
      return new Set();
    }
  });
  const [tagging, setTagging] = useState<FeedItem | null>(null);
  const [deleting, setDeleting] = useState<FolderSummary | null>(null);
  const [deletingItem, setDeletingItem] = useState<FeedItem | null>(null);
  const [collapsedSections, setCollapsedSections] = useState<Set<string>>(() => {
    try {
      const saved = localStorage.getItem("resonant.sidebar.collapsed");
      return saved ? new Set(JSON.parse(saved) as string[]) : new Set();
    } catch {
      return new Set();
    }
  });
  const collapsedInitializedRef = useRef((() => {
    try { return localStorage.getItem("resonant.sidebar.collapsed.set") === "1"; } catch { return false; }
  })());
  const [hiddenShortcuts, setHiddenShortcuts] = useState<string[]>(() => {
    try {
      const saved = localStorage.getItem("resonant.sidebar.hiddenShortcuts");
      return saved ? (JSON.parse(saved) as string[]).filter((k) => k !== "home") : [];
    } catch {
      return [];
    }
  });
  const [pinnedHiddenShortcut, setPinnedHiddenShortcut] = useState<FeedKind | null>(null);
  const [query, setQuery] = useState("");
  const [openId, setOpenId] = useState<string | null>(null);
  // The meeting page: clicking a meeting anywhere opens it and remembers where to return.
  const [meetingId, setMeetingId] = useState<string | null>(() => new URLSearchParams(location.search).get("meeting"));
  const [meetingOpenTab, setMeetingOpenTab] = useState<"notes" | "transcript">("notes");
  const [meetingOpenQuery, setMeetingOpenQuery] = useState("");
  const returnViewRef = useRef<"feed" | "project" | "company" | "person" | "unfiled">("feed");
  const mainScroll = useRef<HTMLDivElement>(null);
  const feedScroll = useRef(0);
  const openMeeting = (id: string, initialTab: "notes" | "transcript" = "notes", initialQuery = "") => {
    if (view === "feed" || view === "project" || view === "company" || view === "person" || view === "unfiled") {
      returnViewRef.current = view;
      feedScroll.current = mainScroll.current?.scrollTop ?? 0;
    }
    setMeetingOpenTab(initialTab);
    setMeetingOpenQuery(initialQuery);
    setMeetingId(id);
    setView("meeting");
    setDrawerOpen(false);
    requestAnimationFrame(() => mainScroll.current?.scrollTo({ top: 0 }));
  };
  const closeMeeting = () => {
    setView(returnViewRef.current);
    // Back to where you were in the list or entity timeline.
    requestAnimationFrame(() => mainScroll.current?.scrollTo({ top: feedScroll.current }));
  };
  const [importOpen, setImportOpen] = useState(() => new URLSearchParams(location.search).has("import"));
  const openAIApps = () => openSettings("mcp");
  const openVault = () => { setView("vault"); setDrawerOpen(false); };
  const openInsights = () => { setView("insights"); setDrawerOpen(false); };
  const [mcpStatus, setMcpStatus] = useState<MCPStatus | null>(null);
  const [recording, setRecording] = useState(false);
  const [cmdkOpen, setCmdkOpen] = useState(false);
  // Settings sidebar: "Search settings…" (press / to focus it).
  const [settingsQuery, setSettingsQuery] = useState("");
  const settingsSearchRef = useRef<HTMLInputElement>(null);
  useSlashToFocus(settingsSearchRef, view === "settings");
  // The dictation language and primed languages, for ⌘K's one-click language switch
  // and the overview's summary. Refreshed when ⌘K opens and whenever Settings change.
  const [langSettings, setLangSettings] = useState<Pick<FullSettings, "transcriptionLanguage" | "primedLanguages"> | null>(null);
  const loadLangSettings = useCallback(() => {
    call("settings.full")
      .then((r) => setLangSettings({ transcriptionLanguage: r.transcriptionLanguage, primedLanguages: r.primedLanguages }))
      .catch(() => undefined);
  }, []);
  useEffect(() => {
    if (cmdkOpen || view === "settings") loadLangSettings();
  }, [cmdkOpen, view, settingsPage, loadLangSettings]);
  useEffect(() => {
    addEventListener("resonant:settings-changed", loadLangSettings);
    return () => removeEventListener("resonant:settings-changed", loadLangSettings);
  }, [loadLangSettings]);
  const setDictationLanguage = (code: string) => {
    setLangSettings((prev) => (prev ? { ...prev, transcriptionLanguage: code } : prev));
    void call("settings.update", { patch: { transcriptionLanguage: code } })
      .then(() => announceSettingsChanged())
      .catch(() => loadLangSettings());
  };
  const [recordingSince, setRecordingSince] = useState<string | null>(null);
  const [audioSource, setAudioSource] = useState<AudioSource | null>(null);
  const hotkey = useHotkeyInfo();
  const [activeMicName, setActiveMicName] = useState<string | null>(null);
  const [commandSettings, setCommandSettings] = useState<{
    enabled: boolean;
    defaultBotId: string;
    defaultFolder: string;
    folderBindings: AICommandFolderBinding[];
  } | null>(null);
  const [commandTargets, setCommandTargets] = useState<CommandTarget[] | null>(null);
  const [commandWebhooks, setCommandWebhooks] = useState<CommandWebhookDTO[] | null>(null);
  const commandLoadSeq = useRef(0);
  const showCommands = !COMMANDS_HIDDEN && commandSettings?.enabled === true;
  const showCommandsRef = useRef(showCommands);
  showCommandsRef.current = showCommands;
  const commandConnection = useMemo(
    () =>
      showCommands && commandSettings
        ? describeCommandConnection({
            defaultBotId: commandSettings.defaultBotId,
            defaultFolder: commandSettings.defaultFolder,
            bindings: commandSettings.folderBindings,
            targets: commandTargets,
            webhooks: commandWebhooks,
          })
        : null,
    [showCommands, commandSettings, commandTargets, commandWebhooks],
  );
  const loadCommandState = useCallback(() => {
    if (COMMANDS_HIDDEN) return;
    const seq = ++commandLoadSeq.current;
    void Promise.all([
      call("settings.full").catch(() => null),
      call("commands.targets").catch(() => null),
      call("commands.webhooks.list").catch(() => null),
    ]).then(([settingsRes, targetsRes, webhooksRes]) => {
      if (seq !== commandLoadSeq.current) return;
      if (settingsRes) {
        setCommandSettings({
          enabled: settingsRes.aiCommandsEnabled !== false,
          defaultBotId: settingsRes.aiCommandDefaultBotId ?? "",
          defaultFolder: settingsRes.aiCommandDefaultFolder ?? "",
          folderBindings: settingsRes.aiCommandFolderBindings ?? [],
        });
      }
      if (Array.isArray(targetsRes)) setCommandTargets(targetsRes);
      if (Array.isArray(webhooksRes)) setCommandWebhooks(webhooksRes);
    });
  }, []);

  // Only the newest snapshot request may land: an older one finishing late
  // (a poll or push that started before a change) must not restore stale state.
  const loadSeq = useRef(0);
  const latestLoadRef = useRef<Promise<HomeSnapshot | null> | null>(null);
  const pendingCompanyScopeRef = useRef<string | null>(null);
  const inFlightOrderMutations = useRef<Map<SidebarSection, number>>(new Map());
  const sectionMutationSeq = useRef<Map<SidebarSection, number>>(new Map());
  const pendingSectionSeq = useRef<Map<SidebarSection, number>>(new Map());
  const confirmedSidebarOrderRef = useRef<SidebarOrder>(normalizeSidebarOrder(DEFAULT_SIDEBAR_ORDER));
  const [pendingSortSections, setPendingSortSections] = useState<Set<SidebarSection>>(() => new Set());
  const [sidebarOrderError, setSidebarOrderError] = useState<{ message: string; retryable?: boolean } | null>(null);
  useEffect(() => {
    if (!sidebarOrderError || sidebarOrderError.retryable) return;
    const id = setTimeout(() => setSidebarOrderError(null), 5000);
    return () => clearTimeout(id);
  }, [sidebarOrderError]);
  const [loadError, setLoadError] = useState<string | null>(null);

  const load = useCallback((): Promise<HomeSnapshot | null> => {
    const seq = ++loadSeq.current;
    const tagGen = currentTagMutationGen();
    const request = call("home.snapshot").then(
      (s): HomeSnapshot | null => {
        if (seq !== loadSeq.current) return null;
        reconcileSnapshotTags(s.items, tagGen);
        confirmedSidebarOrderRef.current = normalizeSidebarOrder(s.sidebarOrder);
        setSnap(s);
        setRecording(s.isRecording);
        setRecordingSince(s.recordingStartedAt);
        setAudioSource(s.activeAudioSource ?? null);
        setActiveMicName(s.activeMicName ?? null);
        if (Array.isArray(s.sidebarHiddenShortcuts)) {
          const nextHidden = s.sidebarHiddenShortcuts.filter((k) => k !== "home");
          if (isNative || nextHidden.length > 0) {
            setHiddenShortcuts(nextHidden);
            try { localStorage.setItem("resonant.sidebar.hiddenShortcuts", JSON.stringify(nextHidden)); } catch {}
          }
        }
        if (Array.isArray(s.sidebarCollapsedSections) && s.sidebarCollapsedSections.length > 0) {
          setCollapsedSections(new Set(s.sidebarCollapsedSections));
          collapsedInitializedRef.current = true;
        } else if (!collapsedInitializedRef.current && (s.tags?.length ?? 0) > 8) {
          setCollapsedSections(new Set(["tags"]));
        }
        let changed = false;
        for (const [section, reqSeq] of pendingSectionSeq.current) {
          if (reqSeq < seq) {
            pendingSectionSeq.current.delete(section);
            changed = true;
          }
        }
        if (changed) {
          setPendingSortSections(new Set(pendingSectionSeq.current.keys()));
          if (pendingSectionSeq.current.size === 0) {
            setSidebarOrderError((prev) => (prev?.retryable ? null : prev));
          }
        }
        return s;
      },
      (err) => {
        if (seq === loadSeq.current && pendingSectionSeq.current.size > 0) {
          setSidebarOrderError((prev) => ({
            message: prev?.message || "Não foi possível atualizar a ordem da barra lateral.",
            retryable: true,
          }));
        }
        throw err;
      },
    );
    latestLoadRef.current = request;
    return request;
  }, []);
  const loadLatest = useCallback(async (): Promise<HomeSnapshot | null> => {
    let result = await load();
    while (result === null && latestLoadRef.current) {
      const current = latestLoadRef.current;
      result = await current;
      if (latestLoadRef.current === current) break;
    }
    return result;
  }, [load]);
  const openCompanyAfterRefresh = useCallback(async (companyId: string) => {
    const target = companyId.trim();
    if (!target) return;
    pendingCompanyScopeRef.current = target.toLowerCase();
    try {
      await loadLatest();
      setScope({ type: "company", domain: target });
    } finally {
      pendingCompanyScopeRef.current = null;
    }
  }, [loadLatest, setScope]);
  const handleRemoveCompanyDomain = useCallback(async (companyId: string, domain: string) => {
    pendingCompanyScopeRef.current = companyId.toLowerCase();
    try {
      const res = await call("org.removeCompanyDomain", { companyId, domain });
      const nextId = res?.companyId?.trim();
      if (nextId && nextId.toLowerCase() !== companyId.toLowerCase()) {
        pendingCompanyScopeRef.current = nextId.toLowerCase();
        await loadLatest();
        setScope({ type: "company", domain: nextId });
      } else {
        await loadLatest();
      }
    } finally {
      pendingCompanyScopeRef.current = null;
    }
  }, [loadLatest, setScope]);
  const applyRoute = useCallback((route: WebNavigationRoute) => {
    setDrawerOpen(false);
    if (route.screen === "home") {
      setScopeState({ type: "all" });
      setFilter("all");
      setView("feed");
      return;
    }
    if (route.screen === "commands") {
      setScopeState({ type: "all" });
      setFilter(showCommandsRef.current ? "command" : "all");
      setView("feed");
      if (route.itemId) setOpenId(route.itemId);
      return;
    }
    if (route.screen === "meetings") {
      if (route.itemId) {
        setMeetingOpenTab("notes");
        setMeetingOpenQuery("");
        setMeetingId(route.itemId);
        setView("meeting");
        void loadLatest();
      } else {
        setScopeState({ type: "all" });
        setFilter("meeting");
        setView("feed");
      }
      return;
    }
    if (route.screen === "people") {
      if (route.itemId) {
        setScopeState({ type: "person", key: route.itemId });
        setView("person");
      } else {
        setScopeState({ type: "all" });
        setView("feed");
      }
      setFilter("all");
      return;
    }
    if (route.screen === "vault") {
      setView("vault");
      return;
    }
    if (route.screen === "insights") {
      setView("insights");
      return;
    }
    // Every Settings destination Swift and Windows send goes through LEGACY_SETTINGS_ROUTES.
    const settingsRoute = settingsRouteFromNav(route);
    if (settingsRoute) openSettings(settingsRoute.page, { anchor: settingsRoute.anchor });
  }, []);
  // A burst of "feed.changed" (finishing a meeting sends several) asks for the snapshot once
  // now and, if more arrived meanwhile, once more when that answer is in: never one per push.
  const feedReload = useRef({ running: false, again: false });
  const reloadFeed = useCallback(() => {
    const st = feedReload.current;
    if (st.running) { st.again = true; return; }
    st.running = true;
    const run = (): void => {
      void load().catch(() => undefined).finally(() => {
        if (st.again) { st.again = false; run(); } else st.running = false;
      });
    };
    run();
  }, [load]);
  useEffect(() => {
    // The window is shown either way; a failed first load says so instead of an empty Home.
    load().then(() => setLoadError(null), (e: unknown) => setLoadError(errorMessage(e) || "sem detalhe")).finally(() => call("app.ready"));
    call("mcp.status")
      .then((s) => { if (s && typeof s.enabled === "boolean") setMcpStatus(s); })
      .catch(() => undefined);
    return onPush((e) => {
      if (e.name === "feed.changed") reloadFeed();
      if (e.name === "recording.changed") {
        setRecording(e.payload.isRecording);
        setRecordingSince(e.payload.startedAt);
        if (e.payload.source !== undefined) setAudioSource(e.payload.source);
        if (e.payload.micName !== undefined) setActiveMicName(e.payload.micName);
      }
      if (e.name === "mcp.changed") setMcpStatus(e.payload);
      if (e.name === "nav.open") applyRoute(e.payload);
    });
  }, [load, applyRoute, reloadFeed]);

  useEffect(() => {
    loadCommandState();
    const off = onPush((e) => {
      if (e.name === "nav.open" || e.name === "onboarding.changed" || e.name === "feed.changed") {
        loadCommandState();
      }
    });
    const onFocus = () => loadCommandState();
    addEventListener("focus", onFocus);
    addEventListener("resonant:settings-changed", onFocus);
    return () => {
      commandLoadSeq.current += 1;
      off();
      removeEventListener("focus", onFocus);
      removeEventListener("resonant:settings-changed", onFocus);
    };
  }, [loadCommandState]);

  useEffect(() => {
    if (!showCommands && filter === "command") setFilter("all");
    if (!showCommands && pinnedHiddenShortcut === "command") setPinnedHiddenShortcut(null);
  }, [showCommands, filter, pinnedHiddenShortcut]);

  useEffect(() => () => {
    if (sidebarRuleTimerRef.current !== null) {
      window.clearTimeout(sidebarRuleTimerRef.current);
      sidebarRuleTimerRef.current = null;
    }
  }, []);

  // Every delete is permanent, so dictations and memos confirm like meetings do.
  const handleDeleteItem = useCallback((it: FeedItem) => { setDeletingItem(it); }, []);

  // A confirmed delete waits a few seconds before it happens, so it can be undone.
  const pendingDeletes = useRef(new Map<string, ReturnType<typeof setTimeout>>());
  const unhideItem = useCallback((id: string) => {
    setHiddenIds((prev) => {
      if (!prev.has(id)) return prev;
      const next = new Set(prev);
      next.delete(id);
      return next;
    });
  }, []);
  const commitDelete = useCallback(async (it: FeedItem) => {
    pendingDeletes.current.delete(it.id);
    const noun = KIND_LABEL[it.kind].toLowerCase();
    try {
      const res = await call("item.delete", { id: it.id });
      if (!res.ok) reportError(`Não foi possível excluir: ${noun} em gravação ou sendo salvo. Tente de novo quando terminar.`);
    } catch (e) {
      reportError(errorMessage(e) || `Não foi possível excluir o item (${noun}). Tente de novo.`);
    }
    await load().catch(() => null);
    unhideItem(it.id);
  }, [load, unhideItem]);
  const deleteWithUndo = useCallback((it: FeedItem) => {
    setHiddenIds((prev) => new Set(prev).add(it.id));
    pendingDeletes.current.set(it.id, setTimeout(() => void commitDelete(it), UNDO_DELETE_MS));
    notify({
      text: it.kind === "meeting" ? "Reunião excluída." : `${KIND_LABEL[it.kind]} excluído.`,
      actionLabel: "Desfazer",
      ms: UNDO_DELETE_MS,
      onAction: () => {
        const timer = pendingDeletes.current.get(it.id);
        if (timer === undefined) return;
        clearTimeout(timer);
        pendingDeletes.current.delete(it.id);
        unhideItem(it.id);
      },
    });
  }, [commitDelete, unhideItem]);
  // Leaving the window doesn't bring a deleted item back: what is waiting is deleted now.
  useEffect(() => {
    const pending = pendingDeletes.current;
    const flush = () => {
      for (const [id, timer] of pending) {
        clearTimeout(timer);
        call("item.delete", { id }).catch(() => undefined);
      }
      pending.clear();
    };
    window.addEventListener("pagehide", flush);
    return () => {
      window.removeEventListener("pagehide", flush);
      flush();
    };
  }, []);
  const applySidebarOrderToSnap = useCallback((
    prev: HomeSnapshot,
    section: SidebarSection,
    order: SidebarOrder,
    resortSection: boolean,
  ): HomeSnapshot => {
    const companyCustomOrder = order.customOrder.companies.map((raw) => {
      const bare = raw.startsWith("co_dom_") ? raw.slice(7).toLowerCase() : raw.toLowerCase();
      const hit = (prev.companies ?? []).find((c) => c.id === raw || c.domain.toLowerCase() === bare || (c.domains ?? []).some((d) => d.toLowerCase() === bare));
      return hit ? (hit.id || hit.domain) : raw;
    });
    return {
      ...prev,
      sidebarOrder: order,
      folders: section === "folders" && resortSection
        ? sortSidebarItems(prev.folders ?? [], { mode: order.sort.folders, customOrder: order.customOrder.folders, key: (f) => f.id, name: (f) => f.name, count: (f) => f.count, lastAt: (f) => f.lastAt })
        : prev.folders,
      companies: section === "companies" && resortSection
        ? sortSidebarItems(prev.companies ?? [], { mode: order.sort.companies, customOrder: companyCustomOrder, key: (c) => c.id || c.domain, name: (c) => c.name, count: (c) => c.count, lastAt: (c) => c.lastAt })
        : prev.companies,
      people: section === "people" && resortSection
        ? sortSidebarItems(prev.people ?? [], { mode: order.sort.people, customOrder: order.customOrder.people, key: (p) => p.key, name: (p) => p.name, count: (p) => p.count, lastAt: (p) => p.lastAt })
        : prev.people,
      tags: section === "tags" && resortSection
        ? sortSidebarItems(prev.tags ?? [], { mode: order.sort.tags, customOrder: order.customOrder.tags, key: (t) => t.name, name: (t) => t.name, count: (t) => t.count, lastAt: (t) => t.lastAt })
        : prev.tags,
    };
  }, []);

  const refreshSidebarOrder = useCallback((fallbackMessage?: string) => {
    void load().catch(() => {
      if (pendingSectionSeq.current.size > 0) {
        setSidebarOrderError({
          message: fallbackMessage || "Não foi possível atualizar a ordem da barra lateral.",
          retryable: true,
        });
      }
    });
  }, [load]);

  /** Hide or show companies/people in the sidebar, then reload so Swift's
   *  capped lists fill the gap (or take the shown item back). */
  const handleSetHidden = useCallback((section: HideableSection, keys: string[], hidden: boolean) => {
    setSidebarOrderError(null);
    void call("org.setHidden", { section, keys, hidden }).then(
      () => load().catch(() => {}),
      (e: unknown) => setSidebarOrderError({ message: e instanceof Error ? e.message : "Não foi possível atualizar a barra lateral." }),
    );
  }, [load]);

  const allCompaniesRef = useRef<CompanySummary[]>([]);
  const canonicalCompanyKeyFor = useCallback((list: readonly CompanySummary[]) => {
    return (raw: string): string => {
      const trimmed = raw.trim().toLowerCase();
      if (!trimmed) return "";
      const bare = trimmed.startsWith("co_dom_") ? trimmed.slice(7) : trimmed;
      const hit = list.find(
        (c) =>
          (c.id ?? "").toLowerCase() === trimmed ||
          c.domain.toLowerCase() === trimmed ||
          c.domain.toLowerCase() === bare ||
          `co_dom_${c.domain.toLowerCase()}` === trimmed ||
          Boolean(c.domains?.some((d) => {
            const dl = d.toLowerCase();
            return dl === trimmed || dl === bare || `co_dom_${dl}` === trimmed;
          })),
      );
      return hit ? (hit.id || hit.domain).toLowerCase() : bare;
    };
  }, []);

  const handleSidebarOrderChange = useCallback((update: { section: SidebarSection; sort?: SidebarSortMode; order?: string[] }) => {
    // Invalidate any in-flight snapshot started before this mutation so it
    // cannot overwrite the new sort/order when it lands.
    const mutationSeq = ++loadSeq.current;
    sectionMutationSeq.current.set(update.section, mutationSeq);
    setSidebarOrderError(null);
    const isCappedSortSwitch = (update.section === "companies" || update.section === "people") && !update.order;
    if (isCappedSortSwitch) {
      inFlightOrderMutations.current.set(update.section, (inFlightOrderMutations.current.get(update.section) ?? 0) + 1);
      pendingSectionSeq.current.set(update.section, Number.POSITIVE_INFINITY);
      setPendingSortSections(new Set(pendingSectionSeq.current.keys()));
    }
    setSnap((prev) => {
      if (!prev) return prev;
      const canonical = canonicalCompanyKeyFor([...(prev.companies ?? []), ...(prev.hiddenCompanies ?? [])]);
      const nextOrder = applySidebarOrderUpdate(normalizeSidebarOrder(prev.sidebarOrder), update, { canonicalCompanyKey: canonical });
      // Capped sections (companies, people) wait for Swift's authoritative
      // top-N selection when switching sort mode, while explicit drags reorder immediately.
      return applySidebarOrderToSnap(prev, update.section, nextOrder, !isCappedSortSwitch);
    });
    const finishCapped = (errorMessage?: string) => {
      if (!isCappedSortSwitch) return;
      const remaining = (inFlightOrderMutations.current.get(update.section) ?? 1) - 1;
      if (remaining > 0) {
        inFlightOrderMutations.current.set(update.section, remaining);
      } else {
        inFlightOrderMutations.current.delete(update.section);
        pendingSectionSeq.current.set(update.section, loadSeq.current);
      }
      refreshSidebarOrder(errorMessage);
    };
    void call("org.setSidebarOrder", update).then(
      (res) => {
        if (res?.sidebarOrder) {
          confirmedSidebarOrderRef.current.sort[update.section] = res.sidebarOrder.sort[update.section];
          confirmedSidebarOrderRef.current.customOrder[update.section] = [...res.sidebarOrder.customOrder[update.section]];
          if (res.sidebarOrder.hidden) {
            confirmedSidebarOrderRef.current.hidden = normalizeSidebarOrder(res.sidebarOrder).hidden;
          }
        } else {
          confirmedSidebarOrderRef.current = applySidebarOrderUpdate(
            confirmedSidebarOrderRef.current,
            update,
            { canonicalCompanyKey: canonicalCompanyKeyFor(allCompaniesRef.current) },
          );
        }
        if (isCappedSortSwitch) finishCapped();
      },
      (err) => {
        const message = err instanceof Error && err.message ? err.message : "Não foi possível salvar a ordem da barra lateral. Tente de novo.";
        setSidebarOrderError({ message, retryable: false });
        // Restore only the failed section from confirmed state so an
        // in-flight mutation on another section keeps its optimistic preference.
        if (sectionMutationSeq.current.get(update.section) === mutationSeq) {
          const confirmed = normalizeSidebarOrder(confirmedSidebarOrderRef.current);
          setSnap((prev) => {
            if (!prev) return prev;
            const restored = normalizeSidebarOrder(prev.sidebarOrder);
            restored.sort[update.section] = confirmed.sort[update.section];
            restored.customOrder[update.section] = [...confirmed.customOrder[update.section]];
            return applySidebarOrderToSnap(prev, update.section, restored, !isCappedSortSwitch);
          });
        }
        if (isCappedSortSwitch) finishCapped(message);
        else void load().catch(() => undefined);
      },
    );
  }, [applySidebarOrderToSnap, canonicalCompanyKeyFor, load, refreshSidebarOrder]);

  const meetings = useMeetings();
  const liveTools = useLiveTools();
  const openLiveSettings = (anchor: LiveSettingsAnchor) => openSettings(anchor === "sec-local-only" ? "privacy" : "live", { anchor });
  const live = meetings.data?.live;
  const liveOn = !!live && live.phase !== "saved" && live.phase !== "error";

  const apps = useMemo<AppSummary[]>(() => {
    const map = new Map<string, AppSummary>();
    for (const it of snap?.items ?? []) {
      const source = { bundleId: it.bundleId, url: it.url, appName: it.appName };
      const name = displayName(source);
      if (!name) continue;
      const key = name.toLowerCase();
      const prev = map.get(key);
      if (prev) prev.count += 1;
      else map.set(key, { key, name, count: 1, source });
    }
    return [...map.values()].sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
  }, [snap]);

  // Hiding only tidies the sidebar: meeting chips, search and open views still
  // know hidden companies and people.
  const allCompanies = useMemo(
    () => [...(snap?.companies ?? []), ...(snap?.hiddenCompanies ?? [])],
    [snap?.companies, snap?.hiddenCompanies],
  );
  allCompaniesRef.current = allCompanies;
  const allPeople = useMemo(
    () => [...(snap?.people ?? []), ...(snap?.hiddenPeople ?? [])],
    [snap?.people, snap?.hiddenPeople],
  );

  const scopeCompany = useMemo<CompanySummary | undefined>(() => {
    if (scope.type !== "company") return undefined;
    const target = scope.domain.toLowerCase();
    return allCompanies.find(
      (c) =>
        (c.id ?? "").toLowerCase() === target ||
        c.domain.toLowerCase() === target ||
        Boolean(c.domains?.some((d) => d.toLowerCase() === target))
    );
  }, [allCompanies, scope]);

  const folders = useMemo(() => snap?.folders ?? [], [snap?.folders]);
  const templates = snap?.templates ?? [];
  const rules = useMemo(() => snap?.rules ?? [], [snap?.rules]);
  const liveFolderIds = useMemo(() => new Set(folders.map((f) => f.id)), [folders]);
  const groupedCompanies = useMemo(
    () => groupCompaniesByProject(snap?.companies ?? [], rules, folders),
    [snap?.companies, rules, folders],
  );
  const selfEmailSet = useMemo(() => new Set((snap?.selfEmails ?? []).map((e) => e.toLowerCase())), [snap?.selfEmails]);
  const { sidebarFolders, projectMeetingsTotal } = useMemo(() => {
    const items = snap?.items ?? [];
    const uniqueIds = new Set<string>();
    let extraFromBackend = 0;
    const nextFolders = folders.map((f) => {
      const matched = getProjectMeetings({
        folderId: f.id,
        items,
        rules,
        companies: allCompanies,
        selfEmails: selfEmailSet,
      });
      for (const it of matched) uniqueIds.add(it.id);
      const count = Math.max(f.count, matched.length);
      if (f.count > matched.length) extraFromBackend += f.count - matched.length;
      return { ...f, count };
    });
    return {
      sidebarFolders: nextFolders,
      projectMeetingsTotal: uniqueIds.size + extraFromBackend,
    };
  }, [folders, snap?.items, rules, allCompanies, selfEmailSet]);
  const projectMeetingIds = useMemo(() => {
    if (scope.type !== "folder") return null;
    return new Set(
      getProjectMeetings({
        folderId: scope.id,
        items: snap?.items ?? [],
        rules,
        companies: allCompanies,
        selfEmails: selfEmailSet,
      }).map((it) => it.id),
    );
  }, [scope, snap?.items, rules, allCompanies, selfEmailSet]);

  // Typing in the search stays instant: the list catches up when the keys stop. And the list is
  // regrouped twice a minute, not at every second the recording clock ticks.
  const listQuery = useDeferredValue(query);
  const listNow = Math.floor(meetings.now / 30_000) * 30_000;
  // What was said inside meetings and older dictations is searched by the app itself (the list
  // only carries titles and a preview): ids of the items whose content has the words typed.
  const [contentHits, setContentHits] = useState<{ query: string; ids: Set<string> } | null>(null);
  useEffect(() => {
    const q = listQuery.trim();
    if (q.length < 2 || tagQuery(q.toLowerCase()) !== null) { setContentHits(null); return; }
    let stale = false;
    const id = setTimeout(() => {
      call("search.content", { query: q }).then(
        (r) => { if (!stale) setContentHits({ query: q, ids: new Set(r.hits.map((h) => h.id)) }); },
        () => undefined,
      );
    }, 180);
    return () => { stale = true; clearTimeout(id); };
  }, [listQuery]);
  const groups = useMemo(() => {
    const q = listQuery.trim().toLowerCase();
    const inContent = contentHits && contentHits.query === listQuery.trim() ? contentHits.ids : null;
    const companyTarget = scope.type === "company" ? scope.domain.toLowerCase() : "";
    const inScope = (i: FeedItem) =>
      scope.type === "all" ||
      (scope.type === "folder" && i.kind === "meeting" && (projectMeetingIds?.has(i.id) ?? false)) ||
      (scope.type === "app" && (displayName({ bundleId: i.bundleId, url: i.url, appName: i.appName })?.toLowerCase() === scope.key)) ||
      (scope.type === "tag" && (i.tags ?? []).includes(scope.name)) ||
      (scope.type === "person" && (i.people ?? []).some((p) => (p.email?.toLowerCase() ?? p.name?.toLowerCase()) === scope.key)) ||
      (scope.type === "company" && i.kind === "meeting" && (
        i.companyIds !== undefined
          ? i.companyIds.some(
              (cid) =>
                cid.toLowerCase() === companyTarget ||
                Boolean(scopeCompany?.id && cid.toLowerCase() === scopeCompany.id.toLowerCase()),
            )
          : (i.people ?? []).some((p) => {
              const d = emailDomain(p.email);
              return Boolean(
                d && (
                  d === companyTarget ||
                  d === scopeCompany?.domain.toLowerCase() ||
                  scopeCompany?.domains?.some((x) => x.toLowerCase() === d)
                )
              );
            })
      ));
    // "#hiring" searches tags only (prefix match); anything else searches everything, tags included.
    const tq = tagQuery(q);
    if (!snap) return [];
    const items = snap.items.filter((i) =>
      inScope(i) && (scope.type === "folder" || filter === "all" || i.kind === filter) &&
      (!q || (tq !== null ? !tq || (i.tags ?? []).some((t) => t.toLowerCase().startsWith(tq)) : (inContent?.has(i.id) ?? false) || i.text.toLowerCase().includes(q) || i.title.toLowerCase().includes(q) || (i.appName ?? "").toLowerCase().includes(q)
        || (displayName({ bundleId: i.bundleId, url: i.url, appName: i.appName }) ?? "").toLowerCase().includes(q)
        || (i.tags ?? []).some((t) => t.toLowerCase().includes(q.replace(/^#/, "")))
        || (i.people ?? []).some((p) => `${p.name ?? ""} ${p.email ?? ""}`.toLowerCase().includes(q))
        || (i.kind === "meeting" && meetingDestination(i, folders, allCompanies).companies.some(
          (c) => c.name.toLowerCase().includes(q) || c.domain.toLowerCase().includes(q)
        )))));
    // One group per local calendar day (key YYYY-MM-DD), sorted by real time, so items that
    // arrive out of order never split "Hoje" into two groups with the same key. On the plain
    // Início feed, today's calendar meetings join the top of "Hoje" and recorded meetings
    // sit above dictations and memos.
    const isHomeAllFeed = scope.type === "all" && filter === "all" && !q;
    return buildFeedGroups({
      items,
      events: isHomeAllFeed ? meetings.data?.events : undefined,
      live: isHomeAllFeed ? live : null,
      nowMs: listNow,
      groupHomeMeetings: isHomeAllFeed,
    });
  }, [snap, filter, listQuery, contentHits, scope, scopeCompany, projectMeetingIds, folders, allCompanies, meetings.data?.events, live, listNow]);

  const toggleProjectFolderExpand = useCallback((folderId: string) => {
    setCollapsedProjectFolders((prev) => {
      const next = new Set(prev);
      if (next.has(folderId)) next.delete(folderId);
      else next.add(folderId);
      try {
        localStorage.setItem("resonant.collapsedProjectCompanies.v1", JSON.stringify([...next]));
      } catch {
        // Ignore private-browsing storage failure
      }
      return next;
    });
  }, []);

  const ensureProjectFolderExpanded = useCallback((folderId: string) => {
    setCollapsedProjectFolders((prev) => {
      if (!prev.has(folderId)) return prev;
      const next = new Set(prev);
      next.delete(folderId);
      try {
        localStorage.setItem("resonant.collapsedProjectCompanies.v1", JSON.stringify([...next]));
      } catch {
        // Ignore private-browsing storage failure
      }
      return next;
    });
  }, []);

  const flashSidebarRuleNotice = useCallback((notice: { message: string; undo?: EntityRuleUndo | null }) => {
    const noticeId = ++sidebarRuleNoticeIdRef.current;
    if (sidebarRuleTimerRef.current !== null) {
      window.clearTimeout(sidebarRuleTimerRef.current);
      sidebarRuleTimerRef.current = null;
    }
    setSidebarRuleNotice({ id: noticeId, ...notice });
    sidebarRuleTimerRef.current = window.setTimeout(() => {
      sidebarRuleTimerRef.current = null;
      setSidebarRuleNotice((prev) => (prev?.id === noticeId ? null : prev));
    }, 12_000);
  }, []);

  const handleUndoSidebarRuleNotice = useCallback(async () => {
    const noticeId = sidebarRuleNotice?.id;
    const undo = sidebarRuleNotice?.undo;
    if (!undo || noticeId === undefined || sidebarRuleNotice?.undoBusy) return;
    setSidebarRuleNotice((prev) => (prev && prev.id === noticeId ? { ...prev, undoBusy: true } : prev));
    try {
      const res = await call("org.undoEntityRule", undo);
      await load();
      if (sidebarRuleNoticeIdRef.current !== noticeId) return;
      if (res.changed === false) {
        flashSidebarRuleNotice({ message: "Não foi possível desfazer: a organização mudou desde então." });
      } else {
        setSidebarRuleNotice((prev) => (prev?.id === noticeId ? null : prev));
        if (sidebarRuleTimerRef.current !== null) {
          window.clearTimeout(sidebarRuleTimerRef.current);
          sidebarRuleTimerRef.current = null;
        }
      }
    } catch (err) {
      if (sidebarRuleNoticeIdRef.current === noticeId) {
        flashSidebarRuleNotice({ message: err instanceof Error ? err.message : String(err) });
      }
    }
  }, [sidebarRuleNotice, load, flashSidebarRuleNotice]);

  const executeAssignCompanyToProject = useCallback(
    async (
      company: CompanySummary,
      targetFolderId: string | null,
      opts: { applyToExisting?: boolean; skipFutureSmallPrompts?: boolean; maxAffectedCount?: number } = {},
    ) => {
      const cid = canonicalCompanyId(company);
      if (!cid) return;
      const targetFolder = targetFolderId ? folders.find((f) => f.id === targetFolderId) ?? null : null;
      const previousRule = findCompanyProjectRule(company, rules, liveFolderIds);
      const previousFolder = previousRule ? folders.find((f) => f.id === previousRule.folderId) ?? null : null;

      setAssignCompanyBusy(true);
      try {
        const res = await call("org.setEntityRule", {
          kind: "company",
          value: cid,
          folderId: targetFolderId,
          ...(targetFolderId ? { applyToExisting: opts.applyToExisting ?? true } : {}),
          ...(targetFolderId && opts.maxAffectedCount !== undefined ? { maxAffectedCount: opts.maxAffectedCount } : {}),
        });
        if (res.confirmationRequired && targetFolder) {
          const freshSnap = await load();
          const freshItems = freshSnap?.items ?? snap?.items ?? [];
          const freshRules = freshSnap?.rules ?? rules;
          const freshFolders = freshSnap?.folders ?? folders;
          const recomputed = computeCompanyProjectDropImpact({
            company,
            targetFolderId: targetFolder.id,
            items: freshItems,
            rules: freshRules,
            folders: freshFolders,
          });
          const totalAffectedCount = Math.max(recomputed.totalAffectedCount, res.affectedCount ?? 0);
          const finalImpact: CompanyProjectDropImpact = {
            ...recomputed,
            totalAffectedCount,
            isLargeImpact: totalAffectedCount >= LARGE_IMPACT_THRESHOLD,
          };
          const freshPreviousFolder = finalImpact.previousFolderId
            ? freshFolders.find((f) => f.id === finalImpact.previousFolderId) ?? null
            : null;
          const freshTargetFolder = freshFolders.find((f) => f.id === targetFolderId) ?? targetFolder;
          setPendingCompanyAssign({
            company,
            targetFolder: freshTargetFolder,
            previousFolder: freshPreviousFolder,
            impact: finalImpact,
          });
          return;
        }
        if (opts.skipFutureSmallPrompts) {
          setSkipSmallCompanyAssignConfirm(true);
          try {
            localStorage.setItem("resonant.skipSmallCompanyAssignConfirm.v1", "1");
          } catch {
            // Ignore private-browsing storage failure
          }
        }
        if (targetFolderId) {
          ensureProjectFolderExpanded(targetFolderId);
        }
        setPendingCompanyAssign(null);
        await load();

        let message: string;
        if (!targetFolder) {
          message = `${company.name} voltou para Empresas`;
        } else if (opts.applyToExisting === false) {
          message = `${company.name} ${previousFolder ? "movida para" : "adicionada a"} ${targetFolder.name} · só reuniões futuras`;
        } else if ((res.filedCount ?? 0) > 0) {
          const one = res.filedCount === 1;
          const countLabel = one ? "1 reunião" : `${res.filedCount} reuniões`;
          const verb = previousFolder ? (one ? "movida" : "movidas") : (one ? "incluída" : "incluídas");
          message = `${company.name} ${previousFolder ? "movida para" : "adicionada a"} ${targetFolder.name} · ${countLabel} ${verb}`;
        } else {
          message = `${company.name} ${previousFolder ? "movida para" : "adicionada a"} ${targetFolder.name}`;
        }
        flashSidebarRuleNotice({ message, undo: res.ruleUndo ?? null });
      } catch (err) {
        setPendingCompanyAssign(null);
        flashSidebarRuleNotice({ message: err instanceof Error ? err.message : String(err) });
      } finally {
        setAssignCompanyBusy(false);
      }
    },
    [folders, rules, liveFolderIds, snap?.items, ensureProjectFolderExpanded, load, flashSidebarRuleNotice],
  );

  const requestAssignCompanyToProject = useCallback(
    (company: CompanySummary, targetFolderId: string | null) => {
      if (!targetFolderId) {
        void executeAssignCompanyToProject(company, null);
        return;
      }
      const targetFolder = folders.find((f) => f.id === targetFolderId);
      if (!targetFolder) return;
      const existingRule = findCompanyProjectRule(company, rules, liveFolderIds);
      if (existingRule?.folderId === targetFolderId) return;
      const impact = computeCompanyProjectDropImpact({
        company,
        targetFolderId,
        items: snap?.items ?? [],
        rules,
        folders,
      });
      if (!impact.isLargeImpact && skipSmallCompanyAssignConfirm) {
        void executeAssignCompanyToProject(company, targetFolderId, {
          applyToExisting: true,
          maxAffectedCount: LARGE_IMPACT_THRESHOLD - 1,
        });
        return;
      }
      const previousFolder = existingRule ? folders.find((f) => f.id === existingRule.folderId) ?? null : null;
      setPendingCompanyAssign({ company, targetFolder, previousFolder, impact });
    },
    [folders, rules, liveFolderIds, snap?.items, skipSmallCompanyAssignConfirm, executeAssignCompanyToProject],
  );
  const unfiledMeetings = useMemo(
    () => (snap?.items ?? []).filter((it) => isUnfiledRecentMeeting(it)),
    [snap?.items]
  );
  const allTags = snap?.tags ?? [];
  const scopeFolder = scope.type === "folder" ? sidebarFolders.find((f) => f.id === scope.id) : undefined;
  const scopeApp = scope.type === "app" ? apps.find((a) => a.key === scope.key) : undefined;
  const scopeTag = scope.type === "tag" ? allTags.find((t) => t.name === scope.name) : undefined;
  const scopePerson = useMemo<PersonSummary | undefined>(() => {
    if (scope.type !== "person") return undefined;
    const target = scope.key.toLowerCase();
    const found = allPeople.find((p) => p.key.toLowerCase() === target);
    if (found) return found;
    for (const co of allCompanies) {
      const hit = co.members?.find((m) => m.key.toLowerCase() === target);
      if (hit) {
        return {
          key: hit.key,
          name: hit.name,
          email: hit.email,
          domain: hit.domain,
          companyId: co.id || `co_dom_${co.domain}`,
          companyName: co.name,
          viaLink: Boolean(hit.viaLink),
          count: hit.count,
          lastAt: co.lastAt,
        };
      }
    }
    // Every attendee gets a Person page even if not in top people slice.
    for (const it of snap?.items ?? []) {
      if (it.kind !== "meeting") continue;
      for (const p of it.people ?? []) {
        const key = (p.email?.toLowerCase() ?? p.name?.toLowerCase() ?? "").trim();
        if (key === target) {
          return {
            key,
            name: p.name ?? p.email?.split("@")[0] ?? scope.key,
            email: p.email,
            domain: emailDomain(p.email),
            count: 1,
            lastAt: it.date,
          };
        }
      }
    }
    return undefined;
  }, [allPeople, allCompanies, snap?.items, scope]);

  // A deleted project, tag, app, or missing entity falls back to Home.
  useEffect(() => {
    if (!snap) return;
    const pendingCompany =
      scope.type === "company" &&
      pendingCompanyScopeRef.current !== null &&
      pendingCompanyScopeRef.current === scope.domain.toLowerCase();
    if (
      (scope.type === "folder" && !scopeFolder) ||
      (scope.type === "app" && !scopeApp) ||
      (scope.type === "person" && !scopePerson) ||
      (scope.type === "company" && !scopeCompany && !pendingCompany) ||
      (scope.type === "tag" && !scopeTag)
    ) {
      setScopeState({ type: "all" });
      if (view === "project" || view === "company" || view === "person") setView("feed");
    }
  }, [snap, scope, view, scopeFolder, scopeApp, scopePerson, scopeCompany, scopeTag]);

  const toggleSectionCollapse = (sectionId: string) => {
    collapsedInitializedRef.current = true;
    setCollapsedSections((prev) => {
      const next = new Set(prev);
      if (next.has(sectionId)) next.delete(sectionId);
      else next.add(sectionId);
      const list = [...next];
      try {
        localStorage.setItem("resonant.sidebar.collapsed", JSON.stringify(list));
        localStorage.setItem("resonant.sidebar.collapsed.set", "1");
      } catch {
        // ignore storage failure
      }
      void call("ui.setSidebarPrefs", { collapsedSections: list }).catch(() => undefined);
      return next;
    });
  };

  const setAllSectionsCollapsed = (collapsed: boolean) => {
    collapsedInitializedRef.current = true;
    const list = collapsed ? ["projects", "companies", "people", "tags"] : [];
    setCollapsedSections(new Set(list));
    try {
      localStorage.setItem("resonant.sidebar.collapsed", JSON.stringify(list));
      localStorage.setItem("resonant.sidebar.collapsed.set", "1");
    } catch {
      // ignore storage failure
    }
    void call("ui.setSidebarPrefs", { collapsedSections: list }).catch(() => undefined);
  };

  const setShortcutVisible = (key: FeedKind, visible: boolean) => {
    if (!visible && view === "feed" && scope.type === "all" && filter === key) {
      setPinnedHiddenShortcut(key);
    } else if (visible && pinnedHiddenShortcut === key) {
      setPinnedHiddenShortcut(null);
    }
    setHiddenShortcuts((prev) => {
      const next = visible
        ? prev.filter((x) => x !== key)
        : [...new Set([...prev.filter((x) => x !== "home"), key])];
      try { localStorage.setItem("resonant.sidebar.hiddenShortcuts", JSON.stringify(next)); } catch {}
      void call("ui.setSidebarPrefs", { hiddenShortcuts: next }).catch(() => undefined);
      return next;
    });
  };

  useEffect(() => {
    if (pinnedHiddenShortcut && (view !== "feed" || scope.type !== "all" || filter !== pinnedHiddenShortcut)) {
      setPinnedHiddenShortcut(null);
    }
  }, [pinnedHiddenShortcut, view, scope, filter]);

  const createProjectFromTemplate = async (t: ProjectTemplateSummary, itemId?: string) => {
    await call("org.createFolder", {
      name: t.name,
      templateId: t.id,
      origin: "template",
      ...(itemId ? { itemId } : {}),
    });
  };

  const askAboutItems = (matches: FeedItem[]) => {
    const withTranscript = matches.find((it) => it.kind === "meeting" && it.hasTranscript);
    if (withTranscript) {
      openMeeting(withTranscript.id, "transcript");
      requestAnimationFrame(() => requestAnimationFrame(() => window.dispatchEvent(new CustomEvent("resonant:focus-ask"))));
    } else if (matches[0]) {
      openMeeting(matches[0].id, "notes");
    } else {
      setCmdkOpen(true);
    }
  };

  const showInSidebarSubmenu = (): MenuEntry => ({
    type: "submenu",
    label: "Mostrar na barra lateral",
    entries: [
      { type: "checkbox", label: "Início", checked: true, disabled: true, onCheckedChange: () => undefined },
      ...(
        [
          ["dictation", "Ditados"],
          ...(showCommands ? ([["command", "Comandos"]] as [FeedKind, string][]) : []),
          ["meeting", "Reuniões"],
          ["memo", "Memos"],
        ] as [FeedKind, string][]
      ).map(([k, label]) => ({
        type: "checkbox" as const,
        label,
        checked: !hiddenShortcuts.includes(k),
        onCheckedChange: (checked: boolean) => setShortcutVisible(k, checked),
      })),
    ],
  });

  const companyMenuSpec = (co: CompanySummary, opts?: { inSidebar?: boolean }): MenuSpec => {
    const cid = co.id || `co_dom_${co.domain}`;
    const sidebarKey = co.id || co.domain;
    const existingRule = findCompanyProjectRule(co, rules, liveFolderIds);
    return {
      entries: [
        { type: "item", label: "Abrir", onSelect: () => setScope({ type: "company", domain: cid }) },
        {
          type: "item",
          label: `Perguntar sobre ${co.name}…`,
          icon: <Icons.chat />,
          onSelect: () => askAboutItems((snap?.items ?? []).filter((it) => (it.companyIds ?? []).includes(cid))),
        },
        { type: "separator" },
        {
          type: "item",
          label: "Vincular pessoa…",
          icon: <Icons.plus />,
          onSelect: () => {
            setPendingCompanyAction({ companyId: cid, action: "link-person" });
            setScope({ type: "company", domain: cid });
          },
        },
        {
          type: "item",
          label: "Adicionar domínio…",
          onSelect: () => {
            setPendingCompanyAction({ companyId: cid, action: "add-domain" });
            setScope({ type: "company", domain: cid });
          },
        },
        {
          type: "submenu",
          label: "Sempre incluir em",
          icon: <Icons.folder />,
          entries: [
            {
              type: "radio",
              value: existingRule?.folderId ?? "",
              onValueChange: (folderId) => {
                requestAssignCompanyToProject(co, folderId || null);
              },
              options: [
                ...folders.map((f) => ({ value: f.id, label: f.name })),
                { value: "", label: "Nenhum" },
              ],
            },
          ],
        },
        ...(companiesCount() > 1 ? [{ type: "item" as const, label: "Mesclar com…", onSelect: () => setMergingCompany(co) }] : []),
        ...(co.domain
          ? [
              { type: "separator" as const },
              { type: "item" as const, label: "Copiar domínio", icon: <Icons.copy />, onSelect: () => { void call("clipboard.write", { text: co.domain }); } },
            ]
          : []),
        { type: "separator" },
        opts?.inSidebar
          ? { type: "item", label: `Ocultar ${co.name}`, icon: <Icons.eyeOff />, onSelect: () => handleSetHidden("companies", [sidebarKey], true) }
          : { type: "item", label: "Ocultar empresa", onSelect: () => { void call("org.hideEntity", { kind: "company", key: cid, hidden: true }); } },
      ],
    };
  };

  function companiesCount() {
    return allCompanies.length;
  }

  const personMenuSpec = (person: PersonSummary, speakerKey?: string, opts?: { inSidebar?: boolean }): MenuSpec => {
    const email = person.email ?? person.key;
    const normEmail = email.toLowerCase();
    const existingRule = person.email
      ? rules.find((r) => r.kind === "person" && r.value.toLowerCase() === person.email!.toLowerCase())
      : undefined;
    return {
      entries: [
        { type: "item", label: "Abrir", onSelect: () => setScope({ type: "person", key: person.key }) },
        ...(speakerKey
          ? [
              {
                type: "item" as const,
                label: "Renomear participante nesta reunião…",
                onSelect: () => {
                  window.dispatchEvent(new CustomEvent("resonant:rename-speaker", { detail: { key: speakerKey, label: person.name } }));
                },
              },
            ]
          : []),
        {
          type: "item",
          label: `Perguntar sobre ${person.name}…`,
          icon: <Icons.chat />,
          onSelect: () =>
            askAboutItems(
              (snap?.items ?? []).filter((it) =>
                (it.people ?? []).some((p) => (p.email?.toLowerCase() ?? p.name?.toLowerCase()) === person.key.toLowerCase())
              )
            ),
        },
        ...(person.email
          ? [{ type: "item" as const, label: "Copiar e-mail", icon: <Icons.copy />, onSelect: () => { void call("clipboard.write", { text: person.email! }); } }]
          : []),
        { type: "separator" },
        ...(person.email
          ? [
              {
                type: "submenu" as const,
                label: "Definir empresa",
                entries: [
                  {
                    type: "radio" as const,
                    value: person.companyId ?? "",
                    onValueChange: (cid: string) => {
                      const chosen = allCompanies.find((c) => (c.id || `co_dom_${c.domain}`) === cid);
                      void call("org.setPersonCompany", {
                        email: person.email!,
                        companyId: cid || null,
                        ...(chosen ? { companyName: chosen.name } : {}),
                      });
                    },
                      options: [
                        ...allCompanies.map((c) => ({ value: c.id || `co_dom_${c.domain}`, label: c.name })),
                        { value: "", label: "Sem empresa" },
                      ],
                    },
                    { type: "separator" as const },
                    {
                      type: "item" as const,
                      label: "Nova empresa…",
                      icon: <Icons.plus />,
                      onSelect: () => setCreatingCompanyFor(person),
                    },
                  ],
                },
              {
                type: "submenu" as const,
                label: "Sempre incluir em",
                icon: <Icons.folder />,
                entries: [
                  {
                    type: "radio" as const,
                    value: existingRule?.folderId ?? "",
                    onValueChange: (folderId: string) => {
                      void call("org.setEntityRule", { kind: "person", value: normEmail, folderId: folderId || null });
                    },
                    options: [
                      ...folders.map((f) => ({ value: f.id, label: f.name })),
                      { value: "", label: "Nenhum" },
                    ],
                  },
                ],
              },
              { type: "separator" as const },
              {
                type: "item" as const,
                label: "Sou eu",
                onSelect: () => { void call("org.setSelf", { email: person.email!, isSelf: true }); },
              },
            ]
          : []),
        opts?.inSidebar
          ? { type: "item", label: `Ocultar ${person.name}`, icon: <Icons.eyeOff />, onSelect: () => handleSetHidden("people", [person.key], true) }
          : { type: "item", label: "Ocultar pessoa", onSelect: () => { void call("org.hideEntity", { kind: "person", key: person.key, hidden: true }); } },
      ],
    };
  };

  const rowMenuSpecFor = (it: FeedItem, rowEl?: HTMLElement): MenuSpec => {
    const bot = it.kind === "command" ? commandBot(it, commandTargets ?? undefined) : null;
    const isExpanded = openId === it.id || rowEl?.getAttribute("data-row-open") === "1";
    return buildItemMenuSpec(it, folders, {
      onOpenNotes: (x) => openMeeting(x.id, "notes"),
      onOpenTranscript: (x) => openMeeting(x.id, "transcript"),
      onContinueMeeting: !isWindowsPlatform() && it.kind === "meeting" && it.canContinue !== false && !meetings.recording && live?.phase !== "processing"
        ? (x) => {
            void meetings.continueMeeting(x.id).then((err) => {
              if (err) flashSidebarRuleNotice({ message: err });
            });
          }
        : undefined,
      onAsk: (x) => {
        openMeeting(x.id, "transcript");
        requestAnimationFrame(() => requestAnimationFrame(() => window.dispatchEvent(new CustomEvent("resonant:focus-ask"))));
      },
      onExpandToggle: (x) => setOpenId((cur) => (cur === x.id ? null : x.id)),
      expanded: isExpanded,
      onRunCommand: showCommands && bot ? (x) => {
        const cmdBot = commandBot(x, commandTargets ?? undefined);
        if (cmdBot) {
          void call("commands.run", { prompt: x.text, botId: cmdBot.id, ...(x.folderPath ? { folderPath: x.folderPath } : {}) });
        }
      } : undefined,
      commandBotName: bot?.name,
      onRevealCommandFolder: (path) => { void call("vault.reveal", { path }); },
      onNewFolder: (x) => setNewFolderFor(x),
      onEditTags: (x) => setTagging(x),
      onAutoTag: it.kind === "meeting"
        ? (x) => {
            void enqueueAutoTag(x.id, x.tags ?? [], () => call("org.autoTag", { itemId: x.id })).then((res) => {
              if (res.ok) void load();
            });
          }
        : undefined,
      onDelete: handleDeleteItem,
    });
  };

  const resolveMenu: ResolveContextMenu = (kind, id, el) => {
    const sidebarOrderSnapshot = normalizeSidebarOrder(snap?.sidebarOrder);
    const sortEntriesFor = (section: SidebarSection): MenuEntry[] =>
      sidebarSortMenuEntries(section, sidebarOrderSnapshot, handleSidebarOrderChange, {
        pendingSections: pendingSortSections,
        currentIds:
          section === "folders"
            ? folders.map((f) => f.id)
            : section === "companies"
              ? groupedCompanies.ungrouped.map((c) => c.id || c.domain)
              : undefined,
      });

    const hiddenEntriesFor = (section: SidebarSection): MenuEntry[] => {
      if (section === "companies") {
        return sidebarHiddenMenuEntries(
          "Empresas ocultas",
          (snap?.hiddenCompanies ?? []).map((c) => ({ key: c.id || c.domain, name: c.name })),
          (keys) => handleSetHidden("companies", keys, false),
        );
      }
      if (section === "people") {
        return sidebarHiddenMenuEntries(
          "Pessoas ocultas",
          (snap?.hiddenPeople ?? []).map((hp) => ({ key: hp.key, name: hp.name })),
          (keys) => handleSetHidden("people", keys, false),
        );
      }
      return [];
    };

    switch (kind) {
      case "shortcut": {
        if (id === "all") {
          return {
            entries: [
              { type: "item", label: "Abrir", onSelect: () => goTo({ type: "all" }, "all") },
              { type: "separator" },
              showInSidebarSubmenu(),
            ],
          };
        }
        if (id !== "dictation" && id !== "meeting" && id !== "memo" && !(id === "command" && showCommands)) return null;
        const fkind: FeedKind = id;
        const settingsInfo = FILTER_SETTINGS[fkind];
        return {
          entries: [
            { type: "item", label: "Abrir", onSelect: () => goTo({ type: "all" }, fkind) },
            ...(fkind === "meeting"
              ? [{ type: "item" as const, label: "Gravar uma reunião", onSelect: () => { void meetings.record(); } }]
              : fkind === "memo"
                ? [{ type: "item" as const, label: "Gravar um memo", onSelect: () => { void call("memo.record"); } }]
                : []),
            { type: "item" as const, label: `${settingsInfo.label}…`, onSelect: () => openSettings(settingsInfo.page) },
            { type: "separator" },
            { type: "item", label: "Ocultar da barra lateral", onSelect: () => setShortcutVisible(fkind, false) },
            showInSidebarSubmenu(),
          ],
        };
      }
      case "sidebar":
        return {
          entries: [
            { type: "item", label: "Novo projeto…", shortcut: byPlatform("⌘⇧N", "Ctrl+Shift+N"), icon: <Icons.plus />, onSelect: () => setNewFolderFor("sidebar") },
            showInSidebarSubmenu(),
            { type: "separator" },
            { type: "item", label: "Expandir todas as seções", onSelect: () => setAllSectionsCollapsed(false) },
            { type: "item", label: "Recolher todas as seções", onSelect: () => setAllSectionsCollapsed(true) },
          ],
        };
      case "sidebar-section": {
        const sec: SidebarSection | null =
          id === "projects"
            ? "folders"
            : id === "companies" || id === "people" || id === "tags"
              ? id
              : null;
        if (!sec) return null;
        const topEntries: MenuEntry[] =
          id === "projects"
            ? [
                { type: "item", label: "Novo projeto…", shortcut: byPlatform("⌘⇧N", "Ctrl+Shift+N"), icon: <Icons.plus />, onSelect: () => setNewFolderFor("sidebar") },
                { type: "separator" },
              ]
            : id === "companies"
              ? [
                  { type: "item", label: "Nova empresa…", icon: <Icons.plus />, onSelect: () => setCreatingCompanyFor("sidebar") },
                  { type: "separator" },
                ]
              : [];
        return {
          entries: [
            ...topEntries,
            ...sortEntriesFor(sec),
            ...hiddenEntriesFor(sec),
            { type: "separator" },
            { type: "item", label: collapsedSections.has(id) ? "Expandir seção" : "Recolher seção", onSelect: () => toggleSectionCollapse(id) },
          ],
        };
      }
      case "project": {
        const folder = folders.find((f) => f.id === id);
        if (!folder) return null;
        const base = buildProjectMenuSpec(folder, {
          onOpen: (fo) => setScope({ type: "folder", id: fo.id }),
          onRename: (fo) => setRenaming(fo),
          onRules: (fo) => setRulesFolder(fo),
          onDelete: (fo) => setDeleting(fo),
        });
        return el.closest(".side, .nav-sec")
          ? { entries: [...base.entries, { type: "separator" }, ...sortEntriesFor("folders")] }
          : base;
      }
      case "company": {
        const co = allCompanies.find(
          (c) => (c.id || c.domain) === id || c.domain === id || (c.id || `co_dom_${c.domain}`) === id,
        );
        if (!co) return null;
        const inSidebar = Boolean(el.closest(".side, .nav-sec"));
        const base = companyMenuSpec(co, { inSidebar });
        return inSidebar
          ? { entries: [...base.entries, { type: "separator" }, ...sortEntriesFor("companies"), ...hiddenEntriesFor("companies")] }
          : base;
      }
      case "person": {
        let p = allPeople.find((x) => x.key.toLowerCase() === id.toLowerCase());
        if (!p) {
          for (const co of allCompanies) {
            const hit = co.members?.find((m) => m.key.toLowerCase() === id.toLowerCase());
            if (hit) {
              p = {
                key: hit.key,
                name: hit.name,
                email: hit.email,
                domain: hit.domain,
                companyId: co.id || `co_dom_${co.domain}`,
                companyName: co.name,
                viaLink: Boolean(hit.viaLink),
                count: hit.count,
                lastAt: co.lastAt,
              };
              break;
            }
          }
        }
        if (!p) {
          for (const it of snap?.items ?? []) {
            const matched = (it.people ?? []).find((x) => (x.email?.toLowerCase() ?? x.name?.toLowerCase() ?? "") === id.toLowerCase());
            if (matched) {
              p = { key: id, name: matched.name ?? matched.email ?? id, email: matched.email, domain: emailDomain(matched.email), count: 1, lastAt: it.date };
              break;
            }
          }
        }
        if (!p) return null;
        const inSidebar = Boolean(el.closest(".side, .nav-sec"));
        const base = personMenuSpec(p, el.getAttribute("data-speaker-key") || undefined, { inSidebar });
        return inSidebar
          ? { entries: [...base.entries, { type: "separator" }, ...sortEntriesFor("people"), ...hiddenEntriesFor("people")] }
          : base;
      }
      case "self-pill":
        return {
          entries: [
            { type: "item", label: "Configurar seus e-mails…", onSelect: () => openSettings("meetings") },
          ],
        };
      case "tag": {
        const t = (snap?.tags ?? []).find((x) => x.name === id);
        if (!t) return null;
        const base: MenuSpec = {
          entries: [
            { type: "item", label: "Abrir", onSelect: () => setScope({ type: "tag", name: t.name }) },
            { type: "item", label: "Renomear…", onSelect: () => setRenamingTag(t) },
            { type: "separator" },
            { type: "item", label: "Excluir etiqueta…", danger: true, onSelect: () => setDeletingTag(t) },
          ],
        };
        return el.closest(".side, .nav-sec")
          ? { entries: [...base.entries, { type: "separator" }, ...sortEntriesFor("tags")] }
          : base;
      }
      case "item": {
        const it = (snap?.items ?? []).find((x) => x.id === id);
        return it ? rowMenuSpecFor(it, el) : null;
      }
      case "turn": {
        const text = el.getAttribute("data-turn-text") ?? "";
        const ts = el.getAttribute("data-turn-time") ?? "";
        const speaker = el.getAttribute("data-turn-speaker") ?? "";
        const [mid] = id.split(":");
        return {
          entries: [
            { type: "item", label: "Copiar fala", icon: <Icons.copy />, onSelect: () => { void call("clipboard.write", { text }); } },
            ...(ts ? [{ type: "item" as const, label: "Copiar horário", onSelect: () => { void call("clipboard.write", { text: ts }); } }] : []),
            {
              type: "item",
              label: "Perguntar sobre este momento…",
              icon: <Icons.chat />,
              onSelect: () => {
                window.dispatchEvent(new CustomEvent("resonant:ask-moment", { detail: { meetingId: mid, speaker, time: ts, text } }));
              },
            },
            ...(meetings.recording
              ? [{ type: "item" as const, label: "Adicionar marcador", icon: <Icons.bookmark />, onSelect: () => { void meetings.bookmark(); } }]
              : []),
          ],
        };
      }
      default:
        return null;
    }
  };

  const nav: [Filter, string, React.FC, number | undefined][] = [
    ["all", "Início", Icons.home, undefined],
    ["dictation", "Ditados", Icons.dictation, snap?.counts.dictation],
    ...(showCommands
      ? ([["command", "Comandos", Icons.command, snap?.counts.command ?? (snap ? snap.items.filter((i) => i.kind === "command").length : undefined)]] as [Filter, string, React.FC, number | undefined][])
      : []),
    ["meeting", "Reuniões", Icons.meeting, snap?.counts.meeting],
    ["memo", "Memos", Icons.memo, snap?.counts.memo],
  ];

  const goTo = (s: Scope, f: Filter = "all") => { setScope(s); setFilter(f); setQuery(""); };
  const openItem = (it: FeedItem) => {
    if (it.kind === "meeting") { openMeeting(it.id); return; }
    setScope({ type: "all" }); setFilter("all"); setQuery(""); setOpenId(it.id);
    // After the list re-renders with the item in it.
    requestAnimationFrame(() => requestAnimationFrame(() => {
      const row = document.querySelector<HTMLElement>(`[data-item-id="${CSS.escape(it.id)}"]`);
      row?.scrollIntoView({ block: "center" });
      row?.querySelector<HTMLElement>(".row-hit")?.focus({ preventScroll: true });
    }));
  };
  // ⌘K: switch the next dictation's language in one step (Auto, then each primed language).
  const primedForPalette = normalizePrimedLanguages(langSettings?.primedLanguages);
  const activeLang = (langSettings?.transcriptionLanguage ?? "auto").trim().toLowerCase() || "auto";
  const languageCommands: Command[] = [
    {
      id: "lang:auto", group: "Actions",
      label: `Idioma do ditado: detectar automaticamente${activeLang === "auto" ? " (atual)" : ""}`,
      icon: <Icons.dictation />, keywords: "idioma língua automático detectar transcrição trocar language auto",
      run: () => setDictationLanguage("auto"),
    },
    ...primedForPalette.map((code): Command => ({
      id: `lang:${code}`, group: "Actions",
      label: `Próximo ditado: ${languageLabel(code)}${activeLang === code ? " (atual)" : ""}`,
      icon: <Icons.dictation />, keywords: `idioma língua preparar trocar transcrição language ${code} ${languageLabel(code)}`,
      run: () => setDictationLanguage(code),
    })),
    ...(primedForPalette.length === 0
      ? [{ id: "lang:setup", group: "Go to" as const, label: "Escolher idiomas do ditado…", icon: <Icons.dictation />, keywords: "idioma língua segundo alemão inglês trocar language", run: () => openSettings("dictation", { anchor: "sec-languages" }) }]
      : []),
  ];
  const commands: Command[] = [];
  {
    const m = meetings;
    const f = m.focus;
    const near = f && (m.focusStatus === "now" || m.focusStatus === "soon");
    if (m.recording) {
      commands.push({ id: "stop", group: "Actions", label: "Parar gravação", icon: <Icons.x />, keywords: "reunião encerrar terminar concluir", run: () => { m.stop(); } });
      commands.push({ id: "pause", group: "Actions", label: live?.paused ? "Retomar gravação" : "Pausar gravação", icon: live?.paused ? <Icons.play /> : <Icons.pause />, keywords: "reunião", run: () => { m.togglePause(); } });
      commands.push({ id: "bookmark", group: "Actions", label: "Marcar este momento", icon: <Icons.bookmark />, keywords: "reunião marcador horário", run: () => { m.bookmark(); } });
      if (near && f.url) commands.push({ id: "join", group: "Actions", label: `Entrar em ${f.title}`, icon: <Icons.meeting />, keywords: "chamada vídeo abrir link", run: () => m.join(f.id) });
    } else if (live?.phase !== "processing") {
      if (near && f.url) commands.push({ id: "join", group: "Actions", label: `Entrar e gravar ${f.title}`, icon: <Icons.meeting />, keywords: "chamada vídeo abrir link reunião iniciar", run: () => { void m.joinAndRecord(f.id); } });
      if (near) commands.push({ id: "record-event", group: "Actions", label: `Gravar ${f.title}`, icon: <Icons.meeting />, keywords: "reunião iniciar", run: () => { m.record(f.id); } });
      commands.push({ id: "record", group: "Actions", label: "Gravar uma reunião agora", icon: <Icons.meeting />, keywords: "iniciar nova reunião rápida", run: () => { m.record(); } });
    }
    if (recording && audioSource === "memo") commands.push({ id: "memo-stop", group: "Actions", label: "Parar memo", icon: <Icons.x />, keywords: "memo nota de voz encerrar", run: () => { void call("memo.stop"); } });
    else if (!recording) commands.push({ id: "memo-record", group: "Actions", label: "Gravar um memo", icon: <Icons.memo />, keywords: "memo nota de voz iniciar rápido", run: () => { void call("memo.record"); } });
    // Ao vivo: the subtitle bar and interpretation, without a trip through Configurações.
    const cap = captionsState(liveTools.captions);
    if (cap === "nomodels") {
      commands.push({ id: "captions:setup", group: "Go to", label: "Legendas ao vivo: baixar os modelos…", icon: <Icons.captions />, keywords: "legendas legenda tradução traduzir soniox chave ao vivo local", run: () => openLiveSettings("sec-captions") });
    } else if (liveTools.captions) {
      const on = liveTools.captions.running;
      commands.push({ id: "captions:toggle", group: "Actions", label: on ? "Parar as legendas" : "Ligar as legendas", icon: <Icons.captions />, keywords: "legendas legenda tradução traduzir soniox ao vivo barra", run: () => { void liveTools.toggleCaptions(); } });
    }
    const itp = interpretState(liveTools.interpret);
    if (itp === "localonly") {
      commands.push({ id: "interpret:local", group: "Go to", label: "Interpretação: desligada pelo modo 100% local…", icon: <Icons.shield />, keywords: "interpretação intérprete traduzir nuvem privacidade local", run: () => openLiveSettings("sec-local-only") });
    } else if (itp !== "blocked" && liveTools.interpret) {
      const on = itp === "on" || itp === "problem";
      commands.push({ id: "interpret:toggle", group: "Actions", label: on ? "Desligar a interpretação" : `Ligar a interpretação (para ${liveTools.interpret.targetName})`, icon: <Icons.interpret />, keywords: "interpretação intérprete interpretar traduzir falar voz tecla elevenlabs", run: () => { void liveTools.setInterpreting(!on); } });
    }
    commands.push({ id: "settings:captions", group: "Go to", label: "Configurações das legendas", icon: <Icons.captions />, keywords: "legendas soniox chave rascunho tamanho texto", run: () => openLiveSettings("sec-captions") });
    commands.push({ id: "settings:interpret", group: "Go to", label: "Configurações da interpretação", icon: <Icons.interpret />, keywords: "interpretação tecla voz elevenlabs vb-cable microfone virtual idioma", run: () => openLiveSettings("sec-interpret") });
    commands.push(
      { id: "new-folder", group: "Actions", label: "Novo projeto", icon: <Icons.plus />, shortcut: byPlatform("⌘⇧N", "Ctrl+Shift+N"), keywords: "criar organizar projeto pasta", run: () => setNewFolderFor("sidebar") },
      { id: "import", group: "Actions", label: "Importar de…", icon: <Icons.download />, keywords: "importar granola otter fireflies", run: () => setImportOpen(true) },
      { id: "sidebar", group: "Actions", label: sidebarInline || drawerOpen ? "Ocultar barra lateral" : "Mostrar barra lateral", icon: <Icons.sidebar />, shortcut: sidebarKey, run: toggleSidebar },
      { id: "settings", group: "Actions", label: "Configurações", icon: <Icons.gear />, keywords: "preferências todas visão geral", run: () => openSettings("general") },
      { id: "settings:general", group: "Actions", label: "Configurações gerais", icon: <Icons.gear />, keywords: "preferências geral inicialização login beta atualizações", run: () => openSettings("general") },
      { id: "settings:dictation", group: "Actions", label: "Configurações de ditado", icon: <Icons.dictation />, keywords: "preferências atalho tecla de ativação microfone", run: () => openSettings("dictation") },
      ...languageCommands,
      { id: "settings:speech-models", group: "Actions", label: "Modelos de fala", icon: <Icons.speech />, keywords: "configurações modelos parakeet nemotron qwen cohere idioma recomendado baixar download transcrição", run: () => openSettings("speech-models") },
      ...(!COMMANDS_HIDDEN
        ? [{ id: "settings:commands", group: "Actions" as const, label: "Configurações de comandos", icon: <Icons.command />, keywords: "comandos de voz agente bot webhook grokbot openclaw claude code cursor pasta roteamento", run: () => openSettings("ai", { anchor: "sec-voice-commands" }) }]
        : []),
      { id: "settings:memos", group: "Actions", label: "Configurações de memos", icon: <Icons.memo />, keywords: "preferências memo atalho", run: () => openSettings("dictation", { anchor: "sec-memos" }) },
      { id: "settings:indicators", group: "Actions", label: "Indicador", icon: <Icons.indicator />, keywords: "configurações microfone gravação indicador pílula vidro orbe cursor ponto borda tela aparência barra de tarefas", run: () => openSettings("indicators") },
      { id: "settings:meetings", group: "Actions", label: "Configurações de reuniões", icon: <Icons.meeting />, keywords: "preferências agenda calendário detectar", run: () => openSettings("meetings") },
      { id: "settings:ai", group: "Actions", label: "Configurações de IA", icon: <Icons.cpu />, keywords: "configurações ia ata modelo motor ollama lm studio local byok chave de api claude codex cli limpeza perguntar", run: () => openSettings("ai") },
      { id: "settings:diagnostics", group: "Actions", label: "Relatório de diagnóstico", icon: <Icons.pulse />, keywords: "configurações diagnóstico logs relatório erro bug", run: () => openSettings("diagnostics") },
      { id: "settings:shortcuts", group: "Actions", label: "Atalhos de teclado", icon: <Icons.command />, keywords: "atalhos teclas teclado ctrl k lista ajuda", run: () => openSettings("general", { anchor: "sec-app-shortcuts" }) },
      { id: "settings:check-setup", group: "Actions", label: "Verificar minha configuração", icon: <Icons.pulse />, keywords: "configurações testar microfone colar", run: () => openSettings("general", { anchor: "sec-check-my-setup" }) },
      { id: "diagnostics", group: "Actions", label: "Exportar relatório de diagnóstico", icon: <Icons.download />, keywords: "logs erro bug", run: () => void call("app.exportDiagnostics").catch((e: unknown) => flashSidebarRuleNotice({ message: e instanceof Error ? e.message : String(e) })) },
    );
    nav.forEach(([key, label, Icon]) => commands.push({ id: `nav:${key}`, group: "Go to", label, icon: <Icon />, run: () => goTo({ type: "all" }, key) }));
    folders.forEach((fo) => commands.push({ id: `folder:${fo.id}`, group: "Go to", label: fo.name, icon: <Icons.folder />, keywords: "projeto pasta", run: () => goTo({ type: "folder", id: fo.id }) }));
    allPeople.forEach((p) => commands.push({ id: `person:${p.key}`, group: "Go to", label: p.name, icon: <Icons.account />, keywords: `pessoa pessoas ${p.email ?? ""}`, run: () => goTo({ type: "person", key: p.key }) }));
    allCompanies.forEach((c) => {
      const cid = c.id || `co_dom_${c.domain}`;
      commands.push({ id: `company:${cid}`, group: "Go to", label: c.name, icon: <Icons.folder />, keywords: `empresa ${c.domain}`, run: () => goTo({ type: "company", domain: cid }) });
    });
    (snap?.tags ?? []).forEach((t) => commands.push({ id: `tag:${t.name}`, group: "Go to", label: `#${t.name}`, icon: <Icons.tag />, keywords: "etiqueta tag", run: () => goTo({ type: "tag", name: t.name }) }));
    commands.push(
      { id: "ai-apps", group: "Go to", label: "Apps de IA", icon: <Icons.mcpLogo />, keywords: "configurações mcp claude codex cursor conectar local ia", run: openAIApps },
      { id: "insights", group: "Go to", label: "Estatísticas", icon: <Icons.insights />, keywords: "estatísticas apps tempo de fala palavras", run: openInsights },
      { id: "vault", group: "Go to", label: "Acervo", icon: <Icons.vault />, keywords: "transcrições arquivo acervo", run: openVault },
      { id: "writing", group: "Go to", label: "Ditado › Escrita", icon: <Icons.pen />, keywords: "polir links inteligentes personalização estilo escrita limpeza pontuação", run: () => openSettings("writing") },
      { id: "privacy", group: "Go to", label: "Privacidade", icon: <Icons.shield />, keywords: "retenção apps excluídos local api áudio gravações 100% offline", run: () => openSettings("privacy") },
      { id: "privacy:reset-learned-memory", group: "Go to", label: "Redefinir memória aprendida", icon: <Icons.shield />, keywords: "personalização limpar redefinir memória hábitos formatação privacidade", run: () => openSettings("dictation", { anchor: "personalization" }) },
      { id: "vocabulary", group: "Go to", label: "Ditado › Vocabulário", icon: <Icons.words />, keywords: "configurações dicionário palavras vocabulário aprender automaticamente aprendidas termos suprimir restaurar", run: () => openSettings("vocabulary") },
      { id: "vocabulary:learned-terms", group: "Go to", label: "Termos aprendidos", icon: <Icons.words />, keywords: "personalização dicionário vocabulário aprendidas com seu uso suprimir desativar restaurar", run: () => openSettings("vocabulary", { anchor: "learned-terms" }) },
      { id: "account", group: "Go to", label: "Backup e importação", icon: <Icons.support />, keywords: "backup acervo exportar importar suporte offline", run: () => openSettings("general", { anchor: "sec-backup-import" }) },
    );
  }
  const mcpActive = Boolean(mcpStatus?.active);
  // The light on the MCP icon: green all connected, yellow an app needs a
  // refresh, red the server doesn't answer. No light when off or unchecked.
  const mcpHealth = mcpStatus?.health ?? (mcpActive ? "unknown" : "off");
  const mcpTip = !mcpActive ? "Conecte o Claude, o Codex e outros apps de IA"
    : mcpHealth === "ok" ? "Apps de IA conectados" : mcpHealth === "warn" ? "Um app de IA precisa ser atualizado" : mcpHealth === "error" ? "A ligação do Entrelinhas com os apps de IA não está respondendo" : "Apps de IA (MCP)";
  const effectiveMicName = activeMicName ?? (meetings.recording ? live?.micName ?? null : null);

  const visibleNav = nav.filter(
    ([key]) =>
      key === "all" ||
      !hiddenShortcuts.includes(key) ||
      key === pinnedHiddenShortcut
  );

  return (
    <AppContextMenuHost resolveMenu={resolveMenu}>
      <div className={"win" + (sidebarInline ? "" : " no-side") + (drawerOpen ? " drawer-open" : "")}>
        {drawerOpen && <div className="drawer-scrim" onClick={() => setDrawerOpen(false)} aria-hidden="true" />}
        <aside className="side" ref={sideRef} aria-label="Barra lateral" {...(!sidebarInline && !drawerOpen ? { inert: true } : {})}>
          <div className="titlebar side-tb" data-drag>
            {onWindows && (
              <span className="win-brand" aria-hidden="true">
                <Mark size={18} />
                <span>Entrelinhas</span>
              </span>
            )}
            <button className="tb-btn" onClick={toggleSidebar} aria-label={drawerOpen ? "Fechar barra lateral" : "Ocultar barra lateral"} title={`${drawerOpen ? "Fechar" : "Ocultar"} barra lateral (${sidebarKey})`}><Icons.sidebar /></button>
          </div>
          {sideMode === "settings" ? (
            <>
              <button type="button" className="side-back" onClick={goHome} title="Voltar ao Início (Esc)">
                <Icons.back />Voltar ao Início
              </button>
              <SettingsSearchField
                value={settingsQuery}
                onChange={setSettingsQuery}
                inputRef={settingsSearchRef}
                onEnter={() => {
                  const hit = firstSettingsMatch(settingsQuery);
                  if (hit) openSettings(hit.page, { anchor: hit.anchor });
                }}
              />
              <div className={"side-scroll side-mode" + (sideAnim ? ` in-${sideAnim}` : "")} key="settings">
                <SettingsSidebarNav
                  query={settingsQuery}
                  current={sidebarPageFor(settingsPage)}
                  onOpen={(pg, anchor) => openSettings(pg, { anchor: anchor ?? null })}
                />
              </div>
            </>
          ) : (
            <>
              <label className="search">
                <Icons.search />
                <input
                  placeholder="Buscar"
                  value={query}
                  onChange={(e) => {
                    const nextQuery = e.target.value;
                    setQuery(nextQuery);
                    if (nextQuery) {
                      if (view !== "feed") setView("feed");
                    } else if (view === "feed") {
                      if (scope.type === "folder") setView("project");
                      else if (scope.type === "company") setView("company");
                      else if (scope.type === "person") setView("person");
                      else if (scope.type === "unfiled") setView("unfiled");
                    }
                  }}
                  aria-label="Buscar em tudo"
                />
                {!query && <button className="search-k" onClick={() => setCmdkOpen(true)} aria-label={`${modShortcut("K")}, abrir menu de comandos`} title={`Menu de comandos (${modShortcut("K")})`}><Keys size="inline" compact keys={[onWindows ? "Ctrl" : "⌘ Command", "K"]} /></button>}
              </label>
              <div className={"side-scroll side-mode" + (sideAnim ? ` in-${sideAnim}` : "")} key="home" data-ctx="sidebar">
                {onWindows && live && live.phase && (
                  <button
                    type="button"
                    className={"side-live" + (live.paused ? " paused" : live.phase === "processing" ? " processing" : live.phase === "saved" ? " saved" : "")}
                    onClick={() => {
                      if (live.meetingId) {
                        openMeeting(live.meetingId, "notes");
                      } else if (live.phase === "recording" || live.phase === "starting" || live.phase === "processing") {
                        // Not on the list until it is saved: the live card is where it is.
                        openMeetingCard();
                      } else {
                        setScope({ type: "all" });
                        setFilter("meeting");
                      }
                    }}
                    data-tip={live.meetingId ? "Abrir a reunião" : live.phase === "detecting" || live.phase === "error" ? "Ver reuniões" : "Ver a gravação"}
                  >
                    <span className="side-live-top">
                      <span className="side-live-dot" aria-hidden="true" />
                      <span>
                        {live.phase === "detecting" ? "Reunião detectada"
                          : live.phase === "starting" ? "Iniciando reunião…"
                          : live.phase === "recording" ? (live.paused ? "Reunião pausada" : "Gravando reunião")
                          : live.phase === "processing" ? "Salvando reunião…"
                          : live.phase === "saved" ? "Reunião salva"
                          : "Problema na reunião"}
                      </span>
                      <span className="side-live-time">
                        {live.phase === "recording" ? liveElapsed(live, meetings.now)
                          : live.phase === "processing" ? (live.processing?.find((p) => p.state === "active")?.title ?? "Processando")
                          : live.phase === "saved" ? "Abrir"
                          : live.phase === "detecting" ? "Iniciar" : ""}
                      </span>
                    </span>
                    <span className="side-live-title">{live.title || live.appName || "Reunião atual"}</span>
                  </button>
                )}
                <nav className="nav" aria-label="Navegar">
                  {visibleNav.map(([key, label, Icon, count]) => (
                    <button
                      key={key}
                      data-ctx="shortcut"
                      data-ctx-id={key}
                      data-tip={key === "command" && commandConnection ? commandSidebarTooltip(commandConnection) : undefined}
                      aria-current={view === "feed" && scope.type === "all" && filter === key ? "page" : undefined}
                      onClick={() => { setScope({ type: "all" }); setFilter(key); }}
                    >
                      <Icon />
                      {onWindows && key === "meeting" && liveOn
                        ? <span className="nav-l">{label}<span className="nav-live-dot" aria-hidden="true" /></span>
                        : label}
                      {count != null && <span className="c">{count}</span>}
                    </button>
                  ))}
                </nav>
                <SidebarLibrary
                  folders={sidebarFolders}
                  projectMeetingCount={projectMeetingsTotal}
                  templates={templates}
                  rules={rules}
                  unfiledCount={unfiledMeetings.length}
                  companies={snap?.companies ?? []}
                  people={snap?.people ?? []}
                  tags={snap?.tags ?? []}
                  scope={scope}
                  setScope={setScope}
                  active={view === "feed" || view === "project" || view === "company" || view === "person" || view === "unfiled"}
                  sidebarOrder={snap?.sidebarOrder}
                  onSidebarOrderChange={handleSidebarOrderChange}
                  pendingSortSections={pendingSortSections}
                  sidebarOrderError={sidebarOrderError}
                  onRetrySidebarOrder={() => refreshSidebarOrder()}
                  onDismissSidebarOrderError={() => setSidebarOrderError(null)}
                  onNewFolder={() => setNewFolderFor("sidebar")}
                  onCreateTemplate={(t) => { void createProjectFromTemplate(t); }}
                  onNewCompany={() => setCreatingCompanyFor("sidebar")}
                  onRename={(f) => setRenaming(f)}
                  onRules={(f) => setRulesFolder(f)}
                  onDelete={(f) => setDeleting(f)}
                  collapsedSections={collapsedSections}
                  onToggleSection={toggleSectionCollapse}
                  collapsedFolders={collapsedProjectFolders}
                  onToggleFolderExpand={toggleProjectFolderExpand}
                  onDropCompanyToFolder={(co, fo) => requestAssignCompanyToProject(co, fo.id)}
                  onDropCompanyToUnassign={(co) => requestAssignCompanyToProject(co, null)}
                  sidebarNotice={
                    sidebarRuleNotice
                      ? {
                          message: sidebarRuleNotice.message,
                          undoBusy: sidebarRuleNotice.undoBusy,
                          onUndo: sidebarRuleNotice.undo ? () => { void handleUndoSidebarRuleNotice(); } : undefined,
                          onDismiss: () => setSidebarRuleNotice(null),
                        }
                      : null
                  }
                  hiddenCompanies={snap?.hiddenCompanies ?? []}
                  hiddenPeople={snap?.hiddenPeople ?? []}
                  onSetHidden={handleSetHidden}
                  onDeleteTag={(t) => setDeletingTag(t)}
                />
              </div>
            </>
          )}
          {/* Utilities: three named rows at the foot, the same in both modes. Settings has this one door
              (plus Ctrl+, and the command menu); the old profile menu repeated it. */}
          <UpdateNotice />
          <nav className="nav side-tools" aria-label="Estatísticas, Acervo e Configurações">
            <SideTool label="Estatísticas" current={view === "insights"} onClick={openInsights}><Icons.insights /></SideTool>
            <SideTool label="Acervo" current={view === "vault"} onClick={openVault}><Icons.vault /></SideTool>
            <SideTool label="Configurações" current={view === "settings"} onClick={() => openSettings(view === "settings" ? settingsPage : "general", { keepDrawer: true })}><Icons.gear /></SideTool>
          </nav>
        </aside>

        <main className="main" {...(drawerOpen ? { inert: true } : {})}>
          <div className="titlebar" data-drag>
            <span className="tb-left">
              {!sidebarInline && <button className="tb-btn" ref={showSidebarRef} onClick={toggleSidebar} aria-label="Mostrar barra lateral" aria-expanded={drawerOpen} title={`Mostrar barra lateral (${sidebarKey})`}><Icons.sidebar /></button>}
              {onWindows && !sidebarInline && (
                <span className="win-brand" aria-hidden="true">
                  <Mark size={18} />
                  <span>Entrelinhas</span>
                </span>
              )}
            </span>
            <MeetingController
              onOpenMeetings={() => { setScope({ type: "all" }); setFilter("meeting"); }}
              audioRecording={recording}
              audioSource={audioSource}
              audioStartedAt={recordingSince}
              micName={effectiveMicName}
              onError={(message) => flashSidebarRuleNotice({ message })}
              liveTools={liveTools}
              onOpenLiveSettings={openLiveSettings}
            />
            <span className="tb-right">
              <LiveToolsButton tools={liveTools} onOpenSettings={openLiveSettings} />
              <button
                className={"mcp-pill" + (mcpActive ? " active" : "")}
                aria-current={view === "settings" && settingsPage === "ai" && settingsAnchor.id === "sec-ai-apps" ? "page" : undefined}
                onClick={() => openAIApps()}
                aria-label={`Apps de IA: ${mcpTip}`}
                data-tip={mcpTip}
              >
                <Icons.mcpLogo size={16} />
                {mcpActive && mcpHealth !== "unknown" && mcpHealth !== "off" && <span className={"mcp-dot h-" + mcpHealth} aria-hidden="true" />}
              </button>
              <WinCaption />
            </span>
          </div>
          <div className="main-body">
            {/* The sidebar shows these notices itself; when it isn't on screen (Configurações, or the
                sidebar hidden and the drawer closed), they appear in the bottom-right corner instead. */}
            {sidebarRuleNotice && (sideMode === "settings" || (!sidebarInline && !drawerOpen)) && (
              <div className="nav-notice nav-notice-float" role="status">
                <span className="nav-notice-t">{sidebarRuleNotice.message}</span>
                {sidebarRuleNotice.undo && (
                  <button type="button" className="nav-notice-btn" disabled={sidebarRuleNotice.undoBusy} onClick={() => { void handleUndoSidebarRuleNotice(); }}>Desfazer</button>
                )}
                <button type="button" className="nav-notice-x" aria-label="Fechar aviso" onClick={() => setSidebarRuleNotice(null)}><Icons.x /></button>
              </div>
            )}
            <div
              className={
                "content" +
                ((view === "meeting" && meetingId) || view === "project" || view === "company" || view === "person" || view === "unfiled" ? " is-meeting" : "")
              }
              ref={mainScroll}
            >
              {view === "settings" ? (
                <div className="sl-shell">
                {(settingsPage === "speech-models" || settingsPage === "vocabulary") && (
                  <SettingsSubviewHeader parentLabel="Ditado" onBack={() => openSettings("dictation")} />
                )}
                {settingsPage === "speech-models" ? <SpeechModelsScreen onOpenLanguages={() => openSettings("dictation", { anchor: "sec-languages" })} />
                : settingsPage === "vocabulary" ? <VocabularyScreen />
                : settingsPage === "ai" ? <AIProcessingScreen onBack={sidebarInline ? undefined : goHome} />
                : settingsPage === "commands" ? <CommandsScreen onBack={sidebarInline ? undefined : goHome} />
                : settingsPage === "indicators" ? <IndicatorsScreen onBack={sidebarInline ? undefined : goHome} initialAnchor={settingsAnchor.id} onOpenLabs={() => openSettings("labs")} />
                : (
                  <SettingsScreen
                    key={settingsPage}
                    page={settingsPage}
                    onBack={sidebarInline ? undefined : goHome}
                    onOpenImport={() => setImportOpen(true)}
                    onNavigate={(pg, anchor) => openSettings(pg, { anchor: anchor ?? null })}
                    onClearedWorkspace={() => {
                      setScope({ type: "all" });
                      setFilter("all");
                      void load();
                    }}
                  />
                )}
                </div>
              ) : view === "insights" ? (
                <InsightsScreen
                  onBack={sidebarInline ? undefined : goHome}
                  onOpenMeetings={() => { setScope({ type: "all" }); setFilter("meeting"); }}
                />
              ) : view === "vault" ? (
                <VaultScreen
                  onOpenImport={() => setImportOpen(true)}
                  onOpenMcp={() => openAIApps()}
                  onOpenSettings={() => openSettings("general")}
                  onOpenPrivacy={() => openSettings("privacy")}
                />
              ) : view === "meeting" && meetingId ? (
                <MeetingDetailScreen
                  id={meetingId}
                  item={snap?.items.find((i) => i.id === meetingId)}
                  folders={folders}
                  projectTemplates={templates}
                  companies={allCompanies}
                  allTags={allTags}
                  selfEmails={selfEmailSet}
                  initialTab={meetingOpenTab}
                  initialQuery={meetingOpenQuery}
                  backLabel={scope.type === "folder" ? scopeFolder?.name ?? "Voltar"
                    : scope.type === "unfiled" ? "Sem projeto"
                    : scope.type === "person" ? scopePerson?.name ?? "Voltar"
                    : scope.type === "app" ? scopeApp?.name ?? "Voltar"
                    : scope.type === "company" ? scopeCompany?.name ?? "Voltar"
                    : scope.type === "tag" ? `#${scope.name}`
                    : filter === "meeting" ? "Reuniões" : "Início"}
                  onBack={closeMeeting}
                  onOpenPerson={(key) => goTo({ type: "person", key })}
                  onOpenScope={goTo}
                  onAutoTagged={load}
                  onNewFolder={(x) => setNewFolderFor(x)}
                  onEditTags={(x) => setTagging(x)}
                  onDelete={handleDeleteItem}
                  onOpenSettings={() => openSettings("meetings")}
                  onOpenAISettings={() => openSettings("ai")}
                />
              ) : view === "project" && scopeFolder ? (
                <ProjectScreen
                  key={scopeFolder.id}
                  folder={scopeFolder}
                  folders={sidebarFolders}
                  rules={rules}
                  companies={allCompanies}
                  sidebarCompanies={snap?.companies ?? []}
                  items={snap?.items ?? []}
                  selfEmails={selfEmailSet}
                  headerMenu={buildProjectMenuSpec(scopeFolder, {
                    onOpen: () => setScope({ type: "folder", id: scopeFolder.id }),
                    onRename: (fo) => setRenaming(fo),
                    onRules: (fo) => setRulesFolder(fo),
                    onDelete: (fo) => setDeleting(fo),
                  })}
                  rowMenuSpec={(it) => rowMenuSpecFor(it)}
                  onBack={goHome}
                  onOpenCompany={(cid) => setScope({ type: "company", domain: cid })}
                  onOpenMeeting={(id, initialTab, initialQuery) => openMeeting(id, initialTab, initialQuery ?? "")}
                  onAsk={(mtgs) => askAboutItems(mtgs)}
                  onAddCompany={(co) => requestAssignCompanyToProject(co, scopeFolder.id)}
                  onRemoveCompany={(co) => requestAssignCompanyToProject(co, null)}
                  onOpenRules={() => setRulesFolder(scopeFolder)}
                />
              ) : view === "company" && scopeCompany ? (
                <CompanyScreen
                  key={scopeCompany.id || `co_dom_${scopeCompany.domain}`}
                  company={scopeCompany}
                  companies={allCompanies}
                  people={allPeople}
                  items={snap?.items ?? []}
                  folders={folders}
                  assignedFolder={(() => {
                    const r = findCompanyProjectRule(scopeCompany, rules, liveFolderIds);
                    return r ? folders.find((f) => f.id === r.folderId) ?? null : null;
                  })()}
                  selfEmails={selfEmailSet}
                  ownDomains={snap?.ownDomains ?? []}
                  headerMenu={companyMenuSpec(scopeCompany)}
                  rowMenuSpec={(it) => rowMenuSpecFor(it)}
                  pendingAction={
                    pendingCompanyAction?.companyId === (scopeCompany.id || `co_dom_${scopeCompany.domain}`)
                      ? pendingCompanyAction.action
                      : null
                  }
                  onClearPendingAction={() => setPendingCompanyAction(null)}
                  onBack={goHome}
                  onOpenPerson={(key) => setScope({ type: "person", key })}
                  onOpenMeeting={(id, initialTab, initialQuery) => openMeeting(id, initialTab, initialQuery ?? "")}
                  onRemoveDomain={(dom) => handleRemoveCompanyDomain(scopeCompany.id || `co_dom_${scopeCompany.domain}`, dom)}
                  onAssignToProject={(folderId) => requestAssignCompanyToProject(scopeCompany, folderId)}
                  onAsk={() => {
                    const cid = scopeCompany.id || `co_dom_${scopeCompany.domain}`;
                    askAboutItems((snap?.items ?? []).filter((it) => (it.companyIds ?? []).includes(cid)));
                  }}
                />
              ) : view === "person" && scopePerson ? (
                <PersonScreen
                  key={scopePerson.key.toLowerCase()}
                  person={scopePerson}
                  allPeople={allPeople}
                  companies={allCompanies}
                  items={snap?.items ?? []}
                  folders={folders}
                  selfEmails={selfEmailSet}
                  headerMenu={personMenuSpec(scopePerson)}
                  rowMenuSpec={(it) => rowMenuSpecFor(it)}
                  onBack={goHome}
                  onOpenPerson={(key) => setScope({ type: "person", key })}
                  onOpenCompany={(cid) => setScope({ type: "company", domain: cid })}
                  onOpenMeeting={(id, initialTab, initialQuery) => openMeeting(id, initialTab, initialQuery ?? "")}
                  onAsk={() => {
                    askAboutItems(
                      (snap?.items ?? []).filter((it) =>
                        (it.people ?? []).some((p) => (p.email?.toLowerCase() ?? p.name?.toLowerCase()) === scopePerson.key.toLowerCase())
                      )
                    );
                  }}
                />
              ) : view === "unfiled" ? (
                <UnfiledScreen
                  meetings={unfiledMeetings}
                  folders={folders}
                  templates={templates}
                  selfEmails={selfEmailSet}
                  rowMenuSpec={(it) => rowMenuSpecFor(it)}
                  onBack={goHome}
                  onOpenMeeting={(id, initialTab, initialQuery) => openMeeting(id, initialTab, initialQuery ?? "")}
                  onNewProjectForItem={(it) => setNewFolderFor(it)}
                />
              ) : (
                <section className="col">
                  {scope.type === "all" ? (
                    <>
                      <span className="eyebrow">{new Date().toLocaleDateString("pt-BR", { weekday: "short", day: "numeric", month: "short" })}</span>
                      {(() => {
                        // A sidebar section (Ditados, Reuniões…) is titled by its name; the greeting stays on Início.
                        const section = filter === "all" ? undefined : nav.find(([f]) => f === filter);
                        if (!section) return <h1>{greeting()}{snap?.firstName ? `, ${snap.firstName}` : ""}.</h1>;
                        const [, label, , count] = section;
                        return <h1>{label}{count !== undefined && <>{" "}<span>{count.toLocaleString("pt-BR")}</span></>}</h1>;
                      })()}
                      {!query && isYoungVault(snap?.counts) && (
                        <HomeWelcome onOpenVault={openVault} />
                      )}
                    </>
                  ) : (
                    <>
                      <span className="eyebrow">{scope.type === "folder" ? "Projeto" : scope.type === "app" ? "App" : "Etiqueta"}</span>
                      <h1>
                        {scope.type === "folder" ? scopeFolder?.name : scope.type === "app" ? scopeApp?.name : `#${scope.type === "tag" ? scope.name : ""}`}{" "}
                        <span>
                          {(() => {
                            const n = groups.reduce((acc, g) => acc + g.items.length, 0);
                            return scope.type === "folder" ? `${n} ${n === 1 ? "reunião" : "reuniões"}` : itemCount(n);
                          })()}
                        </span>
                      </h1>
                      {scope.type === "tag" && <SectionWelcome section="tags" />}
                    </>
                  )}

                  {/* On Windows the sidebar already lists Ditados, Comandos, Reuniões and Memos, so the tabs
                      only repeat it while that sidebar is on screen. They stay for the drawer (narrow window)
                      and inside a tag or an app, where they are the only filter. */}
                  {scope.type !== "folder" && !(onWindows && sidebarInline && scope.type === "all") && (
                    <div className="tabs-bar">
                      <Tabs.Root value={filter} onValueChange={(v) => setFilter(v as Filter)}>
                        <Tabs.List className="tabs">
                          <Tabs.Tab className="tab" value="all">Tudo</Tabs.Tab>
                          <Tabs.Tab className="tab" value="dictation">Ditados</Tabs.Tab>
                          {showCommands && <Tabs.Tab className="tab" value="command">Comandos</Tabs.Tab>}
                          <Tabs.Tab className="tab" value="meeting">Reuniões</Tabs.Tab>
                          <Tabs.Tab className="tab" value="memo">Memos</Tabs.Tab>
                          <Tabs.Indicator className="tab-ind" />
                        </Tabs.List>
                      </Tabs.Root>
                      {filter !== "all" && (
                        <IconTip label={FILTER_SETTINGS[filter].label}>
                          <button type="button" className="tabs-gear" aria-label={FILTER_SETTINGS[filter].label} onClick={() => openSettings(FILTER_SETTINGS[filter].page)}>
                            <Icons.gear />
                          </button>
                        </IconTip>
                      )}
                    </div>
                  )}

                  {!snap && (loadError ? (
                    <div className="empty" role="alert">
                      <div className="empty-action">
                        <span>Não foi possível carregar seus itens ({loadError}).</span>
                        <button type="button" className="btn" onClick={() => { setLoadError(null); load().catch((e: unknown) => setLoadError(errorMessage(e) || "sem detalhe")); }}>Tentar de novo</button>
                      </div>
                    </div>
                  ) : <div className="empty" aria-busy="true">Carregando…</div>)}

                  {snap && groups.length === 0 && (
                    <div className="empty">
                      {query ? <>Nada encontrado para “{query}”.</>
                        : tagQuery(query) !== null ? <>Nenhum item com a etiqueta “{query.trim()}”.</>
                        : scope.type === "folder" ? <>Ainda não há reuniões aqui. Arraste uma reunião ou uma empresa para o projeto na barra lateral, ou escolha o projeto no menu ⋯ da reunião.</>
                        : scope.type === "all" && filter === "meeting" ? (
                          <div className="empty-action">
                            {liveOn && live?.phase !== "detecting" ? (
                              <>
                                <span>{live?.phase === "processing" ? "A reunião está sendo salva e aparece aqui em seguida." : "A reunião em andamento aparece aqui quando você parar a gravação."}</span>
                                <button className="btn s sm" onClick={openMeetingCard}>Ver a gravação</button>
                              </>
                            ) : (
                              <>
                                <span>Nenhuma reunião ainda.</span>
                                {!liveOn && <button className="mc-btn rec" onClick={() => meetings.record()} disabled={meetings.busy}><span className="dot" />Gravar uma reunião</button>}
                              </>
                            )}
                          </div>
                        )
                        : scope.type !== "all" ? <>Nada aqui ainda.</>
                        : filter === "command" ? (
                          <div className="empty-action">
                            <span>Nenhum comando ainda. {hotkey.verb === "Tap" ? "Aperte" : "Segure"} <Keys size="inline" keys={hotkey.commandKeys} /> em qualquer lugar para enviar um comando de voz{commandConnection ? ` para ${commandConnection.name}` : ""}.</span>
                            <button className="btn s sm" type="button" onClick={() => openSettings("commands")}>Configurar comandos de voz</button>
                          </div>
                        )
                        : filter === "memo" ? (
                          <div className="empty-action">
                            {hotkey.memoAvailable
                              ? <span>Nenhum memo ainda. {hotkey.verb === "Tap" ? "Aperte" : "Segure"} <Keys size="inline" keys={hotkey.memoKeys} /> em qualquer lugar e comece a falar.</span>
                              : <span>Nenhum memo ainda. O atalho de memo fica desligado enquanto Ctrl é uma tecla de ativação.</span>}
                            {!recording && <button className="btn s sm" type="button" onClick={() => { void call("memo.record"); }}>Gravar um memo</button>}
                            {!hotkey.memoAvailable && <button className="btn g sm" type="button" onClick={() => openSettings("dictation")}>Escolher outra tecla</button>}
                          </div>
                        )
                        : (
                          <div className="empty-action">
                            <span>Nada aqui ainda. {hotkey.verb === "Tap" ? "Aperte" : "Segure"} <Keys size="inline" keys={[hotkey.trigger]} /> em qualquer lugar e comece a falar.</span>
                            <button className="btn s sm" type="button" onClick={() => openSettings("general", { anchor: "sec-check-my-setup" })}>Testar o ditado</button>
                          </div>
                        )}
                    </div>
                  )}
                  {groups.map((g) => (
                    <HomeFeedGroup
                      key={g.key}
                      group={g}
                      now={meetings.now}
                      live={live}
                      busy={meetings.busy}
                      recording={meetings.recording}
                      liveTools={liveTools}
                      onOpenLiveSettings={openLiveSettings}
                      onJoin={meetings.join}
                      onRecord={(eventId) => { void meetings.record(eventId); }}
                      onContinue={(id) => { void meetings.continueMeeting(id).then((err) => { if (err) flashSidebarRuleNotice({ message: err }); }); }}
                      onOpenMeeting={(id) => openMeeting(id, "notes")}
                      renderRow={(it) => (
                        <Row
                          key={it.id}
                          it={it}
                          open={openId === it.id}
                          onToggle={() => (it.kind === "meeting" ? openMeeting(it.id, "notes") : setOpenId(openId === it.id ? null : it.id))}
                          onOpenTranscript={it.kind === "meeting" ? () => openMeeting(it.id, "transcript") : undefined}
                          onAsk={it.kind === "meeting" && it.hasTranscript ? () => {
                            openMeeting(it.id, "transcript");
                            requestAnimationFrame(() => requestAnimationFrame(() => window.dispatchEvent(new CustomEvent("resonant:focus-ask"))));
                          } : undefined}
                          folders={folders}
                          companies={allCompanies}
                          allTags={allTags}
                          selfEmails={selfEmailSet}
                          showCompanyLabels={scope.type === "folder"}
                          hideFolderId={scope.type === "folder" ? scope.id : undefined}
                          commandTargets={commandTargets ?? undefined}
                          commandsEnabled={showCommands}
                          onOpenScope={goTo}
                          onNewFolder={(x) => setNewFolderFor(x)}
                          onEditTags={(x) => setTagging(x)}
                          onDelete={handleDeleteItem}
                          onAutoTagged={load}
                        />
                      )}
                    />
                  ))}
                  {snap && (snap.olderDictations ?? 0) > 0 && scope.type === "all" && (filter === "all" || filter === "dictation" || filter === "command") && (
                    <div className="feed-more">
                      <button type="button" className="btn" onClick={() => void call("home.loadMoreDictations")}>
                        Carregar ditados mais antigos ({(snap.olderDictations ?? 0).toLocaleString("pt-BR")})
                      </button>
                    </div>
                  )}
                </section>
              )}
            </div>
          </div>
        </main>
      </div>
      <CommandPalette open={cmdkOpen} onOpenChange={setCmdkOpen} commands={commands} items={snap?.items ?? []} onOpenItem={openItem} />
      <FolderNameDialog
        open={newFolderFor !== null}
        onOpenChange={(o) => !o && setNewFolderFor(null)}
        title="Novo projeto"
        submitLabel="Criar projeto"
        onSubmit={(name) => call("org.createFolder", { name, ...(newFolderFor && newFolderFor !== "sidebar" ? { itemId: newFolderFor.id } : {}) })}
      />
      <ImportDialog open={importOpen} onOpenChange={setImportOpen} onImported={load} />
      <FolderNameDialog
        open={renaming !== null}
        onOpenChange={(o) => !o && setRenaming(null)}
        title="Renomear projeto"
        submitLabel="Renomear"
        initial={renaming?.name ?? ""}
        onSubmit={(name) => call("org.renameFolder", { folderId: renaming!.id, name })}
      />
      <DeleteFolderDialog folder={deleting} onOpenChange={(o) => !o && setDeleting(null)} />
      <FilingRulesDialog
        folder={rulesFolder}
        rules={rules}
        templates={templates}
        companies={allCompanies}
        people={allPeople}
        items={snap?.items ?? []}
        onOpenChange={(o) => !o && setRulesFolder(null)}
      />
      <TagRenameDialog tag={renamingTag} onOpenChange={(o) => !o && setRenamingTag(null)} />
      <DeleteTagDialog tag={deletingTag} onOpenChange={(o) => { if (!o) { setDeletingTag(null); void load().catch(() => {}); } }} />
      <NewCompanyDialog
        target={creatingCompanyFor}
        people={allPeople}
        onOpenChange={(o) => !o && setCreatingCompanyFor(null)}
        onCreated={(cid) => { void openCompanyAfterRefresh(cid); }}
      />
      <MergeCompanyDialog
        source={mergingCompany}
        companies={allCompanies}
        onOpenChange={(o) => !o && setMergingCompany(null)}
        onMerged={(intoId) => {
          if (scope.type === "company") void openCompanyAfterRefresh(intoId);
          else void load();
        }}
      />
      <AssignCompanyToProjectDialog
        company={pendingCompanyAssign?.company ?? null}
        targetFolder={pendingCompanyAssign?.targetFolder ?? null}
        previousFolder={pendingCompanyAssign?.previousFolder ?? null}
        impact={pendingCompanyAssign?.impact ?? null}
        busy={assignCompanyBusy}
        onConfirm={(opts) => {
          if (!pendingCompanyAssign) return;
          void executeAssignCompanyToProject(
            pendingCompanyAssign.company,
            pendingCompanyAssign.targetFolder.id,
            opts.applyToExisting && !pendingCompanyAssign.impact.isLargeImpact
              ? { ...opts, maxAffectedCount: LARGE_IMPACT_THRESHOLD - 1 }
              : opts,
          );
        }}
        onCancel={() => setPendingCompanyAssign(null)}
      />
      <DeleteItemDialog
        item={deletingItem}
        onOpenChange={(o) => !o && setDeletingItem(null)}
        onConfirm={(it) => {
          if (openId === it.id) setOpenId(null);
          if (view === "meeting" && meetingId === it.id) closeMeeting();
          deleteWithUndo(it);
        }}
      />
      <TagDialog
        item={tagging ? snap?.items.find((i) => i.id === tagging.id) ?? tagging : null}
        allTags={snap?.tags ?? []}
        onChanged={load}
        onOpenChange={(o) => !o && setTagging(null)}
      />
    </AppContextMenuHost>
  );
}
