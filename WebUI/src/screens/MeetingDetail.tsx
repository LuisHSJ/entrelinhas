import { Fragment, useCallback, useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { Tabs } from "@base-ui/react/tabs";
import { Menu } from "@base-ui/react/menu";
import {
  call,
  onPush,
  type AskAnswer,
  type AskRecipe,
  type CompanySummary,
  type FeedItem,
  type FolderSummary,
  type MeetingDetail,
  type MeetingTemplateDTO,
  type ProjectTemplateSummary,
  type SpeakerVoiceStatus,
  type TagSummary,
} from "../bridge";
import { AIActivityBanner, AIStatusPill, useAIStatus } from "../components/AIStatusPill";
import { AskTemplatesManager } from "../components/AskTemplatesManager";
import { Icons } from "../components/Icons";
import { notify, reportError } from "../components/AppErrors";
import { MicPicker, Notes } from "../components/MeetingPanel";
import { BrandMark } from "../components/AppLogo";
import { autoStopHeadline, autoStopLeft, liveElapsed, useOptionalMeetings } from "../meetings";
import { PersonFace } from "../components/PersonFace";
import { MenuSpecButton, MenuSpecItems, type MenuEntry } from "../components/ContextMenu";
import { CompanyMark, ItemMenu, MeetingOrganizePopover, type Scope } from "../components/Organize";
import {
  enqueueAutoTag,
  enqueueTagEdit,
  getItemTags,
  meetingDestination,
  meetingTagTip,
  subscribeItemTags,
  type AutoTagFeedback,
} from "../organization";
import "./meeting-detail.css";
import { fileManagerName, isWindowsPlatform } from "../platform";
import { MeetingPlayer, type PlayRequest } from "./MeetingPlayer";

// The meeting page: a compact header (when, how long, on what, merged people &
// organization context), Notes and Transcript as tabs in a scrolling document,
// and a minified floating pill Ask dock centered near the bottom when a
// transcript is present.

type Tab = "notes" | "transcript";

/** After "Refazer": a way back to the ata it replaced, for a few seconds. */
function offerUndoRegenerate(before: MeetingDetail, onRestored: (m: MeetingDetail) => void) {
  if (!before.enhancedNotes?.trim()) return;
  notify({
    text: "Ata refeita.",
    actionLabel: "Desfazer",
    ms: 12000,
    onAction: () => {
      call("meetings.restoreNotes", {
        id: before.id,
        summary: before.summary,
        enhancedNotes: before.enhancedNotes,
        enhancedNotesEngine: before.enhancedNotesEngine ?? null,
        actionItems: before.actionItems,
        templateId: before.templateId ?? null,
      })
        .then(onRestored)
        .catch((e: unknown) => reportError(errorText(e) || "Não foi possível voltar à ata anterior."));
    },
  });
}

/** The notes engine of an ata the user edited (set by `meetings.update`). */
const EDITED_BY_HAND = "Editada por você";
const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");

const dayFmt = new Intl.DateTimeFormat("pt-BR", { weekday: "short", month: "short", day: "numeric" });
const dayYearFmt = new Intl.DateTimeFormat("pt-BR", { weekday: "short", month: "short", day: "numeric", year: "numeric" });
const timeFmt = new Intl.DateTimeFormat("pt-BR", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

/** "Sat, Nov 28", with the year only when it isn't this year. */
const day = (d: Date) => (d.getFullYear() === new Date().getFullYear() ? dayFmt : dayYearFmt).format(d);
/** "1:58 – 2:39 PM": the locale's own range, so the shared AM/PM is said once. */
const timeRange = (a: Date, b: Date | null) => (b && b.getTime() > a.getTime() ? timeFmt.formatRange(a, b) : timeFmt.format(a));
const reducedMotion = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
/** Width of the meeting's scroll area (px) from which the transcript sits beside the ata. */
const SIDE_BY_SIDE_MIN = 1180;
/** Remembers whether the person folded the side transcript away ("0") on wide windows. */
const SIDE_OPEN_KEY = "entrelinhas.meeting.transcriptSide";
const readSideOpen = () => {
  try { return localStorage.getItem(SIDE_OPEN_KEY) !== "0"; } catch { return true; }
};

// What goes with the ata when it is exported. Both start off: the file is usually for someone else.
const EXPORT_WITH_KEY = "entrelinhas.meeting.exportWith";
const readExportWith = () => {
  let saved = "";
  try { saved = localStorage.getItem(EXPORT_WITH_KEY) ?? ""; } catch { /* private mode: not remembered */ }
  return { transcript: saved.includes("transcript"), notes: saved.includes("notes") };
};

// Durations come in fractional seconds ("29.918139"): whole seconds are shown.
export function span(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s}s`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  return m % 60 ? `${h}h ${m % 60}m` : `${h}h`;
}

const stamp = (s: number) => {
  const t = Math.max(0, Math.floor(s));
  const h = Math.floor(t / 3600), m = Math.floor((t % 3600) / 60), sec = t % 60;
  return h ? `${h}:${String(m).padStart(2, "0")}:${String(sec).padStart(2, "0")}` : `${m}:${String(sec).padStart(2, "0")}`;
};

// ── transcript ───────────────────────────────────────────────────────────


/** Start of `enhancedNotesEngine` when the AI failed and the built-in notes stand in (Rust's
 *  `AI_NOTES_FAILED`); the reason follows. */
const AI_NOTES_FAILED = "Mecanismo local embutido — a IA não escreveu esta ata: ";

/** Why the AI did not write this ata, or null when it did (or none was set up). */
export function aiNotesFailure(engine: string | null | undefined): string | null {
  if (!engine || !engine.startsWith(AI_NOTES_FAILED)) return null;
  return engine.slice(AI_NOTES_FAILED.length).trim() || null;
}

export interface Turn { speaker: string; speakerKey?: string | null; time: string | null; text: string; translation?: string }

/** Who the live subtitles' translation is in a meeting transcript (Rust's
 *  `captions::control::MEETING_SPEAKER`). */
export const CAPTIONS_SPEAKER = "Legenda (português)";

/** Puts each subtitle translation under the line it translates (the last line said before it),
 *  instead of as a participant of its own. A transcript of translation alone stays as it is. */
export function foldTranslations(turns: Turn[]): Turn[] {
  if (!turns.some((t) => t.speaker !== CAPTIONS_SPEAKER)) return turns;
  const out: Turn[] = [];
  const early: string[] = [];
  for (const t of turns) {
    if (t.speaker !== CAPTIONS_SPEAKER) {
      out.push({ ...t, translation: early.length ? early.splice(0).join(" ") : t.translation });
      continue;
    }
    const said = out[out.length - 1];
    if (said) said.translation = said.translation ? `${said.translation} ${t.text}` : t.text;
    else early.push(t.text);
  }
  return out;
}

/** Parses "**Speaker** (m:ss) <!-- … -->\nwords" blocks. Imported transcripts
 *  that don't follow it come back as one unlabeled turn per paragraph. */
export function parseTranscript(md: string): Turn[] {
  const turns: Turn[] = [];
  const head = /^\*\*(.+?)\*\*\s*(?:\((\d+:\d{2}(?::\d{2})?)\))?\s*(?:<!--\s*(?:speaker:([^\s>]+))?.*?-->)?\s*$/;
  let cur: Turn | null = null;
  for (const raw of md.split("\n")) {
    const line = raw.trimEnd();
    const m = head.exec(line.trim());
    if (m) {
      if (cur) turns.push(cur);
      cur = { speaker: m[1]!, speakerKey: m[3] ?? null, time: m[2] ?? null, text: "" };
      continue;
    }
    if (!line.trim()) {
      if (cur && cur.speaker === "" && cur.text) { turns.push(cur); cur = null; }
      continue;
    }
    if (!cur) cur = { speaker: "", time: null, text: "" };
    cur.text += (cur.text ? " " : "") + line.trim();
  }
  if (cur && (cur.text || cur.speaker)) turns.push(cur);
  return turns.filter((t) => t.text);
}

/** "m:ss" or "h:mm:ss" to seconds. Rejects invalid minute/second components (>= 60). */
export function turnSeconds(time: string | null): number | null {
  if (!time) return null;
  const parts = time.split(":").map(Number);
  if (parts.length < 2 || parts.length > 3 || parts.some((n) => !Number.isInteger(n) || n < 0)) return null;
  if (parts[parts.length - 1]! >= 60) return null;
  if (parts.length === 3 && parts[1]! >= 60) return null;
  return parts.reduce((acc, n) => acc * 60 + n, 0);
}

// ── markdown renderer (headings, nested lists, checkboxes, lead-ins, stamps) ─

const INLINE_TOKEN_RE = /(\*\*[^*]+\*\*|\*[^*\n]+\*|`[^`]+`|\[\d{1,3}:\d{2}(?::\d{2})?(?:\s*[–—-]\s*\d{1,3}:\d{2}(?::\d{2})?)?\]|\(\d{1,3}:\d{2}(?::\d{2})?\))/g;

/** Inline bold, italic, code, bold lead-ins on list items, and clickable timestamp chips. */
function inline(text: string, onStamp?: (s: number) => void, opts?: { detectLead?: boolean }): ReactNode[] {
  const parts = text.split(INLINE_TOKEN_RE);
  return parts.map((part, i) => {
    if (!part) return <Fragment key={i} />;
    if (part.startsWith("**") && part.endsWith("**") && part.length > 4) {
      const inner = part.slice(2, -2);
      const isLead = Boolean(
        opts?.detectLead &&
        i === 1 &&
        parts[0] === "" &&
        inner.length >= 1 &&
        inner.length <= 45 &&
        (inner.endsWith(":") || /^\s*[:—–-]/.test(parts[2] ?? "")),
      );
      return <b key={i} className={isLead ? "md-lead" : undefined}>{inner}</b>;
    }
    if (part.startsWith("*") && part.endsWith("*") && part.length > 2) {
      return <em key={i}>{part.slice(1, -1)}</em>;
    }
    if (part.startsWith("`") && part.endsWith("`") && part.length > 2) {
      return <code key={i}>{part.slice(1, -1)}</code>;
    }
    const br = /^\[(\d{1,3}:\d{2}(?::\d{2})?)(?:\s*([–—-])\s*(\d{1,3}:\d{2}(?::\d{2})?))?\]$/.exec(part);
    if (br) {
      const startTs = br[1]!;
      const dash = br[2];
      const endTs = br[3];
      const sec = turnSeconds(startTs);
      const endSec = endTs ? turnSeconds(endTs) : 0;
      if (sec != null && (endTs == null || endSec != null)) {
        const display = endTs ? `${startTs}${dash}${endTs}` : startTs;
        return onStamp
          ? <button key={i} type="button" className="md-ts md-stamp" onClick={() => onStamp(sec)} aria-label={`${display}, mostrar na transcrição`}>{display}</button>
          : <span key={i} className="md-ts md-stamp">{display}</span>;
      }
      return <Fragment key={i}>{part}</Fragment>;
    }
    const pr = /^\((\d{1,3}:\d{2}(?::\d{2})?)\)$/.exec(part);
    if (pr) {
      const ts = pr[1]!;
      const sec = turnSeconds(ts);
      if (sec != null) {
        return onStamp
          ? <button key={i} type="button" className="md-ts md-stamp" onClick={() => onStamp(sec)} aria-label={`${ts}, mostrar na transcrição`}>{ts}</button>
          : <span key={i} className="md-ts md-stamp">{ts}</span>;
      }
      return <Fragment key={i}>{part}</Fragment>;
    }
    return <Fragment key={i}>{part}</Fragment>;
  });
}

type SubListGroup = { type: "ul" | "ol"; items: ReactNode[] };
type ListEntry = { key: number; className?: string; content: ReactNode; children: SubListGroup[] };
type ListGroup = { type: "ul" | "ol"; entries: ListEntry[] };

export function Markdown({ text, onStamp, ledeFirst }: { text: string; onStamp?: (s: number) => void; ledeFirst?: boolean }) {
  const blocks: ReactNode[] = [];
  let list: ListGroup | null = null;
  let awaitingLede = false;

  const renderEntry = (entry: ListEntry) => (
    <li key={entry.key} className={entry.className}>
      {entry.content}
      {entry.children.map((sub, si) => (
        sub.type === "ol"
          ? <ol key={si}>{sub.items}</ol>
          : <ul key={si}>{sub.items}</ul>
      ))}
    </li>
  );

  const flush = () => {
    if (!list) return;
    const rendered = list.entries.map(renderEntry);
    blocks.push(
      list.type === "ol"
        ? <ol key={`l${blocks.length}`}>{rendered}</ol>
        : <ul key={`l${blocks.length}`}>{rendered}</ul>,
    );
    list = null;
  };

  text.split("\n").forEach((raw, i) => {
    const indent = raw.match(/^[ \t]*/)?.[0].replace(/\t/g, "  ").length ?? 0;
    const line = raw.trim();
    if (!line) {
      flush();
      return;
    }

    const h = /^(#{1,4})\s+(.*)$/.exec(line);
    if (h) {
      flush();
      const level = h[1]!.length;
      const headingText = h[2]!.trim();
      if (level <= 2) {
        blocks.push(<h2 key={`h${i}`} className="md-h2">{inline(headingText, onStamp)}</h2>);
        awaitingLede = /^(overview|summary|visão geral|resumo)$/i.test(headingText);
      } else {
        blocks.push(<h3 key={`h${i}`} className="md-h3">{inline(headingText, onStamp)}</h3>);
        awaitingLede = false;
      }
      return;
    }

    const box = /^[-*+]\s+\[([ xX])\]\s+(.*)$/.exec(line);
    const ul = !box ? /^[-*+•]\s+(.*)$/.exec(line) : null;
    const ol = !box && !ul ? /^(\d+)[.)]\s+(.*)$/.exec(line) : null;
    if (box || ul || ol) {
      awaitingLede = false;
      const kind: "ul" | "ol" = ol ? "ol" : "ul";
      const entry: ListEntry = box
        ? {
            key: i,
            className: "md-check" + (box[1] !== " " ? " done" : ""),
            content: (
              <>
                <span className="md-box" aria-hidden="true">{box[1] !== " " && <Icons.check />}</span>
                <span>{inline(box[2]!, onStamp, { detectLead: true })}</span>
              </>
            ),
            children: [],
          }
        : ul
          ? { key: i, content: inline(ul[1]!, onStamp, { detectLead: true }), children: [] }
          : { key: i, content: inline(ol![2]!, onStamp, { detectLead: true }), children: [] };

      if (indent >= 2 && list && list.entries.length > 0) {
        const parent = list.entries[list.entries.length - 1]!;
        if (!parent.className?.includes("md-check")) {
          const lastSub = parent.children[parent.children.length - 1];
          const childNode = <li key={entry.key} className={entry.className}>{entry.content}</li>;
          if (lastSub && lastSub.type === kind) {
            lastSub.items.push(childNode);
          } else {
            parent.children.push({ type: kind, items: [childNode] });
          }
          return;
        }
      }

      if (list && list.type !== kind) flush();
      if (!list) list = { type: kind, entries: [] };
      list.entries.push(entry);
      return;
    }

    flush();
    const isLede = Boolean((ledeFirst && blocks.length === 0) || awaitingLede);
    awaitingLede = false;
    blocks.push(
      <p key={`p${i}`} className={isLede ? "md-lede" : undefined}>
        {inline(line, onStamp)}
      </p>,
    );
  });
  flush();
  return <div className="md">{blocks}</div>;
}

function ArrowOut() {
  return <svg className="ico" viewBox="0 0 12 12" width={10} height={10} fill="none" stroke="currentColor" strokeWidth={1.4} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M4 3h5v5M8.5 3.5 3 9" /></svg>;
}

/** A quiet icon button with its name on hover (the page's secondary actions). */
function IconAction({ label, onClick, danger, children }: { label: string; onClick: () => void; danger?: boolean; children: ReactNode }) {
  return (
    <button type="button" className={"md-ia" + (danger ? " danger" : "")} aria-label={label} data-tip={label} onClick={onClick}>{children}</button>
  );
}

interface SpeakerRosterItem {
  key: string;
  label: string;
  state: "confirmed" | "suggested" | "unknown";
  displayName: string | null;
  email: string | null;
  confidence: number | null;
  voiceKnown: boolean;
  reason: string | null;
}

// ── page ─────────────────────────────────────────────────────────────────

export function MeetingDetailScreen({
  id,
  item,
  folders,
  projectTemplates = [],
  companies = [],
  allTags = [],
  selfEmails,
  initialTab,
  initialQuery,
  backLabel,
  onBack,
  onOpenPerson,
  onOpenScope,
  onAutoTagged,
  onNewFolder,
  onEditTags,
  onDelete,
  onOpenSettings,
  onOpenAISettings,
}: {
  id: string;
  /** The feed row, for the folder/tag menu. */
  item: FeedItem | undefined;
  folders: FolderSummary[];
  projectTemplates?: ProjectTemplateSummary[];
  /** Companies in the sidebar: each is an automatic folder of its meetings. */
  companies?: CompanySummary[];
  allTags?: TagSummary[];
  selfEmails?: Set<string>;
  initialTab?: Tab;
  initialQuery?: string;
  /** Open a company, folder or tag (leaves the meeting page). */
  onOpenScope?: (s: Scope) => void;
  /** Tags or folder changed: reload the snapshot. */
  onAutoTagged?: () => void;
  backLabel: string;
  onBack: () => void;
  onOpenPerson: (key: string) => void;
  onNewFolder: (it: FeedItem) => void;
  onEditTags: (it: FeedItem) => void;
  onDelete: (it: FeedItem) => void;
  /** Settings › Meetings. */
  onOpenSettings?: () => void;
  /** Settings › AI & Processing. */
  onOpenAISettings?: () => void;
}) {
  const [m, setM] = useState<MeetingDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>(initialTab ?? "notes");
  const [query, setQuery] = useState(initialQuery ?? "");
  const [ruleOfferState, setRuleOfferState] = useState<{
    companyId: string;
    companyName: string;
    folderId: string;
    folderName: string;
    phase: "ask" | "added";
  } | null>(null);
  const ruleOfferTimer = useRef<number | null>(null);
  const [details, setDetails] = useState(false);
  // A moment to show in the transcript (from an action item, bookmark, note stamp, or answer).
  const [jumpTo, setJumpTo] = useState<number | null>(null);
  const [flash, setFlash] = useState<number | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [notesBusy, setNotesBusy] = useState(false);
  const [editingTitle, setEditingTitle] = useState(false);
  const [titleDraft, setTitleDraft] = useState("");
  const [editingNotes, setEditingNotes] = useState(false);
  const [editingAta, setEditingAta] = useState(false);
  /** The in-app player: where to play from, or null when it is closed. */
  const [playerAt, setPlayerAt] = useState<PlayRequest | null>(null);
  useEffect(() => { setPlayerAt(null); setEditingAta(false); }, [id]);
  const playAt = (sec: number) => setPlayerAt((p) => ({ sec, n: (p?.n ?? 0) + 1 }));
  const [ataDraft, setAtaDraft] = useState("");
  const [userNotesDraft, setUserNotesDraft] = useState("");
  const [postNotesDraft, setPostNotesDraft] = useState("");
  const [busyAction, setBusyAction] = useState(false);
  const [templates, setTemplates] = useState<MeetingTemplateDTO[]>([]);
  const [regenTemplateId, setRegenTemplateId] = useState<string>("");
  const [regenerating, setRegenerating] = useState(false);
  /** "Refazer" asked over an ata edited by hand, waiting for a yes (with the model it asked for). */
  const [confirmRegen, setConfirmRegen] = useState<{ meetingId: string; templateId?: string } | null>(null);
  const [renamingSpeaker, setRenamingSpeaker] = useState<{ key: string; label: string } | null>(null);
  const [speakerDraft, setSpeakerDraft] = useState("");
  const [hoveredSpeaker, setHoveredSpeaker] = useState<string | null>(null);
  const [pinnedSpeaker, setPinnedSpeaker] = useState<string | null>(null);
  const spksRef = useRef<HTMLDivElement>(null);
  const detailSeq = useRef(0);
  const scroller = useRef<HTMLDivElement>(null);
  // On a wide window the transcript sits beside the ata (its own scroll), instead of behind a tab.
  const sideRef = useRef<HTMLElement>(null);
  const [roomy, setRoomy] = useState(false);
  const [sideOpen, setSideOpen] = useState(readSideOpen);
  const [exportWith, setExportWithState] = useState(readExportWith);
  const setExportWith = (next: ReturnType<typeof readExportWith>) => {
    setExportWithState(next);
    const on = [next.transcript && "transcript", next.notes && "notes"].filter(Boolean).join(",");
    try { localStorage.setItem(EXPORT_WITH_KEY, on); } catch { /* private mode: not remembered */ }
  };
  // The error screen and the page are different scroll nodes: watch whichever is on screen.
  const pageShown = !(error && !m);
  useEffect(() => {
    const el = scroller.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver((entries) => {
      for (const e of entries) setRoomy(e.contentRect.width >= SIDE_BY_SIDE_MIN);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [pageShown]);
  const flashTimer = useRef<number | null>(null);
  const detailsId = useId();
  const [autoTagFeedback, setAutoTagFeedback] = useState<AutoTagFeedback | null>(null);
  const [autoTagging, setAutoTagging] = useState(false);
  const [orgError, setOrgError] = useState<string | null>(null);
  const [askRecipes, setAskRecipes] = useState<AskRecipe[]>(ASK_RECIPES);
  const { status: aiStatus } = useAIStatus();
  const meetings = useOptionalMeetings();
  const live = meetings?.data?.live ?? null;
  const isLiveRecording = Boolean(live && (live.phase === "recording" || live.phase === "starting") && live.meetingId === id);
  const isLiveProcessing = Boolean(live?.phase === "processing" && (!live.meetingId || live.meetingId === id));
  const [liveMarked, setLiveMarked] = useState(false);
  useEffect(() => {
    if (!liveMarked) return;
    const t = setTimeout(() => setLiveMarked(false), 1600);
    return () => clearTimeout(t);
  }, [liveMarked]);

  const loadRecipes = useCallback(() => {
    call("meetings.recipes")
      .then((list) => {
        if (Array.isArray(list) && list.length > 0) setAskRecipes(list);
      })
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    call("templates.list").then(setTemplates).catch(() => undefined);
    loadRecipes();
  }, [loadRecipes]);

  const load = useCallback(() => {
    const n = ++detailSeq.current;
    const reqId = id;
    return call("meetings.detail", { id: reqId })
      .then((d) => {
        if (n !== detailSeq.current || d.id !== reqId) return;
        setM(d);
        setRegenTemplateId((prev) => prev || d.templateId || "");
        setError(null);
      })
      .catch((e) => {
        if (n === detailSeq.current) setError(errorText(e));
      });
  }, [id]);

  useEffect(() => {
    if (flashTimer.current != null) { clearTimeout(flashTimer.current); flashTimer.current = null; }
    if (ruleOfferTimer.current != null) { clearTimeout(ruleOfferTimer.current); ruleOfferTimer.current = null; }
    setM(null); setError(null); setTab(initialTab ?? "notes"); setQuery(initialQuery ?? ""); setDetails(false); setFlash(null);
    setEditingTitle(false); setEditingNotes(false); setRenamingSpeaker(null); setHoveredSpeaker(null); setPinnedSpeaker(null);
    setRegenTemplateId(""); setRuleOfferState(null);
    if (scroller.current) scroller.current.scrollTop = 0;
    void load();
    const unsub = onPush((e) => {
      if (e.name === "feed.changed" || e.name === "appleNotes.changed" || e.name === "meeting.changed") {
        void load();
      }
      if (e.name === "meeting.changed") {
        loadRecipes();
      }
    });
    return () => {
      detailSeq.current += 1;
      if (flashTimer.current != null) { clearTimeout(flashTimer.current); flashTimer.current = null; }
      if (ruleOfferTimer.current != null) { clearTimeout(ruleOfferTimer.current); ruleOfferTimer.current = null; }
      unsub();
    };
  }, [load, loadRecipes, initialTab, initialQuery]);

  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(null), 1400);
    return () => clearTimeout(t);
  }, [copied]);

  useEffect(() => {
    if (pinnedSpeaker === null && renamingSpeaker === null && hoveredSpeaker === null) return;
    const onDown = (e: PointerEvent) => {
      if (spksRef.current && !spksRef.current.contains(e.target as Node)) {
        setPinnedSpeaker(null);
        setHoveredSpeaker(null);
        setRenamingSpeaker(null);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setPinnedSpeaker(null);
        setHoveredSpeaker(null);
        setRenamingSpeaker(null);
      }
    };
    document.addEventListener("pointerdown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [pinnedSpeaker, renamingSpeaker, hoveredSpeaker]);

  const [localTags, setLocalTags] = useState<string[]>(() => (item ? getItemTags(item.id, item.tags ?? []) : []));
  const feedbackSeq = useRef(0);

  useEffect(() => {
    if (!item) { setLocalTags([]); return; }
    return subscribeItemTags(item.id, setLocalTags);
  }, [item?.id]);

  useEffect(() => {
    if (!item) { setLocalTags([]); return; }
    setLocalTags(getItemTags(item.id, item.tags ?? []));
  }, [item?.id, item?.tags]);

  useEffect(() => {
    if (!autoTagFeedback) return;
    const t = setTimeout(() => setAutoTagFeedback(null), 2400);
    return () => clearTimeout(t);
  }, [autoTagFeedback]);
  useEffect(() => { setAutoTagFeedback(null); setOrgError(null); }, [id]);

  const reloadOrg = () => onAutoTagged?.();
  const autoTag = async () => {
    if (!item || autoTagging) return;
    setAutoTagging(true);
    setOrgError(null);
    try {
      const res = await enqueueAutoTag(item.id, item.tags ?? [], () => call("org.autoTag", { itemId: item.id }));
      const seq = ++feedbackSeq.current;
      if (!res.ok) { setAutoTagFeedback({ kind: "error", seq }); return; }
      setAutoTagFeedback(res.added.length ? { kind: "added", tags: res.added, seq } : { kind: "none", seq });
      reloadOrg();
    } finally {
      setAutoTagging(false);
    }
  };
  const editItemTags = async (transform: (current: string[]) => string[]) => {
    if (!item) return;
    setOrgError(null);
    const res = await enqueueTagEdit(item.id, item.tags ?? [], transform, (next) => call("org.setTags", { itemId: item.id, tags: next }));
    if (res.ok) {
      if (res.changed) reloadOrg();
    } else {
      setOrgError(errorText(res.error));
    }
  };

  // A meeting with nothing written up yet opens on what was said (unless explicitly opened to Notes or still recording/processing).
  const hasNotes = !!m && !!(m.summary || m.enhancedNotes || m.userNotes || m.postMeetingNotes || m.actionItems.length || m.bookmarks.length);
  useEffect(() => {
    if (!initialTab && m && !hasNotes && !m.isEnhancingNotes && !isLiveProcessing && !isLiveRecording && m.transcript) {
      setTab("transcript");
    }
  }, [initialTab, m, hasNotes, isLiveProcessing, isLiveRecording]);

  const turns = useMemo(() => (m?.transcript ? foldTranslations(parseTranscript(m.transcript)) : []), [m?.transcript]);
  const canSide = roomy && turns.length > 0;
  const sideBySide = canSide && sideOpen;
  // On a wide window the transcript is a column beside the ata, never a tab: folded, it's one
  // labelled button at the right edge. The choice is remembered.
  const setSide = (open: boolean) => {
    setSideOpen(open);
    try { localStorage.setItem(SIDE_OPEN_KEY, open ? "1" : "0"); } catch { /* private mode: not remembered */ }
  };
  const q = query.trim().toLowerCase();
  const shownTurns = useMemo(
    () => (q
      ? turns.filter((t) => t.text.toLowerCase().includes(q) || t.speaker.toLowerCase().includes(q) || (t.translation ?? "").toLowerCase().includes(q))
      : turns),
    [turns, q],
  );
  const speakers = useMemo(() => [...new Set(turns.map((t) => t.speaker).filter(Boolean))], [turns]);
  // Looked up once per turn: an hour of meeting is hundreds of turns.
  const speakerIndex = useMemo(() => new Map(speakers.map((sp, i) => [sp, i])), [speakers]);
  const speakerChips = useMemo(() => {
    const seen = new Map<string, string>();
    const aliases = m?.speakerAliases ?? {};
    for (const t of turns) {
      if (!t.speaker) continue;
      let key = t.speakerKey ?? "";
      if (!key) {
        const entry = Object.entries(aliases).find(([, val]) => val === t.speaker);
        key = entry?.[0] ?? `named:${t.speaker.toLowerCase()}`;
      }
      if (!seen.has(key)) seen.set(key, t.speaker);
    }
    return [...seen.entries()].map(([key, label]) => ({ key, label }));
  }, [turns, m?.speakerAliases]);
  const chipKeyByLabel = useMemo(() => {
    const byLabel = new Map<string, string>();
    for (const ch of speakerChips) if (!byLabel.has(ch.label)) byLabel.set(ch.label, ch.key);
    return byLabel;
  }, [speakerChips]);

  const people = useMemo(
    () => (m ? (m.people.length ? m.people : m.organizer ? [{ name: m.organizer, email: null }] : []) : []),
    [m],
  );

  const speakerRoster = useMemo<SpeakerRosterItem[]>(() => {
    const statusByKey = new Map<string, SpeakerVoiceStatus>(
      (m?.speakerStatuses ?? []).map((st) => [st.speakerKey, st]),
    );
    return speakerChips.map((ch) => {
      const st = statusByKey.get(ch.key);
      const targetName = (st?.displayName ?? ch.label).trim();
      const matchedPerson = people.find(
        (p) =>
          (st?.email && p.email?.toLowerCase() === st.email.toLowerCase()) ||
          (p.name && p.name.toLowerCase() === targetName.toLowerCase()),
      );
      if (st) {
        return {
          key: ch.key,
          label: ch.label,
          state: st.state,
          displayName: st.displayName ?? null,
          email: st.email ?? matchedPerson?.email ?? null,
          confidence: st.confidence ?? null,
          voiceKnown: st.voiceKnown,
          reason: st.reason ?? null,
        };
      }
      const isGeneric = /^(?:speaker|participante|falante|locutor)\s+\d+$/i.test(ch.label.trim());
      return {
        key: ch.key,
        label: ch.label,
        state: isGeneric ? "unknown" : "confirmed",
        displayName: isGeneric ? null : ch.label,
        email: isGeneric ? null : (matchedPerson?.email ?? null),
        confidence: null,
        voiceKnown: false,
        reason: null,
      };
    });
  }, [speakerChips, m?.speakerStatuses, people]);

  const speakerByKey = useMemo(
    () => new Map(speakerRoster.map((sp) => [sp.key, sp])),
    [speakerRoster],
  );

  // Scroll to the turn that holds the moment.
  useEffect(() => {
    if (jumpTo == null || (tab !== "transcript" && !sideBySide) || q) return;
    let idx = -1;
    turns.forEach((t, k) => { const at = turnSeconds(t.time); if (at != null && at <= jumpTo + 1) idx = k; });
    setJumpTo(null);
    if (idx < 0) return;
    requestAnimationFrame(() => {
      const sc = sideBySide ? sideRef.current : scroller.current;
      const el = sc?.querySelector<HTMLElement>(`[data-turn="${idx}"]`);
      if (sc && el) {
        const r = el.getBoundingClientRect(), box = sc.getBoundingClientRect();
        const offset = r.height < sc.clientHeight - 32 ? (sc.clientHeight - r.height) / 2 : 16;
        sc.scrollTo?.({ top: Math.max(0, sc.scrollTop + r.top - box.top - offset), behavior: reducedMotion() ? "auto" : "smooth" });
      }
      setFlash(idx);
      if (flashTimer.current != null) clearTimeout(flashTimer.current);
      flashTimer.current = window.setTimeout(() => {
        flashTimer.current = null;
        setFlash((f) => (f === idx ? null : f));
      }, 1600);
    });
  }, [jumpTo, tab, q, turns, sideBySide]);

  useEffect(() => {
    const onRenameSpeaker = (ev: Event) => {
      const detail = (ev as CustomEvent<{ key: string; label?: string }>).detail;
      if (!detail?.key) return;
      setTab("transcript");
      setPinnedSpeaker(detail.key);
      setRenamingSpeaker({ key: detail.key, label: detail.label ?? "" });
      setSpeakerDraft(detail.label ?? "");
    };
    window.addEventListener("resonant:rename-speaker", onRenameSpeaker);
    return () => window.removeEventListener("resonant:rename-speaker", onRenameSpeaker);
  }, []);

  const showAt = (sec: number) => {
    if (!canSide) setTab("transcript");
    else if (!sideOpen) setSide(true);
    setQuery("");
    setJumpTo(sec);
    // With the player open, a time in the notes also plays from there.
    setPlayerAt((p) => (p ? { sec, n: p.n + 1 } : p));
  };

  const copy = async (what: string, text: string) => {
    const res = await call("clipboard.write", { text }).catch(() => null);
    if (res?.ok) setCopied(what);
  };

  const run = (p: Promise<unknown>) => p.catch((e) => setError(errorText(e)));

  const saveTitle = async () => {
    if (!m || busyAction) { setEditingTitle(false); return; }
    const next = titleDraft.trim();
    if (!next || next === m.title) { setEditingTitle(false); return; }
    setBusyAction(true);
    setError(null);
    try {
      const updated = await call("meetings.update", { id: m.id, customTitle: next });
      setM(updated);
      setEditingTitle(false);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusyAction(false);
    }
  };

  const saveNotes = async () => {
    if (!m || busyAction) return;
    setBusyAction(true);
    setError(null);
    try {
      const updated = await call("meetings.update", {
        id: m.id,
        userNotes: userNotesDraft,
        postMeetingNotes: postNotesDraft,
      });
      setM(updated);
      setEditingNotes(false);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusyAction(false);
    }
  };

  /** The notes ("ata") edited by hand; the task list follows its `- [ ]` items. */
  const saveAta = async () => {
    if (!m || busyAction) return;
    setBusyAction(true);
    setError(null);
    try {
      const updated = await call("meetings.update", { id: m.id, enhancedNotes: ataDraft });
      setM(updated);
      setEditingAta(false);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusyAction(false);
    }
  };

  const toggleActionItem = async (a: MeetingDetail["actionItems"][number]) => {
    if (!m || busyAction) return;
    setBusyAction(true);
    setError(null);
    try {
      const updated = await call("meetings.toggleActionItem", {
        id: m.id,
        actionItemId: a.id,
        text: a.text,
        owner: a.owner,
        due: a.due,
        done: !a.done,
        seconds: a.seconds,
      });
      setM(updated);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusyAction(false);
    }
  };

  // An ata edited by hand is asked about first: "Refazer" writes a new one over it.
  const askToRegenerate = (overrideTemplateId?: string) => {
    if (m?.enhancedNotesEngine === EDITED_BY_HAND) setConfirmRegen({ meetingId: m.id, templateId: overrideTemplateId });
    else void regenerateNotes(overrideTemplateId);
  };
  const regenerateNotes = async (overrideTemplateId?: string) => {
    if (!m || regenerating) return;
    setConfirmRegen(null);
    if (overrideTemplateId !== undefined) setRegenTemplateId(overrideTemplateId);
    setRegenerating(true);
    setError(null);
    const before = m;
    try {
      const updated = await call("meetings.regenerateNotes", {
        id: m.id,
        // Asked by name, "" is the settings' default; untouched, the meeting keeps its own.
        templateId: overrideTemplateId ?? (regenTemplateId || null),
      });
      setM(updated);
      setRegenTemplateId(updated.templateId ?? "");
      offerUndoRegenerate(before, (restored) => {
        setM((cur) => (cur?.id === restored.id ? restored : cur));
        setRegenTemplateId(restored.templateId ?? "");
      });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setRegenerating(false);
    }
  };

  const confirmSpeaker = async (speakerKey: string, label: string) => {
    if (!m || busyAction) return;
    const clean = label.trim();
    if (!clean) return;
    setBusyAction(true);
    setError(null);
    try {
      const updated = await call("meetings.renameSpeaker", {
        id: m.id,
        speakerKey,
        label: clean,
        confirmVoice: true,
      });
      setM(updated);
      setHoveredSpeaker(null);
      setPinnedSpeaker(null);
      setRenamingSpeaker(null);
      setSpeakerDraft("");
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusyAction(false);
    }
  };

  const submitSpeakerRename = async () => {
    if (!m || !renamingSpeaker || busyAction) return;
    const clean = speakerDraft.trim();
    setBusyAction(true);
    setError(null);
    try {
      const updated = await call("meetings.renameSpeaker", {
        id: m.id,
        speakerKey: renamingSpeaker.key,
        label: clean,
        ...(clean ? { confirmVoice: true } : {}),
      });
      setM(updated);
      setRenamingSpeaker(null);
      setPinnedSpeaker(null);
      setHoveredSpeaker(null);
      setSpeakerDraft("");
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusyAction(false);
    }
  };

  const handleAppleNotes = async () => {
    if (!m || notesBusy) return;
    setNotesBusy(true);
    setError(null);
    try {
      if (m.appleNotesSynced) {
        await call("appleNotes.openNote", { id });
      } else {
        const res = await call("appleNotes.syncMeeting", { id });
        if (!res.ok) {
          setError(res.error ?? "Não foi possível fazer backup desta reunião no Apple Notes.");
          return;
        }
        setM((prev) => (prev ? { ...prev, appleNotesSynced: true } : prev));
        setCopied("appleNotes");
      }
    } catch (e) {
      setError(errorText(e));
    } finally {
      setNotesBusy(false);
    }
  };

  if (error && !m) {
    return (
      <section className="md-shell">
        <div className="md-scroll" ref={scroller}>
          <div className="col md-page">
            <div className="md-top">
              <button className="scr-back" type="button" onClick={onBack}><Icons.back />{backLabel}</button>
            </div>
            <div className="scr-err" role="alert"><span>{error}</span><button className="btn g sm" type="button" onClick={load}>Tentar de novo</button></div>
          </div>
        </div>
      </section>
    );
  }

  const start = m ? new Date(m.scheduledStart ?? m.startedAt) : null;
  const recStart = m ? new Date(m.startedAt) : null;
  const recEnd = m?.endedAt ? new Date(m.endedAt) : m && recStart ? new Date(recStart.getTime() + m.durationSeconds * 1000) : null;
  const schedEnd = m?.scheduledEnd ? new Date(m.scheduledEnd) : null;
  const when = m && start ? timeRange(m.scheduledStart ? start : recStart!, schedEnd ?? recEnd) : "";
  const recorded = m && recStart ? timeRange(recStart, recEnd) : "";
  const notesText = m ? [m.summary, m.enhancedNotes, m.userNotes, m.postMeetingNotes].filter(Boolean).join("\n\n") : "";
  const calendar = m ? [m.calendarName, m.calendarAccount && m.calendarAccount !== m.calendarName ? m.calendarAccount : null].filter(Boolean).join(" · ") : "";
  const onWhat = m ? m.appName ?? (m.conferencingURL ? safeHost(m.conferencingURL) : null) : null;
  const hasDetails = !!m && !!(m.location || m.wordCount || m.isRecurring || calendar || m.canOpenInCalendar || m.canOpenInGoogle || (m.scheduledStart && recorded !== when));
  const dest = meetingDestination(item, folders, companies);
  const itemTags = localTags;
  const meetingTagsEnabled = Boolean(m?.meetingTagsEnabled);
  const hasDock = Boolean(m && m.id === id && m.transcript);

  const isRecordingThis = Boolean(meetings?.recording && meetings.data?.live?.meetingId === id);
  const canContinueHere = !isWindowsPlatform()
    && Boolean(m?.canContinue ?? true)
    && !meetings?.recording
    && meetings?.data?.live?.phase !== "processing";
  const handleContinue = async () => {
    if (busyAction || meetings?.busy) return;
    setBusyAction(true);
    setError(null);
    try {
      if (meetings) {
        const err = await meetings.continueMeeting(id);
        if (err) setError(err);
      } else {
        await call("meetings.continue", { meetingId: id });
      }
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusyAction(false);
    }
  };

  // Prints the meeting as its own page (a hidden frame), so the app's layout is not in the way.
  const printMeeting = async () => {
    const res = await call("meetings.export", { id, format: "html", ...exportWith });
    if (!res.html) return;
    const frame = document.createElement("iframe");
    frame.setAttribute("aria-hidden", "true");
    frame.style.cssText = "position:fixed;right:0;bottom:0;width:0;height:0;border:0;visibility:hidden";
    frame.srcdoc = res.html;
    frame.onload = () => {
      const win = frame.contentWindow;
      if (!win) { frame.remove(); return; }
      win.addEventListener("afterprint", () => frame.remove());
      win.focus();
      win.print();
    };
    document.body.appendChild(frame);
  };

  const exportAs = (format: "pdf" | "docx" | "md") => { void run(call("meetings.export", { id, format, ...exportWith })); };
  const hasOwnNotes = Boolean(m?.userNotes?.trim() || m?.postMeetingNotes?.trim() || m?.bookmarks.length);
  const exportEntries: MenuEntry[] = [
    ...(m?.transcript
      ? [{ type: "checkbox" as const, label: "Incluir transcrição", checked: exportWith.transcript, onCheckedChange: (transcript: boolean) => setExportWith({ ...exportWith, transcript }) }]
      : []),
    ...(hasOwnNotes
      ? [{ type: "checkbox" as const, label: "Incluir minhas anotações", checked: exportWith.notes, onCheckedChange: (notes: boolean) => setExportWith({ ...exportWith, notes }) }]
      : []),
    ...(m?.transcript || hasOwnNotes ? [{ type: "separator" as const }] : []),
    { type: "item", label: "PDF, para enviar…", onSelect: () => exportAs("pdf") },
    { type: "item", label: "Word, para editar…", onSelect: () => exportAs("docx") },
    { type: "item", label: "Markdown, para guardar…", onSelect: () => exportAs("md") },
    { type: "separator" },
    { type: "item", label: "Imprimir…", onSelect: () => run(printMeeting()) },
  ];

  const fallbackMoreEntries: MenuEntry[] = m ? [
    ...(m.transcript
      ? [{
          type: "item" as const,
          label: `Mostrar no ${fileManagerName()}`,
          icon: <Icons.folder />,
          onSelect: () => run(call("meetings.revealFile", { id })),
        }]
      : []),
    ...(!isWindowsPlatform()
      ? [{
          type: "item" as const,
          label: copied === "appleNotes" ? "Backup feito no Apple Notes" : m.appleNotesSynced ? "Abrir no Apple Notes" : "Fazer backup no Apple Notes",
          icon: copied === "appleNotes" ? <Icons.check /> : <Icons.note />,
          disabled: notesBusy,
          onSelect: () => { void handleAppleNotes(); },
        }]
      : []),
  ] : [];

  const regenMenuEntries: MenuEntry[] = [
    { type: "label", label: "Modelo de ata" },
    {
      type: "radio",
      value: regenTemplateId,
      options: [
        { value: "", label: "Modelo padrão" },
        ...templates.map((tpl) => ({ value: tpl.id, label: tpl.name })),
      ],
      onValueChange: (v: string) => {
        askToRegenerate(v);
      },
    },
    ...(onOpenAISettings
      ? [
          { type: "separator" as const },
          {
            type: "item" as const,
            label: "Configurações de IA…",
            icon: <Icons.cpu />,
            onSelect: onOpenAISettings,
          },
        ]
      : []),
  ];

  const unmatchedPeople = people.filter((p) => {
    const email = p.email?.toLowerCase();
    const name = p.name?.toLowerCase();
    if (!email && !name) return false;
    return !speakerRoster.some((sp) => {
      if (sp.state === "unknown") return false;
      if (email && sp.email?.toLowerCase() === email) return true;
      const dn = (sp.displayName ?? sp.label).toLowerCase();
      return Boolean(name && dn === name);
    });
  }).slice(0, 4);

  const enhancedHasOverview = Boolean(m?.enhancedNotes && /^\s*#{1,2}\s+(?:overview|summary|visão geral|resumo)\b/i.test(m.enhancedNotes));

  // The transcript's tools and lines: behind the Transcrição tab, or in the side column on a wide window.
  const transcriptTools = m ? (
    <span className="md-tools">
      <label className="md-search">
        <Icons.search />
        <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape" && query) { e.stopPropagation(); setQuery(""); } }} placeholder="Buscar na transcrição" aria-label="Buscar na transcrição" />
        {q && <span className="md-count" aria-live="polite">{shownTurns.length}</span>}
      </label>
      <IconAction
        label={copied === "transcript" ? "Copiada" : "Copiar transcrição"}
        onClick={() => void copy("transcript", turns.map((t) => `${t.speaker ? `${t.speaker}${t.time ? ` (${t.time})` : ""}: ` : ""}${t.text}`).join("\n\n"))}
      >
        {copied === "transcript" ? <Icons.check /> : <Icons.copy />}
      </IconAction>
    </span>
  ) : null;
  const transcriptBody = m ? (
    <>
      {speakerRoster.length > 0 && (
        <div className="md-spks" ref={spksRef} aria-label="Participantes">
          <span className="md-spks-lbl">Participantes</span>
          {speakerRoster.map((sp) => {
            const isRenaming = renamingSpeaker?.key === sp.key;
            const isOpen = isRenaming || hoveredSpeaker === sp.key || pinnedSpeaker === sp.key;
            const cardName = sp.displayName ?? sp.label;
            const suggestedName = sp.displayName ?? sp.label;
            const personKey = sp.email?.toLowerCase() ?? (sp.displayName ? sp.displayName.toLowerCase() : null);
            const statusLine = sp.state === "confirmed"
              ? (sp.voiceKnown ? "Voz memorizada" : "Confirmado")
              : sp.state === "suggested"
                ? (sp.confidence != null
                    ? `Voz parecida · ${Math.round(sp.confidence * 100)}%`
                    : sp.reason
                      ? `Por ${sp.reason.toLowerCase()}`
                      : "Sugestão")
                : "Participante não identificado";
            return (
              <div
                key={sp.key}
                className="md-spk-wrap"
                onMouseEnter={() => setHoveredSpeaker(sp.key)}
                onMouseLeave={() => setHoveredSpeaker((cur) => (cur === sp.key ? null : cur))}
              >
                <button
                  type="button"
                  className={"md-spk-chip is-" + sp.state}
                  aria-expanded={isOpen}
                  onClick={() => {
                    setPinnedSpeaker((cur) => (cur === sp.key ? null : sp.key));
                    setRenamingSpeaker(null);
                  }}
                >
                  <span>{sp.state === "suggested" ? `${cardName}?` : cardName}</span>
                  {sp.state === "confirmed" && <Icons.check />}
                </button>

                {isOpen && (
                  <div className="md-spk-pop">
                    <div className="md-spk-card" role="dialog" aria-label={`Participante ${cardName}`}>
                      <div className="md-spk-card-head">
                        <PersonFace className="face md-spk-face" name={cardName} email={sp.email} letters={2} />
                        <div className="md-spk-card-meta">
                          <strong>{cardName}</strong>
                          {sp.email && <small className="md-spk-email">{sp.email}</small>}
                          <span className="md-spk-status">{statusLine}</span>
                        </div>
                      </div>

                      {isRenaming ? (
                        <form
                          className="md-spk-form"
                          onSubmit={(e) => { e.preventDefault(); void submitSpeakerRename(); }}
                        >
                          <input
                            className="ai-input"
                            autoFocus
                            value={speakerDraft}
                            onChange={(e) => setSpeakerDraft(e.target.value)}
                            placeholder="Nome do participante"
                            aria-label={`Renomear ${sp.label}`}
                          />
                          {m.voiceIdEnabled && (
                            <small className="md-spk-hint">O Entrelinhas vai memorizar esta voz</small>
                          )}
                          <div className="md-spk-form-acts">
                            <button type="submit" className="btn p sm" disabled={busyAction}>Salvar</button>
                            <button type="button" className="btn g sm" onClick={() => setRenamingSpeaker(null)}>Cancelar</button>
                          </div>
                        </form>
                      ) : sp.state === "suggested" ? (
                        <div className="md-spk-acts">
                          <button
                            type="button"
                            className="btn p sm"
                            disabled={busyAction}
                            onClick={() => void confirmSpeaker(sp.key, suggestedName)}
                          >
                            <Icons.check />
                            Confirmar
                          </button>
                          <button
                            type="button"
                            className="btn g sm"
                            onClick={() => {
                              setPinnedSpeaker(sp.key);
                              setRenamingSpeaker({ key: sp.key, label: sp.label });
                              setSpeakerDraft(suggestedName);
                            }}
                          >
                            Renomear…
                          </button>
                        </div>
                      ) : sp.state === "confirmed" ? (
                        <div className="md-spk-acts">
                          {personKey && (
                            <button
                              type="button"
                              className="btn g sm"
                              onClick={() => {
                                setPinnedSpeaker(null);
                                setHoveredSpeaker(null);
                                onOpenPerson(personKey);
                              }}
                            >
                              Ver perfil
                            </button>
                          )}
                          <button
                            type="button"
                            className="btn g sm"
                            onClick={() => {
                              setPinnedSpeaker(sp.key);
                              setRenamingSpeaker({ key: sp.key, label: sp.label });
                              setSpeakerDraft(cardName);
                            }}
                          >
                            Renomear…
                          </button>
                        </div>
                      ) : (
                        <>
                          {unmatchedPeople.length > 0 && (
                            <div className="md-spk-picks">
                              {unmatchedPeople.map((p, idx) => {
                                const candidateLabel = p.name ?? p.email!;
                                return (
                                  <button
                                    key={p.email ?? candidateLabel ?? idx}
                                    type="button"
                                    className="md-spk-pick"
                                    disabled={busyAction}
                                    onClick={() => void confirmSpeaker(sp.key, candidateLabel)}
                                  >
                                    {candidateLabel}
                                  </button>
                                );
                              })}
                            </div>
                          )}
                          <div className="md-spk-acts">
                            <button
                              type="button"
                              className="btn g sm"
                              onClick={() => {
                                setPinnedSpeaker(sp.key);
                                setRenamingSpeaker({ key: sp.key, label: sp.label });
                                setSpeakerDraft("");
                              }}
                            >
                              Renomear…
                            </button>
                          </div>
                        </>
                      )}
                    </div>
                  </div>
                )}
              </div>
            );
          })}
          {onOpenSettings && m.voiceIdEnabled !== undefined && (
            <button
              type="button"
              className="md-vid-btn"
              data-tip="Gerenciar o reconhecimento de voz em Configurações"
              onClick={onOpenSettings}
            >
              {m.voiceIdEnabled ? "ID de voz: ligado" : "ID de voz: desligado"}
            </button>
          )}
        </div>
      )}
      {!m.transcript && <div className="empty">Nenhuma transcrição foi salva para esta reunião.</div>}
      {m.transcript && shownTurns.length === 0 && <div className="empty">Nada na transcrição corresponde a “{query}”.</div>}
      <ol className="md-turns">
        {shownTurns.map((t, i) => {
          const same = !q && i > 0 && shownTurns[i - 1]!.speaker === t.speaker;
          const resolvedKey = t.speakerKey
            ?? chipKeyByLabel.get(t.speaker)
            ?? null;
          const spItem = resolvedKey ? speakerByKey.get(resolvedKey) : undefined;
          return (
            <li
              key={i}
              tabIndex={0}
              data-turn={i}
              data-ctx="turn"
              data-ctx-id={`${m.id}:${i}`}
              data-turn-text={t.text}
              data-turn-time={t.time ?? ""}
              data-turn-speaker={t.speaker}
              className={"md-turn" + (t.speaker === "You" || t.speaker === "Me" || t.speaker === "Você" || t.speaker === "Eu" ? " me" : "") + (same ? " cont" : "") + (flash === i && !q ? " flash" : "")}
              data-speaker={(speakerIndex.get(t.speaker) ?? -1) % 6}
            >
              {m.hasAudio && t.time && turnSeconds(t.time) != null ? (
                <button
                  type="button"
                  className="md-ts md-ts-play"
                  onClick={() => playAt(turnSeconds(t.time)!)}
                  aria-label={`${t.time}, ouvir a partir daqui`}
                  data-tip="Ouvir a partir daqui"
                >
                  {t.time}
                </button>
              ) : (
                <span className="md-ts">{t.time}</span>
              )}
              {!same && t.speaker && spItem ? (
                <button
                  type="button"
                  className={"md-who" + (spItem.state === "suggested" ? " is-suggested" : "")}
                  onClick={() => {
                    setPinnedSpeaker(spItem.key);
                    setRenamingSpeaker(null);
                    scroller.current?.scrollTo?.({ top: 0, behavior: reducedMotion() ? "auto" : "smooth" });
                  }}
                >
                  {t.speaker}
                </button>
              ) : (
                <b className="md-who">{same ? "" : t.speaker}</b>
              )}
              <p>{q ? highlight(t.text, q) : t.text}</p>
              {t.translation && (
                <p className="md-turn-tr" lang="pt-BR">{q ? highlight(t.translation, q) : t.translation}</p>
              )}
              <span className="md-turn-copy">
                <IconAction label={copied === `turn-${i}` ? "Copiada" : "Copiar fala"} onClick={() => void copy(`turn-${i}`, t.text)}>
                  {copied === `turn-${i}` ? <Icons.check /> : <Icons.copy />}
                </IconAction>
              </span>
            </li>
          );
        })}
      </ol>
    </>
  ) : null;
  const tabs = m ? (
    <Tabs.Root className="md-tabs" value={canSide ? "notes" : tab} onValueChange={(v) => setTab(v as Tab)}>
      <div className="md-tabbar">
        <Tabs.List className="tabs">
          <Tabs.Tab className="tab" value="notes">Ata</Tabs.Tab>
          {!canSide && <Tabs.Tab className="tab" value="transcript">Transcrição{turns.length ? <span className="tab-c">{turns.length}</span> : null}</Tabs.Tab>}
          <Tabs.Indicator className="tab-ind" />
        </Tabs.List>
        {(tab === "notes" || canSide) && (
          <span className="md-tools">
            {m.transcript && (
              <div className="md-split">
                <button
                  className="md-split-main"
                  type="button"
                  disabled={regenerating}
                  onClick={() => askToRegenerate()}
                >
                  <Icons.refresh />
                  <span>{regenerating ? "Refazendo…" : "Refazer"}</span>
                </button>
                <Menu.Root>
                  <Menu.Trigger
                    className="md-split-chev"
                    aria-label="Escolher modelo de ata"
                    data-tip="Escolher modelo de ata"
                    disabled={regenerating}
                  >
                    <Icons.chevDown />
                  </Menu.Trigger>
                  <Menu.Portal>
                    <Menu.Positioner side="bottom" align="end" sideOffset={4} collisionPadding={8}>
                      <Menu.Popup className="menu">
                        <MenuSpecItems entries={regenMenuEntries} prefix="tpl" />
                      </Menu.Popup>
                    </Menu.Positioner>
                  </Menu.Portal>
                </Menu.Root>
              </div>
            )}
            {m.enhancedNotes && !editingAta && (
              <IconAction
                label="Editar ata"
                onClick={() => {
                  setAtaDraft(m.enhancedNotes ?? "");
                  setEditingAta(true);
                }}
              >
                <Icons.pen />
              </IconAction>
            )}
            {notesText && (
              <IconAction
                label={copied === "notes" ? "Copiada" : "Copiar ata"}
                onClick={() => void copy("notes", notesText)}
              >
                {copied === "notes" ? <Icons.check /> : <Icons.copy />}
              </IconAction>
            )}
          </span>
        )}
        {!canSide && tab === "transcript" && turns.length > 0 && transcriptTools}
      </div>

      <Tabs.Panel value="notes" className="md-panel">
        {(() => {
          const enhancing = Boolean(isLiveProcessing || m.isEnhancingNotes || regenerating);
          return (
            <>
              {enhancing && (
                <AIActivityBanner
                  active
                  title={isLiveProcessing
                    ? (live?.status ?? "Finalizando a transcrição e a ata…")
                    : regenerating
                      ? "Refazendo a ata…"
                      : "Melhorando a ata…"}
                  engineLabel={isLiveProcessing ? (live?.aiEngineLabel ?? aiStatus?.resolvedMeetings?.label) : aiStatus?.resolvedMeetings?.label}
                  engineId={isLiveProcessing ? (live?.aiEngineId ?? aiStatus?.resolvedMeetings?.engineId) : aiStatus?.resolvedMeetings?.engineId}
                  phases={isLiveProcessing && live?.processing?.length ? live.processing : undefined}
                  fallbackWarning={null}
                  onSwitchEngine={onOpenAISettings}
                />
              )}
              {!enhancing && confirmRegen?.meetingId === m.id && (
                <p className="md-stop-ai" role="alert">
                  <small>Você editou esta ata. Refazer escreve uma nova no lugar (dá para desfazer logo depois).</small>
                  <button type="button" className="btn p sm" onClick={() => void regenerateNotes(confirmRegen.templateId)}>Refazer mesmo assim</button>
                  <button type="button" className="btn g sm" onClick={() => setConfirmRegen(null)}>Manter</button>
                </p>
              )}
              {enhancing && (
                <p className="md-stop-ai">
                  <button type="button" className="btn g sm" onClick={() => void call("meetings.cancelNotes")}>Parar a IA</button>
                  <small>A reunião fica com a ata simples; dá para refazer com a IA depois.</small>
                </p>
              )}
              {!enhancing && aiNotesFailure(m.enhancedNotesEngine) && (
                <AIActivityBanner
                  active={false}
                  title=""
                  fallbackWarning={`A IA não escreveu esta ata, então ela saiu na versão simples, feita no computador: ${aiNotesFailure(m.enhancedNotesEngine)}`}
                  onSwitchEngine={onOpenAISettings}
                />
              )}
              {!hasNotes && !enhancing && !isLiveRecording && (
                <div className="empty">Esta reunião ainda não tem ata.{m.transcript ? " A transcrição está na aba Transcrição." : ""}</div>
              )}
            </>
          );
        })()}
        {m.summary && !enhancedHasOverview && (
          <section className="md-sec">
            <h2 className="md-h">Resumo</h2>
            <Markdown text={m.summary} onStamp={turns.length ? showAt : undefined} ledeFirst />
          </section>
        )}
        {m.enhancedNotes && editingAta && (
          <section className="md-sec">
            <h2 className="md-h">Editar ata</h2>
            <div className="tpl-editor">
              <label className="field">
                <span className="field-l">Em Markdown: ## para seções, - [ ] para tarefas, [M:SS] para o momento da fala</span>
                <textarea
                  className="md-notes-edit md-ata-edit"
                  value={ataDraft}
                  onChange={(e) => setAtaDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Escape") { e.stopPropagation(); setEditingAta(false); }
                    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); void saveAta(); }
                  }}
                  aria-label="Ata em Markdown"
                  autoFocus
                />
              </label>
              <div className="md-notes-acts">
                <button type="button" className="btn p sm" disabled={busyAction} onClick={() => void saveAta()}>
                  {busyAction ? "Salvando…" : "Salvar ata"}
                </button>
                <button type="button" className="btn g sm" disabled={busyAction} onClick={() => setEditingAta(false)}>
                  Cancelar
                </button>
              </div>
            </div>
          </section>
        )}
        {m.enhancedNotes && !editingAta && (
          <section className="md-sec">
            {!/^\s*#/.test(m.enhancedNotes) && <h2 className="md-h">Ata</h2>}
            <Markdown text={m.enhancedNotes} onStamp={turns.length ? showAt : undefined} />
          </section>
        )}
        {m.actionItems.length > 0 && (
          <section className="md-sec">
            <h2 className="md-h">Tarefas</h2>
            <ul className="md-todos">
              {m.actionItems.map((a, i) => (
                <li key={a.id ?? i} className={a.done ? "done" : ""}>
                  <button
                    type="button"
                    className={"md-box-btn" + (a.done ? " done" : "")}
                    aria-label={a.done ? `Marcar “${a.text}” como pendente` : `Marcar “${a.text}” como concluída`}
                    aria-pressed={a.done}
                    disabled={busyAction}
                    onClick={() => void toggleActionItem(a)}
                  >
                    {a.done && <Icons.check />}
                  </button>
                  <span className="md-todo-w">
                    <span className="md-todo-t">{a.text}</span>
                    {(a.owner || a.due) && <small>{[a.owner, a.due && `prazo: ${a.due}`].filter(Boolean).join(" · ")}</small>}
                  </span>
                  {a.seconds != null && <button className="md-ts md-stamp" type="button" onClick={() => showAt(a.seconds!)} data-tip="Mostrar na transcrição" aria-label={`${stamp(a.seconds)}, mostrar na transcrição`}>{stamp(a.seconds)}</button>}
                </li>
              ))}
            </ul>
          </section>
        )}
        <section className="md-sec">
          <div className="ins-card-head">
            <h2 className="md-h">Suas anotações</h2>
            {!editingNotes && (
              <button
                type="button"
                className="btn g sm"
                onClick={() => {
                  setUserNotesDraft(m.userNotes ?? "");
                  setPostNotesDraft(m.postMeetingNotes ?? "");
                  setEditingNotes(true);
                }}
              >
                {m.userNotes || m.postMeetingNotes ? "Editar anotações" : "Adicionar anotações"}
              </button>
            )}
          </div>
          {editingNotes ? (
            <div className="tpl-editor">
              <label className="field">
                <span className="field-l">Anotações durante a reunião</span>
                <textarea
                  className="md-notes-edit"
                  value={userNotesDraft}
                  onChange={(e) => setUserNotesDraft(e.target.value)}
                  placeholder="Anotações feitas durante a reunião…"
                />
              </label>
              <label className="field">
                <span className="field-l">Anotações depois da reunião</span>
                <textarea
                  className="md-notes-edit"
                  value={postNotesDraft}
                  onChange={(e) => setPostNotesDraft(e.target.value)}
                  placeholder="Ideias de acompanhamento, decisões, contexto…"
                />
              </label>
              <div className="md-notes-acts">
                <button type="button" className="btn p sm" disabled={busyAction} onClick={() => void saveNotes()}>
                  {busyAction ? "Salvando…" : "Salvar anotações"}
                </button>
                <button type="button" className="btn g sm" disabled={busyAction} onClick={() => setEditingNotes(false)}>
                  Cancelar
                </button>
              </div>
            </div>
          ) : (
            <>
              {m.userNotes && <Markdown text={m.userNotes} onStamp={turns.length ? showAt : undefined} />}
              {m.postMeetingNotes && <Markdown text={m.postMeetingNotes} onStamp={turns.length ? showAt : undefined} />}
              {!m.userNotes && !m.postMeetingNotes && (
                <small className="ins-stat-sub">Nenhuma anotação pessoal ainda.</small>
              )}
            </>
          )}
        </section>
        {m.bookmarks.length > 0 && (
          <section className="md-sec">
            <h2 className="md-h">Marcadores</h2>
            <ul className="md-marks">
              {m.bookmarks.map((b, i) => <li key={i}>{turns.length ? <button className="md-ts md-stamp" type="button" onClick={() => showAt(b.seconds)} data-tip="Mostrar na transcrição" aria-label={`${stamp(b.seconds)}, mostrar na transcrição`}>{stamp(b.seconds)}</button> : <span className="md-ts md-stamp">{stamp(b.seconds)}</span>}{b.label}</li>)}
            </ul>
          </section>
        )}
      </Tabs.Panel>

      {!canSide && <Tabs.Panel value="transcript" className="md-panel">{transcriptBody}</Tabs.Panel>}
    </Tabs.Root>
  ) : null;

  return (
    <section className={"md-shell" + (hasDock ? " has-dock" : "")} aria-busy={!m}>
      <div className="md-scroll" ref={scroller}>
        {m?.hasAudio && playerAt && <MeetingPlayer key={m.id} id={m.id} at={playerAt} onClose={() => setPlayerAt(null)} />}
        <div className="col md-page">
          <div className="md-top">
            <button className="scr-back" type="button" onClick={onBack}><Icons.back />{backLabel}</button>
            {m && (
              <span className="md-acts">
                {isRecordingThis && (
                  <span className="md-rec-pill" role="status"><span className="mc-rec" aria-hidden="true" />Gravando</span>
                )}
                {!isRecordingThis && canContinueHere && (
                  <button
                    type="button"
                    className="btn g sm md-continue"
                    disabled={busyAction || Boolean(meetings?.busy)}
                    onClick={() => void handleContinue()}
                  >
                    <Icons.mic />
                    Continuar
                  </button>
                )}
                {m.hasAudio && (
                  <IconAction label={playerAt ? "Fechar o áudio" : "Ouvir áudio"} onClick={() => (playerAt ? setPlayerAt(null) : playAt(0))}>
                    <Icons.play />
                  </IconAction>
                )}
                {isWindowsPlatform() && (
                  <MenuSpecButton spec={{ entries: exportEntries }} triggerClassName="md-ia" ariaLabel="Exportar reunião" icon={<Icons.download />} />
                )}
                {item ? (
                  <ItemMenu
                    item={item}
                    folders={folders}
                    showTags={meetingTagsEnabled}
                    appleNotes={!isWindowsPlatform() ? {
                      synced: Boolean(m.appleNotesSynced),
                      copied: copied === "appleNotes",
                      busy: notesBusy,
                      onSelect: () => { void handleAppleNotes(); },
                    } : undefined}
                    onNewFolder={() => onNewFolder(item)}
                    onEditTags={() => onEditTags(item)}
                    onAutoTag={() => void autoTag()}
                    onDelete={onDelete}
                  />
                ) : (
                  <MenuSpecButton spec={{ entries: fallbackMoreEntries }} triggerClassName="md-ia" ariaLabel="Mais ações" />
                )}
                {onOpenSettings && <><span className="md-acts-sep" aria-hidden="true" /><IconAction label="Configurações de reuniões" onClick={onOpenSettings}><Icons.gear /></IconAction></>}
              </span>
            )}
          </div>

          <header className="md-head">
            <h1 className="md-title">
              {editingTitle ? (
                <input
                  className="md-title-edit"
                  autoFocus
                  value={titleDraft}
                  onChange={(e) => setTitleDraft(e.target.value)}
                  onBlur={() => void saveTitle()}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") { e.preventDefault(); void saveTitle(); }
                    if (e.key === "Escape") { e.preventDefault(); setEditingTitle(false); }
                  }}
                  aria-label="Título da reunião"
                />
              ) : (
                <button
                  type="button"
                  className="md-title-btn"
                  data-tip="Clique para renomear a reunião"
                  onClick={() => {
                    if (!m) return;
                    setTitleDraft(m.title);
                    setEditingTitle(true);
                  }}
                >
                  {m?.title ?? item?.title ?? "Reunião"}
                </button>
              )}
            </h1>
            {m && start && (
              <p className="md-meta">
                <span><time dateTime={start.toISOString()}>{day(start)}</time><span className="md-sep" aria-hidden="true"> · </span>{when}</span>
                <span className="md-sep" aria-hidden="true">·</span>
                <span>{span(m.durationSeconds)}</span>
                {onWhat && (
                  <>
                    <span className="md-sep" aria-hidden="true">·</span>
                    <span className="md-on">
                      <BrandMark source={{ url: m.conferencingURL, appName: m.appName }} size={14} fallback={<Icons.meeting />} />
                      {onWhat}
                    </span>
                  </>
                )}
                {hasDetails && (
                  <button type="button" className="md-more" aria-expanded={details} aria-controls={detailsId} onClick={() => setDetails((d) => !d)}>
                    Detalhes<Icons.chevDown />
                  </button>
                )}
              </p>
            )}
            {m && hasDetails && (
              <dl className="md-details" id={detailsId} hidden={!details}>
                {m.location && <div><dt>Local</dt><dd>{m.location}</dd></div>}
                {m.scheduledStart && recorded !== when && <div><dt>Gravada</dt><dd>{recorded}</dd></div>}
                {m.wordCount ? <div><dt>Transcrição</dt><dd>{m.wordCount.toLocaleString("pt-BR")} {m.wordCount === 1 ? "palavra" : "palavras"}</dd></div> : null}
                {m.isRecurring && <div><dt>Repetição</dt><dd><Icons.repeat />Faz parte de uma série recorrente</dd></div>}
                {(calendar || m.canOpenInCalendar || m.canOpenInGoogle) && (
                  <div>
                    <dt>Agenda</dt>
                    <dd>
                      {calendar && <span>{calendar}</span>}
                      {m.canOpenInCalendar && <button type="button" className="md-link" onClick={() => run(call("meetings.openInCalendar", { id, target: "calendar" }))}>Abrir na agenda<ArrowOut /></button>}
                      {m.canOpenInGoogle && <button type="button" className="md-link" onClick={() => run(call("meetings.openInCalendar", { id, target: "google" }))}>Google Calendar<ArrowOut /></button>}
                    </dd>
                  </div>
                )}
              </dl>
            )}

            {m && (() => {
              const nonSelf = people.filter((p) => !p.email || !selfEmails?.has(p.email.toLowerCase()));
              const hasSelf = people.some((p) => !!p.email && selfEmails?.has(p.email.toLowerCase()));
              const shownPeople = nonSelf.slice(0, 4);
              const overflowPeople = nonSelf.slice(4);
              const hasPeopleSection = nonSelf.length > 0 || hasSelf;

              const currentFolderId = m.folderId ?? item?.folderIds?.[0] ?? null;
              const currentFolder = currentFolderId ? folders.find((f) => f.id === currentFolderId) : undefined;
              const topSugg = !currentFolderId ? item?.suggestions?.[0] : undefined;
              const meetingCompanies = (item?.companyIds ?? [])
                .map((cid) => companies.find((c) => (c.id || `co_dom_${c.domain}`) === cid))
                .filter((c): c is CompanySummary => !!c);
              const singleEligibleCompany = meetingCompanies.length === 1 && meetingCompanies[0]!.count >= 2 ? meetingCompanies[0]! : undefined;

              const fileInto = async (folderId: string | null, folderName?: string) => {
                if (!m) return;
                if (folderId) {
                  await call("org.addToFolder", { itemId: m.id, folderId });
                } else if (m.folderId) {
                  await call("org.removeFromFolder", { itemId: m.id, folderId: m.folderId });
                }
                await load();
                if (folderId && folderName && singleEligibleCompany) {
                  const cid = singleEligibleCompany.id || `co_dom_${singleEligibleCompany.domain}`;
                  if (singleEligibleCompany.ruleOffer) {
                    setRuleOfferState({
                      companyId: cid,
                      companyName: singleEligibleCompany.name,
                      folderId,
                      folderName,
                      phase: "ask",
                    });
                  }
                }
              };

              const acceptSuggested = async () => {
                if (!m || !topSugg) return;
                if (topSugg.folderID) {
                  await fileInto(topSugg.folderID, topSugg.name);
                } else {
                  const created = await call("org.createFolder", { name: topSugg.name, itemId: m.id });
                  await load();
                  if (created.folderId && singleEligibleCompany?.ruleOffer) {
                    const cid = singleEligibleCompany.id || `co_dom_${singleEligibleCompany.domain}`;
                    setRuleOfferState({
                      companyId: cid,
                      companyName: singleEligibleCompany.name,
                      folderId: created.folderId,
                      folderName: topSugg.name,
                      phase: "ask",
                    });
                  }
                }
              };

              const availableTemplates = projectTemplates.filter(
                (t) =>
                  !folders.some(
                    (f) =>
                      f.origin === `template:${t.id}` ||
                      f.id === t.id ||
                      f.name.trim().toLowerCase() === t.name.trim().toLowerCase(),
                  ),
              );
              const projectPickerEntries: MenuEntry[] = [
                ...(folders.length > 0
                  ? [
                      {
                        type: "radio" as const,
                        value: currentFolderId ?? "",
                        onValueChange: (v: string) => {
                          const target = folders.find((f) => f.id === v);
                          void fileInto(v || null, target?.name);
                        },
                        options: folders.map((f) => ({ value: f.id, label: f.name })),
                      },
                      { type: "separator" as const },
                    ]
                  : []),
                ...(availableTemplates.length > 0
                  ? [
                      { type: "label" as const, label: "Modelos" },
                      ...availableTemplates.map((t) => ({
                        type: "item" as const,
                        label: t.name,
                        icon: <Icons.plus />,
                        onSelect: () => {
                          void call("org.createFolder", {
                            name: t.name,
                            templateId: t.id,
                            origin: "template",
                            itemId: m.id,
                          }).then(() => load());
                        },
                      })),
                    ]
                  : []),
                ...(item
                  ? [
                      {
                        type: "item" as const,
                        label: "Novo projeto…",
                        icon: <Icons.plus />,
                        onSelect: () => onNewFolder(item),
                      },
                    ]
                  : []),
                ...(currentFolderId
                  ? [
                      { type: "separator" as const },
                      {
                        type: "item" as const,
                        label: "Tirar do projeto",
                        icon: <Icons.x />,
                        onSelect: () => { void fileInto(null); },
                      },
                    ]
                  : []),
              ];

              const showFiledProjectInContext = Boolean(currentFolder && m.filedReason);
              const hasOrgContent = Boolean(
                dest.companies.length > 0 ||
                showFiledProjectInContext ||
                dest.folder ||
                (meetingTagsEnabled && item),
              );

              const voiceStatusForPerson = (p: { name: string | null; email: string | null }) =>
                (m.speakerStatuses ?? []).find(
                  (st) =>
                    (p.email && st.email?.toLowerCase() === p.email.toLowerCase()) ||
                    (p.name && st.displayName?.toLowerCase() === p.name.toLowerCase()),
                );

              return (
                <>
                  {(hasPeopleSection || hasOrgContent) && (
                    <div className="md-context" role="group" aria-label="Pessoas e organização">
                      {hasPeopleSection && (
                        <div className="md-people-inline" aria-label="Pessoas">
                          {shownPeople.length > 0 && (
                            <span className="md-faces" aria-hidden="true">
                              {shownPeople.map((p, i) => (
                                <PersonFace key={i} className="face md-face" name={p.name} email={p.email} letters={2} />
                              ))}
                            </span>
                          )}
                          <span className="md-people-names">
                            {shownPeople.map((p, i) => {
                              const key = (p.email?.toLowerCase() ?? p.name?.toLowerCase()) || "";
                              const organizer = !!m.organizer && (p.name === m.organizer || (!!p.email && p.email.split("@")[0] === m.organizer));
                              const pFirst = (p.name ?? "").trim().split(/\s+/)[0]?.toLowerCase() ?? "";
                              const matchedChip = speakerChips.find((sp) => {
                                const sl = sp.label.toLowerCase();
                                return (p.name && sl === p.name.toLowerCase()) || (pFirst.length >= 2 && sl.startsWith(pFirst));
                              });
                              const st = voiceStatusForPerson(p);
                              const tipText = [
                                p.email,
                                organizer ? "Organizador" : null,
                                st?.voiceKnown ? "Voz conhecida" : null,
                              ].filter(Boolean).join(" · ") || undefined;
                              return (
                                <Fragment key={key || i}>
                                  {i > 0 && <span className="md-people-comma" aria-hidden="true">, </span>}
                                  <button
                                    type="button"
                                    className="md-person-link"
                                    data-ctx="person"
                                    data-ctx-id={key}
                                    data-speaker-key={matchedChip?.key ?? ""}
                                    onClick={() => key && onOpenPerson(key)}
                                    data-tip={tipText}
                                  >
                                    <span>{p.name ?? p.email?.split("@")[0]}</span>
                                    {p.email && p.name && <span className="sr-only">, {p.email}</span>}
                                  </button>
                                </Fragment>
                              );
                            })}
                            {overflowPeople.length > 0 && (
                              <span
                                className="md-person-more"
                                data-tip={overflowPeople.map((p) => p.name ?? p.email).filter(Boolean).join(", ")}
                              >
                                +{overflowPeople.length}
                              </span>
                            )}
                            {hasSelf && (
                              <>
                                {shownPeople.length > 0 && <span className="md-people-comma" aria-hidden="true">, </span>}
                                <span className="md-person-self" tabIndex={0} data-ctx="self-pill">Você</span>
                              </>
                            )}
                          </span>
                        </div>
                      )}

                      {hasPeopleSection && hasOrgContent && <span className="md-sep" aria-hidden="true">·</span>}

                      {dest.companies.map((c) => {
                        const cid = c.id || c.domain;
                        return (
                          <button
                            key={cid}
                            type="button"
                            className="md-ctx-chip"
                            data-tip={`Empresa · Abrir ${c.name}`}
                            onClick={() => onOpenScope?.({ type: "company", domain: cid })}
                          >
                            <CompanyMark className="md-co" domain={c.domain} name={c.name} size={16} />
                            <span className="md-chip-n">{c.name}</span>
                          </button>
                        );
                      })}

                      {showFiledProjectInContext && currentFolder ? (
                        <Menu.Root>
                          <Menu.Trigger
                            className="md-ctx-chip"
                            data-tip={`Arquivada por ${m.filedReason === "rule" ? "regra" : m.filedReason === "series" ? "série" : m.filedReason} · Clique para trocar`}
                          >
                            <Icons.folder />
                            <span className="md-chip-n">{currentFolder.name}</span>
                            <Icons.chevDown />
                          </Menu.Trigger>
                          <Menu.Portal>
                            <Menu.Positioner side="bottom" align="start" sideOffset={4} collisionPadding={8}>
                              <Menu.Popup className="menu">
                                <MenuSpecItems entries={projectPickerEntries} />
                              </Menu.Popup>
                            </Menu.Positioner>
                          </Menu.Portal>
                        </Menu.Root>
                      ) : dest.folder ? (
                        <button
                          type="button"
                          className="md-ctx-chip"
                          data-tip={`Projeto · Abrir ${dest.folder.name}`}
                          onClick={() => onOpenScope?.({ type: "folder", id: dest.folder!.id })}
                        >
                          <Icons.folder />
                          <span className="md-chip-n">{dest.folder.name}</span>
                        </button>
                      ) : null}

                      {meetingTagsEnabled && item && (
                        <>
                          {itemTags.map((t) => (
                            <span key={t} className="md-chip md-tag">
                              <button type="button" className="md-tag-open" data-tip={`Abrir #${t}`} onClick={() => onOpenScope?.({ type: "tag", name: t })}>#{t}</button>
                              <button type="button" className="md-tag-x" aria-label={`Remover etiqueta ${t}`} onClick={() => void editItemTags((cur) => cur.filter((x) => x.toLowerCase() !== t.toLowerCase()))}><Icons.x /></button>
                            </span>
                          ))}
                          <MeetingOrganizePopover
                            item={item}
                            folders={folders}
                            companies={companies}
                            allTags={allTags}
                            notesText={notesText}
                            onOpenScope={(s) => onOpenScope?.(s)}
                            onNewFolder={onNewFolder}
                            onChanged={reloadOrg}
                            trigger={{
                              className: "md-ctx-icon",
                              label: "Etiquetas e projetos",
                              tip: meetingTagTip(dest, autoTagFeedback),
                              tipSeq: autoTagFeedback?.seq,
                              busy: autoTagging,
                              onContextMenu: (e) => { e.preventDefault(); e.stopPropagation(); void autoTag(); },
                              children: autoTagFeedback?.kind === "added" && autoTagFeedback.tags.length ? <Icons.check /> : <Icons.tag />,
                            }}
                          />
                        </>
                      )}
                    </div>
                  )}

                  {ruleOfferState ? (
                    <div className="md-filing" role="status">
                      <Icons.folder />
                      {ruleOfferState.phase === "ask" ? (
                        <>
                          <span>
                            Arquivada em <b>{ruleOfferState.folderName}</b>. Sempre arquivar <b>{ruleOfferState.companyName}</b> aqui?
                          </span>
                          <button
                            type="button"
                            className="btn s sm"
                            onClick={async () => {
                              await call("org.setEntityRule", {
                                kind: "company",
                                value: ruleOfferState.companyId,
                                folderId: ruleOfferState.folderId,
                              });
                              setRuleOfferState({ ...ruleOfferState, phase: "added" });
                              ruleOfferTimer.current = window.setTimeout(() => setRuleOfferState(null), 6000);
                            }}
                          >
                            Sempre
                          </button>
                          <button
                            type="button"
                            className="btn g sm"
                            onClick={async () => {
                              await call("org.dismissRuleOffer", { companyId: ruleOfferState.companyId });
                              setRuleOfferState(null);
                            }}
                          >
                            Agora não
                          </button>
                        </>
                      ) : (
                        <>
                          <span>
                            Arquivada em <b>{ruleOfferState.folderName}</b> · Regra {ruleOfferState.companyName} → {ruleOfferState.folderName} criada
                          </span>
                          <button
                            type="button"
                            className="md-link"
                            onClick={async () => {
                              await call("org.setEntityRule", {
                                kind: "company",
                                value: ruleOfferState.companyId,
                                folderId: null,
                              });
                              setRuleOfferState(null);
                            }}
                          >
                            Desfazer
                          </button>
                        </>
                      )}
                    </div>
                  ) : topSugg ? (
                    <div className="md-filing">
                      <Icons.folder />
                      <span>Faz parte de <b>{topSugg.name}</b>?</span>
                      <button type="button" className="btn s sm" onClick={() => void acceptSuggested()}>
                        Sim
                      </button>
                      <Menu.Root>
                        <Menu.Trigger className="btn g sm">Outro<Icons.chevDown /></Menu.Trigger>
                        <Menu.Portal>
                          <Menu.Positioner side="bottom" align="start" sideOffset={4} collisionPadding={8}>
                            <Menu.Popup className="menu">
                              <MenuSpecItems entries={projectPickerEntries} />
                            </Menu.Popup>
                          </Menu.Positioner>
                        </Menu.Portal>
                      </Menu.Root>
                      <button
                        type="button"
                        className="md-ia"
                        aria-label="Dispensar sugestão de projeto"
                        onClick={() => void call("org.dismissFilingSuggestion", { meetingId: m.id })}
                      >
                        <Icons.x />
                      </button>
                      <span className="md-filing-reason">{topSugg.reason}</span>
                    </div>
                  ) : null}
                </>
              );
            })()}

            {orgError && <p className="md-err" role="alert">{orgError}</p>}
            {error && m && <p className="md-err" role="alert">{error}</p>}
          </header>

          {isLiveRecording && live && meetings && (() => {
            const stopIn = autoStopLeft(live, meetings.now);
            return (
              <section className="md-live" aria-label="Gravação da reunião em andamento">
                <div className="md-live-top">
                  <span className={"mc-rec" + (live.paused ? " paused" : "")} aria-hidden="true" />
                  <span className="md-live-status">{live.paused ? "Pausada" : "Gravando"}</span>
                  <span className="md-live-time">{liveElapsed(live, meetings.now)}</span>
                  <MicPicker />
                  <div className="md-live-acts">
                    <button type="button" className="btn s sm" onClick={() => void meetings.togglePause()} disabled={meetings.busy}>
                      {live.paused ? <><Icons.play />Retomar</> : <><Icons.pause />Pausar</>}
                    </button>
                    <button
                      type="button"
                      className="btn s sm"
                      onClick={async () => setLiveMarked(await meetings.bookmark())}
                      disabled={Boolean(live.paused)}
                      aria-label="Marcar este momento"
                    >
                      {liveMarked ? <><Icons.check />Marcado</> : <><Icons.bookmark />Marcador</>}
                    </button>
                    <button type="button" className="btn p sm" onClick={() => void meetings.stop()} disabled={meetings.busy}>
                      <span className="mp-sq" aria-hidden="true" />Parar
                    </button>
                  </div>
                </div>
                {stopIn != null && (
                  <div className="mp-alert mp-autostop" role="status">
                    <span>{autoStopHeadline(live)}. A gravação para em <b className="mp-count">{stopIn}s</b>.</span>
                    <button type="button" className="btn s sm" onClick={() => void meetings.keepRecording()} disabled={meetings.busy}>Continuar gravando</button>
                  </div>
                )}
                {(live.audioHealth || live.error) && <p className="mp-alert">{live.error ?? live.audioHealth}</p>}
                <Notes key={live.startedAt ?? "idle"} initial={live.notes ?? ""} disabled={false} session={live.startedAt ?? null} />
              </section>
            );
          })()}

          {m && (canSide ? (
            <div className={"md-duo" + (sideBySide ? "" : " folded")}>
              {tabs}
              {sideBySide ? (
                <aside className="md-side" ref={sideRef} aria-label="Transcrição">
                  <div className="md-tabbar md-side-bar">
                    <h2 className="md-side-h">Transcrição<span className="tab-c">{turns.length}</span></h2>
                    <span className="md-side-tools">
                      {transcriptTools}
                      <IconAction label="Recolher a transcrição" onClick={() => setSide(false)}><Icons.chev /></IconAction>
                    </span>
                  </div>
                  <div className="md-panel">{transcriptBody}</div>
                </aside>
              ) : (
                <div className="md-side-folded">
                  <button type="button" className="btn g sm md-side-open" onClick={() => setSide(true)} aria-label={`Mostrar a transcrição (${turns.length} falas)`}>
                    <Icons.back />Transcrição<span className="tab-c">{turns.length}</span>
                  </button>
                </div>
              )}
            </div>
          ) : tabs)}
        </div>
      </div>

      {hasDock && m && (
        <div className="md-float-dock">
          <MeetingAsk
            key={m.id}
            id={m.id}
            recipes={askRecipes}
            onRecipesChange={setAskRecipes}
            onOpenAISettings={onOpenAISettings}
            copied={copied}
            onCopy={copy}
            onCite={showAt}
          />
        </div>
      )}
    </section>
  );
}

function safeHost(url: string): string | null {
  try { return new URL(url).host; } catch { return null; }
}

// ── ask about this meeting (minified floating pill) ──────────────────────

/** One-tap asks for a saved meeting (matching WebUIBridge.askRecipes in Swift). */
const ASK_RECIPES: AskRecipe[] = [
  { id: "whatDidIMiss", title: "Resumo rápido", isBuiltIn: true },
  { id: "summarizeKeyDecisions", title: "Decisões", isBuiltIn: true },
  { id: "extractActionItems", title: "Tarefas", isBuiltIn: true },
  { id: "objectionsAndRisks", title: "Riscos e impedimentos", isBuiltIn: true },
];

type AskRequest = { params: { question?: string; recipe?: string }; label: string };

/** Grounded Q&A over this meeting's transcript and notes, inside a slim 40px
 *  floating pill whose reply drawer unfolds on hover/click of the reply chip
 *  or focus in the follow-up field. */
function MeetingAsk({
  id,
  recipes,
  onRecipesChange,
  onOpenAISettings,
  onCite,
  onCopy,
  copied,
}: {
  id: string;
  recipes: AskRecipe[];
  onRecipesChange: (next: AskRecipe[]) => void;
  onOpenAISettings?: () => void;
  onCite: (seconds: number) => void;
  onCopy: (what: string, text: string) => void;
  copied: string | null;
}) {
  const [q, setQ] = useState("");
  const [answers, setAnswers] = useState<(AskAnswer & { key: number })[]>([]);
  const [pending, setPending] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [empty, setEmpty] = useState(false);
  const [pinnedOpen, setPinnedOpen] = useState(false);
  const [hoverOpen, setHoverOpen] = useState(false);
  const [focusOpen, setFocusOpen] = useState(false);
  const [promptsOpen, setPromptsOpen] = useState(false);
  const [templatesOpen, setTemplatesOpen] = useState(false);
  const seq = useRef(0);
  const last = useRef<AskRequest | null>(null);
  const pillRef = useRef<HTMLElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const thread = useRef<HTMLDivElement>(null);
  const uid = useId();
  const threadId = `${uid}-thread`, hintId = `${uid}-hint`, headId = `${uid}-h`;

  const collapse = useCallback(() => {
    setPinnedOpen(false);
    setHoverOpen(false);
    setFocusOpen(false);
  }, []);

  // Another meeting: invalidate in-flight Ask requests and start fresh.
  useEffect(() => {
    seq.current += 1;
    last.current = null;
    setAnswers([]);
    setQ("");
    setError(null);
    setPending(null);
    setEmpty(false);
    setPinnedOpen(false);
    setHoverOpen(false);
    setFocusOpen(false);
    setPromptsOpen(false);
    setTemplatesOpen(false);
    return () => { seq.current += 1; };
  }, [id]);

  const active = answers.length > 0 || pending !== null || error !== null;
  const drawerOpen = active && (pinnedOpen || hoverOpen || focusOpen);

  useEffect(() => {
    const onAskMoment = (ev: Event) => {
      const detail = (ev as CustomEvent<{ meetingId?: string; speaker?: string; time?: string; text?: string }>).detail;
      if (!detail || (detail.meetingId && detail.meetingId !== id)) return;
      const snippet = detail.text ? `"${detail.text.slice(0, 120)}"` : "";
      const who = detail.speaker ? `${detail.speaker}${detail.time ? ` (${detail.time})` : ""}: ` : "";
      setQ(`Sobre ${who}${snippet} — `);
      setPromptsOpen(false);
      setTemplatesOpen(false);
      setPinnedOpen(true);
      requestAnimationFrame(() => input.current?.focus());
    };
    const onFocusAsk = () => {
      setPinnedOpen(true);
      requestAnimationFrame(() => input.current?.focus());
    };
    window.addEventListener("resonant:ask-moment", onAskMoment);
    window.addEventListener("resonant:focus-ask", onFocusAsk);
    return () => {
      window.removeEventListener("resonant:ask-moment", onAskMoment);
      window.removeEventListener("resonant:focus-ask", onFocusAsk);
    };
  }, [id]);

  useEffect(() => {
    if (!drawerOpen && !promptsOpen && !templatesOpen) return;
    const onDown = (e: PointerEvent) => {
      if (pillRef.current && !pillRef.current.contains(e.target as Node)) {
        collapse();
        setPromptsOpen(false);
        setTemplatesOpen(false);
      }
    };
    document.addEventListener("pointerdown", onDown);
    return () => document.removeEventListener("pointerdown", onDown);
  }, [drawerOpen, promptsOpen, templatesOpen, collapse]);

  // Keep the newest exchange in view when the reply drawer unfolds.
  useEffect(() => {
    const el = thread.current;
    if (!el || !drawerOpen) return;
    const newest = el.lastElementChild as HTMLElement | null;
    const top = newest ? Math.min(newest.offsetTop - 12, el.scrollHeight - el.clientHeight) : el.scrollHeight;
    el.scrollTo?.({ top, behavior: reducedMotion() ? "auto" : "smooth" });
  }, [answers.length, pending, error, drawerOpen]);

  const ask = async (req: AskRequest) => {
    const n = ++seq.current;
    last.current = req;
    setPending(req.label); setError(null); setEmpty(false);
    setPromptsOpen(false); setTemplatesOpen(false); setPinnedOpen(true);
    try {
      const a = await call("meetings.ask", { meetingId: id, ...req.params });
      if (n !== seq.current) return;
      setAnswers((xs) => [...xs, { ...a, key: n }]);
    } catch (e) {
      if (n === seq.current) setError(errorText(e));
    } finally {
      if (n === seq.current) setPending(null);
    }
  };

  const clear = () => {
    seq.current += 1;
    last.current = null;
    setAnswers([]); setPending(null); setError(null); setEmpty(false);
    collapse();
    input.current?.focus();
  };

  const count = answers.length;
  const countLabel = `${count} ${count === 1 ? "resposta" : "respostas"}`;
  const status = pending
    ? "Lendo a transcrição…"
    : error && count === 0
      ? "Não foi possível responder"
      : countLabel;
  const newest = answers[answers.length - 1];

  return (
    <section
      ref={pillRef}
      className={"md-float-pill" + (drawerOpen ? " open" : "")}
      aria-labelledby={headId}
      onMouseLeave={() => setHoverOpen(false)}
      onBlur={(e) => {
        const next = e.relatedTarget as Node | null;
        if (next && pillRef.current?.contains(next)) return;
        setFocusOpen(false);
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.defaultPrevented) return;
        if (templatesOpen) {
          e.stopPropagation();
          setTemplatesOpen(false);
        } else if (promptsOpen) {
          e.stopPropagation();
          setPromptsOpen(false);
        } else if (drawerOpen) {
          e.stopPropagation();
          collapse();
        }
      }}
    >
      <h2 className="sr-only" id={headId}>Pergunte sobre esta reunião</h2>
      <p className="sr-only" role="status">{pending ? `Perguntando: ${pending}. Lendo a transcrição…` : error ? "" : newest ? `Resposta pronta: ${newest.question}` : ""}</p>

      {promptsOpen && !templatesOpen && (
        <div className="md-prompts-pop" role="menu" aria-label="Perguntas rápidas">
          {recipes.map((r) => (
            <button
              key={r.id}
              type="button"
              role="menuitem"
              className="md-prompts-item"
              onClick={() => {
                setPromptsOpen(false);
                void ask({ params: { recipe: r.id }, label: r.title });
              }}
            >
              <span>{r.title}</span>
            </button>
          ))}
          <div className="msep" />
          <button
            type="button"
            role="menuitem"
            className="md-prompts-item"
            onClick={() => {
              setPromptsOpen(false);
              setTemplatesOpen(true);
            }}
          >
            <Icons.pen />
            <span>Gerenciar perguntas…</span>
          </button>
        </div>
      )}

      {templatesOpen && (
        <div className="md-prompts-sheet" role="dialog" aria-label="Gerenciar perguntas">
          <div className="md-prompts-sheet-h">
            <span className="eyebrow">Perguntas</span>
            <button type="button" className="btn g sm" onClick={() => setTemplatesOpen(false)}>Concluir</button>
          </div>
          <AskTemplatesManager
            recipes={recipes}
            onRecipesChange={onRecipesChange}
            onRunRecipe={(r) => {
              setTemplatesOpen(false);
              input.current?.focus();
              void ask({ params: { recipe: r.id }, label: r.title });
            }}
          />
        </div>
      )}

      {drawerOpen && (
        <>
          <div className="md-thread-head">
            <span className="md-thread-status">{status}</span>
            <AIStatusPill compact task="meetings" onOpenSettings={onOpenAISettings} className="md-eng" />
            {(count > 0 || error !== null) && (
              <button type="button" className="md-thread-btn" onClick={clear}>Limpar</button>
            )}
            <button
              type="button"
              className="md-ia md-thread-close"
              aria-label="Ocultar respostas"
              data-tip="Ocultar respostas"
              onClick={collapse}
            >
              <Icons.chevDown />
            </button>
          </div>

          <div className="md-chat-thread" id={threadId} ref={thread} tabIndex={0} role="region" aria-label="Respostas">
            {answers.map((a) => (
              <article key={a.key} className="md-ans">
                <h3 className="md-q">{a.question}</h3>
                <Markdown text={a.answer} onStamp={onCite} />
                {a.citations.length > 0 && (
                  <div className="md-ans-src">
                    <h4 className="md-ans-src-h">Fontes</h4>
                    <ol>
                      {a.citations.map((c, j) => (
                        <li key={j}>
                          <button type="button" className="md-ts md-stamp" onClick={() => onCite(c.seconds)} aria-label={`${stamp(c.seconds)}, mostrar na transcrição`}>{stamp(c.seconds)}</button>
                          <b>{c.speaker}</b>
                          <q>{c.excerpt}</q>
                        </li>
                      ))}
                    </ol>
                  </div>
                )}
                <footer className="md-ans-f">
                  <IconAction label={copied === `ask-${a.key}` ? "Copiada" : "Copiar resposta"} onClick={() => onCopy(`ask-${a.key}`, a.answer)}>
                    {copied === `ask-${a.key}` ? <Icons.check /> : <Icons.copy />}
                  </IconAction>
                </footer>
              </article>
            ))}
            {pending && (
              <article className="md-ans pending">
                <h3 className="md-q">{pending}</h3>
                <p className="md-ans-wait"><span className="md-ans-dot" aria-hidden="true" />Lendo a transcrição…</p>
              </article>
            )}
            {error && (
              <div className="md-ans">
                <p className="md-ask-err" role="alert">
                  <span>{error}</span>
                  {last.current && (
                    <button
                      type="button"
                      className="md-link"
                      onClick={() => {
                        const req = last.current;
                        if (!req || pending !== null) return;
                        input.current?.focus();
                        void ask(req);
                      }}
                    >
                      Tentar de novo
                    </button>
                  )}
                </p>
              </div>
            )}
          </div>
        </>
      )}

      <form
        className="md-compose"
        onSubmit={(e) => {
          e.preventDefault();
          if (pending !== null) return;
          const text = q.trim();
          if (!text) { setEmpty(true); input.current?.focus(); return; }
          setQ("");
          void ask({ params: { question: text }, label: text });
        }}
      >
        {active && (
          <button
            type="button"
            className="md-pill-replies"
            aria-expanded={drawerOpen}
            aria-controls={threadId}
            onMouseEnter={() => { if (active) setHoverOpen(true); }}
            onClick={() => {
              if (pinnedOpen || focusOpen) collapse();
              else setPinnedOpen(true);
            }}
          >
            {pending ? <><span className="md-ans-dot" aria-hidden="true" /><span>Pensando…</span></>
              : error && count === 0 ? <span>Erro</span>
              : <span>{countLabel}</span>}
            <Icons.chevDown />
          </button>
        )}
        <input
          ref={input}
          value={q}
          name="question"
          onFocus={() => { if (active) setFocusOpen(true); }}
          onChange={(e) => {
            const val = e.target.value;
            if (val === "/" && q === "") {
              setPromptsOpen(true);
              setTemplatesOpen(false);
              setQ("");
              return;
            }
            setQ(val);
            if (empty) setEmpty(false);
          }}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            if (q) { e.preventDefault(); e.stopPropagation(); setQ(""); setEmpty(false); }
            else if (drawerOpen) { e.preventDefault(); e.stopPropagation(); collapse(); }
          }}
          placeholder={active ? "Faça outra pergunta…" : "Pergunte sobre esta reunião…"}
          aria-label="Pergunte sobre esta reunião"
          aria-invalid={empty || undefined}
          aria-describedby={empty ? hintId : undefined}
          autoComplete="off"
        />
        <button
          type="button"
          className={"md-ia md-pill-slash" + (promptsOpen || templatesOpen ? " active" : "")}
          aria-label="Perguntas rápidas"
          aria-expanded={promptsOpen || templatesOpen}
          data-tip="Perguntas rápidas (/)"
          onClick={() => {
            if (templatesOpen) { setTemplatesOpen(false); setPromptsOpen(false); }
            else setPromptsOpen((v) => !v);
          }}
        >
          <Icons.slash />
        </button>
        <button className="md-send" type="submit" disabled={pending !== null} aria-label="Perguntar">
          <Icons.arrowUp />
        </button>
      </form>
      {empty && <p className="md-float-hint" id={hintId}>{active ? "Digite a próxima pergunta primeiro." : "Digite uma pergunta ou escolha uma pergunta rápida."}</p>}
    </section>
  );
}

function highlight(text: string, q: string): ReactNode[] {
  const out: ReactNode[] = [];
  const lower = text.toLowerCase();
  let at = 0;
  for (let i = lower.indexOf(q); i >= 0; i = lower.indexOf(q, at)) {
    out.push(text.slice(at, i), <mark key={i}>{text.slice(i, i + q.length)}</mark>);
    at = i + q.length;
  }
  out.push(text.slice(at));
  return out;
}
