import { useEffect, useMemo, useRef, useState } from "react";
import { Menu } from "@base-ui/react/menu";
import {
  call,
  type CompanySummary,
  type FeedItem,
  type FilingRuleDTO,
  type FolderSummary,
  type MeetingEvent,
  type Person,
  type PersonSummary,
  type ProjectTemplateSummary,
} from "../bridge";
import { emailDomain, PersonFace } from "../components/PersonFace";
import { BrandMark } from "../components/AppLogo";
import { Icons } from "../components/Icons";
import { MenuSpecButton, MenuSpecItems, type MenuSpec } from "../components/ContextMenu";
import { CompanyMark, Faces, ITEM_MIME, acceptSuggestion } from "../components/Organize";
import { AddDomainPopover, CompanyPickerPopover, LinkPersonPopover } from "../components/LinkPersonPopover";
import { SectionWelcome } from "../components/Welcome";
import {
  canonicalCompanyId,
  findCompanyProjectRule,
  getProjectMeetings,
  groupCompaniesByProject,
  meetingDestination,
} from "../organization";
import { eventStatus, useMeetings } from "../meetings";
import "./entity.css";

const shortDateFmt = new Intl.DateTimeFormat("pt-BR", { day: "numeric", month: "short" });
const shortDateYearFmt = new Intl.DateTimeFormat("pt-BR", { day: "numeric", month: "short", year: "numeric" });
const fullDateFmt = new Intl.DateTimeFormat("pt-BR", { dateStyle: "medium", timeStyle: "short", hourCycle: "h23" });
const monthFmt = new Intl.DateTimeFormat("pt-BR", { month: "long", year: "numeric" });
const clockFmt = new Intl.DateTimeFormat("pt-BR", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

export function formatShortDay(iso: string, now: Date = new Date()): string {
  const d = new Date(iso);
  return (d.getFullYear() === now.getFullYear() ? shortDateFmt : shortDateYearFmt).format(d);
}

export function formatRelativeMetDate(iso: string | null, now: Date = new Date()): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "—";
  const start = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((start(now) - start(d)) / 86_400_000);
  if (days <= 0) return "Hoje";
  if (days === 1) return "Ontem";
  if (days < 14) return `Há ${days} dias`;
  return formatShortDay(iso, now);
}

export function formatTotalDuration(seconds: number): string {
  if (!seconds || seconds <= 0) return "0 min";
  const mins = Math.round(seconds / 60);
  if (mins < 60) return `${Math.max(1, mins)} min`;
  const hrs = Math.floor(mins / 60);
  const rem = mins % 60;
  return rem ? `${hrs}h ${rem}min` : `${hrs}h`;
}

function formatDurationShort(s: number | null): string {
  if (!s || s <= 0) return "";
  const m = Math.round(s / 60);
  if (m < 1) return "<1 min";
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  const rem = m % 60;
  return rem ? `${h}h ${rem}min` : `${h}h`;
}

export function computeEntityStats(items: FeedItem[], now: Date = new Date()) {
  let totalSeconds = 0;
  let latest: string | null = null;
  let earliest: string | null = null;
  for (const it of items) {
    totalSeconds += it.durationSeconds ?? 0;
    if (!latest || it.date > latest) latest = it.date;
    if (!earliest || it.date < earliest) earliest = it.date;
  }
  return {
    meetings: items.length,
    timeMet: formatTotalDuration(totalSeconds),
    lastMet: formatRelativeMetDate(latest, now),
    lastMetFull: latest ? fullDateFmt.format(new Date(latest)) : undefined,
    firstMet: earliest ? formatShortDay(earliest, now) : "—",
    firstMetFull: earliest ? fullDateFmt.format(new Date(earliest)) : undefined,
  };
}

export interface MonthGroup {
  key: string;
  label: string;
  items: FeedItem[];
}

export function groupMeetingsByMonth(items: FeedItem[]): MonthGroup[] {
  const sorted = [...items].sort((a, b) => b.date.localeCompare(a.date));
  const groups: MonthGroup[] = [];
  for (const it of sorted) {
    const d = new Date(it.date);
    const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
    const label = monthFmt.format(d).toUpperCase();
    const last = groups[groups.length - 1];
    if (last?.key === key) last.items.push(it);
    else groups.push({ key, label, items: [it] });
  }
  return groups;
}

export function filterEntityMeetings(
  items: FeedItem[],
  opts: {
    query: string;
    projectFilter: string;
    withNotes: boolean;
    withTranscript: boolean;
    companyFilter?: string;
    companiesForItem?: (item: FeedItem) => CompanySummary[];
  }
): FeedItem[] {
  const q = opts.query.trim().toLowerCase();
  return items.filter((it) => {
    if (opts.projectFilter === "__unfiled") {
      if ((it.folderIds ?? []).length > 0) return false;
    } else if (opts.projectFilter) {
      if (!(it.folderIds ?? []).includes(opts.projectFilter)) return false;
    }
    if (opts.companyFilter === "__no_company") {
      if ((opts.companiesForItem?.(it) ?? []).length > 0) return false;
    } else if (opts.companyFilter) {
      const target = opts.companyFilter.toLowerCase();
      if (!(opts.companiesForItem?.(it) ?? []).some((c) => canonicalCompanyId(c).toLowerCase() === target)) {
        return false;
      }
    }
    if (opts.withNotes && !it.hasNotes && !it.notesPreview) return false;
    if (opts.withTranscript && !it.hasTranscript) return false;
    if (!q) return true;
    return (
      it.title.toLowerCase().includes(q) ||
      it.text.toLowerCase().includes(q) ||
      (it.notesPreview ?? "").toLowerCase().includes(q) ||
      (it.appName ?? "").toLowerCase().includes(q) ||
      (it.tags ?? []).some((t) => t.toLowerCase().includes(q.replace(/^#/, ""))) ||
      (it.people ?? []).some((p) => `${p.name ?? ""} ${p.email ?? ""}`.toLowerCase().includes(q)) ||
      (opts.companiesForItem?.(it) ?? []).some(
        (c) => c.name.toLowerCase().includes(q) || c.domain.toLowerCase().includes(q)
      )
    );
  });
}

export function isUnfiledRecentMeeting(it: FeedItem, now: Date = new Date()): boolean {
  if (it.kind !== "meeting" || (it.folderIds ?? []).length > 0) return false;
  const ageMs = now.getTime() - new Date(it.date).getTime();
  return ageMs <= 30 * 86_400_000;
}

export function findOftenWithPeople(
  personKey: string,
  meetings: FeedItem[],
  allPeople: PersonSummary[],
  selfEmails: Set<string>,
  max = 6
): { key: string; name: string; email: string | null; count: number }[] {
  const counts = new Map<string, { key: string; name: string; email: string | null; count: number }>();
  const target = personKey.toLowerCase();
  for (const m of meetings) {
    for (const p of m.people ?? []) {
      const email = p.email?.toLowerCase();
      if (email && selfEmails.has(email)) continue;
      const key = (email ?? p.name?.toLowerCase() ?? "").trim();
      if (!key || key === target) continue;
      const prev = counts.get(key);
      const summary = allPeople.find((s) => s.key.toLowerCase() === key);
      const name = summary?.name ?? p.name ?? p.email?.split("@")[0] ?? key;
      if (prev) prev.count += 1;
      else counts.set(key, { key, name, email: p.email, count: 1 });
    }
  }
  return [...counts.values()]
    .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name))
    .slice(0, max);
}

function previewLine(it: FeedItem): { text: string; muted: boolean } {
  if (it.notesPreview?.trim()) return { text: it.notesPreview.trim(), muted: false };
  if (it.hasTranscript) return { text: "Sem ata ainda · só transcrição", muted: true };
  if (
    it.notesPreview === undefined &&
    it.hasNotes === undefined &&
    it.hasTranscript === undefined &&
    it.text.trim() &&
    it.text.trim() !== it.title.trim()
  ) {
    return { text: it.text.trim(), muted: false };
  }
  return { text: "Só gravação", muted: true };
}

function EntityNextEventRow({ matchName }: { matchName: string }) {
  const { data, busy, now, record, join } = useMeetings();
  const needle = matchName.trim().toLowerCase();
  if (!data || needle.length < 3) return null;
  const upcoming = data.events.find((ev: MeetingEvent) => {
    const startMs = new Date(ev.start).getTime();
    const diff = startMs - now;
    if (diff < -15 * 60_000 || diff > 7 * 86_400_000) return false;
    return eventStatus(ev, now) !== "past" && ev.title.toLowerCase().includes(needle);
  });
  if (!upcoming) return null;
  return (
    <div className="ent-next">
      <span className="ent-next-tag">PRÓXIMA</span>
      <span className="ent-next-title">{upcoming.title}</span>
      <span className="ent-next-time">
        {formatShortDay(upcoming.start, new Date(now))} · {clockFmt.format(new Date(upcoming.start))}
      </span>
      {upcoming.url && (
        <button type="button" className="btn s sm" onClick={() => join(upcoming.id)}>
          Entrar
        </button>
      )}
      <button type="button" className="btn p sm" disabled={busy} onClick={() => record(upcoming.id)}>
        Gravar
      </button>
    </div>
  );
}

/** Shared meetings-only timeline body for Project, Company, Person, and Unfiled views. */
function MeetingTimeline({
  title,
  meetings,
  folders,
  companies,
  selfEmails,
  emptyMessage,
  priorityPersonKeys,
  filterMode = "project",
  rowBadgeMode = "project",
  rowMenuSpec,
  onOpenMeeting,
  showNextFor,
  inlineTriage = false,
  templates = [],
  onNewProjectForItem,
}: {
  title: string;
  meetings: FeedItem[];
  folders: FolderSummary[];
  companies?: CompanySummary[];
  selfEmails: Set<string>;
  emptyMessage: string;
  priorityPersonKeys?: Set<string>;
  filterMode?: "project" | "company";
  rowBadgeMode?: "project" | "company";
  rowMenuSpec: (item: FeedItem) => MenuSpec;
  onOpenMeeting: (id: string, tab: "notes" | "transcript", query?: string) => void;
  showNextFor?: string;
  inlineTriage?: boolean;
  templates?: ProjectTemplateSummary[];
  onNewProjectForItem?: (item: FeedItem) => void;
}) {
  const [query, setQuery] = useState("");
  const [projectFilter, setProjectFilter] = useState("");
  const [companyFilter, setCompanyFilter] = useState("");
  const [withNotes, setWithNotes] = useState(false);
  const [withTranscript, setWithTranscript] = useState(false);
  const [activeId, setActiveId] = useState<string | null>(null);

  const companiesList = companies ?? [];
  const companiesForItem = useMemo(() => {
    const cache = new WeakMap<FeedItem, CompanySummary[]>();
    return (it: FeedItem): CompanySummary[] => {
      const hit = cache.get(it);
      if (hit) return hit;
      const resolved = meetingDestination(it, folders, companiesList).companies;
      cache.set(it, resolved);
      return resolved;
    };
  }, [folders, companiesList]);

  const projectCounts = useMemo(() => {
    const map = new Map<string, number>();
    let unfiled = 0;
    for (const m of meetings) {
      const fid = m.folderIds?.[0];
      if (fid) map.set(fid, (map.get(fid) ?? 0) + 1);
      else unfiled += 1;
    }
    return { map, unfiled };
  }, [meetings]);

  const companyCounts = useMemo(() => {
    if (filterMode !== "company") {
      return { entries: [] as { key: string; company: CompanySummary; count: number }[], noCompany: 0 };
    }
    const map = new Map<string, { company: CompanySummary; count: number }>();
    let noCompany = 0;
    for (const m of meetings) {
      const cos = companiesForItem(m);
      if (cos.length === 0) {
        noCompany += 1;
        continue;
      }
      for (const co of cos) {
        const key = canonicalCompanyId(co).toLowerCase();
        if (!key) continue;
        const prev = map.get(key);
        if (prev) prev.count += 1;
        else map.set(key, { company: co, count: 1 });
      }
    }
    const entries = [...map.entries()]
      .map(([key, val]) => ({ key, ...val }))
      .sort((a, b) => b.count - a.count || a.company.name.localeCompare(b.company.name));
    return { entries, noCompany };
  }, [filterMode, meetings, companiesForItem]);

  const filtered = useMemo(
    () =>
      filterEntityMeetings(meetings, {
        query,
        projectFilter,
        withNotes,
        withTranscript,
        companyFilter: filterMode === "company" ? companyFilter : "",
        companiesForItem,
      }),
    [meetings, query, projectFilter, withNotes, withTranscript, filterMode, companyFilter, companiesForItem]
  );

  const groups = useMemo(() => groupMeetingsByMonth(filtered), [filtered]);
  const folderById = useMemo(() => new Map(folders.map((f) => [f.id, f])), [folders]);

  const activeFilterLabel =
    filterMode === "company"
      ? companyFilter === "__no_company"
        ? "Sem empresa"
        : companyFilter
          ? companyCounts.entries.find((e) => e.key === companyFilter.toLowerCase())?.company.name ?? "Empresa"
          : "Empresa"
      : projectFilter === "__unfiled"
        ? "Sem projeto"
        : projectFilter
          ? folderById.get(projectFilter)?.name ?? "Projeto"
          : "Projeto";

  // Flat list matching the exact rendered, filtered order for j/k/y triage.
  const flatItems = useMemo(() => groups.flatMap((g) => g.items), [groups]);
  const effectiveActiveId =
    activeId && flatItems.some((i) => i.id === activeId) ? activeId : (flatItems[0]?.id ?? null);

  useEffect(() => {
    if (!inlineTriage) return;
    const onKey = (e: KeyboardEvent) => {
      const targetEl = e.target instanceof Element ? e.target : null;
      if (targetEl?.closest("input, textarea, select, [contenteditable='true'], [contenteditable='plaintext-only'], [contenteditable='']")) return;
      if (document.querySelector("[role='dialog'], [role='alertdialog'], [role='menu']")) return;
      if (flatItems.length === 0) return;

      const curIdx = Math.max(0, flatItems.findIndex((i) => i.id === effectiveActiveId));
      if (e.key === "j" || e.key === "ArrowDown") {
        e.preventDefault();
        const next = flatItems[Math.min(flatItems.length - 1, curIdx + 1)];
        if (next) setActiveId(next.id);
      } else if (e.key === "k" || e.key === "ArrowUp") {
        e.preventDefault();
        const prev = flatItems[Math.max(0, curIdx - 1)];
        if (prev) setActiveId(prev.id);
      } else if (e.key === "y") {
        const it = flatItems[curIdx];
        const sugg = it?.suggestions?.[0];
        if (it && sugg) {
          e.preventDefault();
          void acceptSuggestion(it, sugg);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [inlineTriage, flatItems, effectiveActiveId]);

  return (
    <>
      {showNextFor && <EntityNextEventRow matchName={showNextFor} />}

      <div className="ent-bar">
        <h2 className="md-h">
          Reuniões <span className="md-dim">{filtered.length}</span>
        </h2>
        <div className="ent-tools">
          <label className="md-search">
            <Icons.search />
            <input
              type="search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape" && query) {
                  e.stopPropagation();
                  setQuery("");
                }
              }}
              placeholder={`Buscar reuniões · ${title}`}
              aria-label={`Buscar reuniões · ${title}`}
            />
          </label>
          <Menu.Root>
            <Menu.Trigger className="btn g sm">
              {activeFilterLabel}
              <Icons.chevDown />
            </Menu.Trigger>
            <Menu.Portal>
              <Menu.Positioner side="bottom" align="end" sideOffset={4} collisionPadding={8}>
                <Menu.Popup className="menu">
                  <MenuSpecItems
                    entries={[
                      filterMode === "company"
                        ? {
                            type: "radio",
                            value: companyFilter,
                            onValueChange: setCompanyFilter,
                            options: [
                              { value: "", label: "Todas as empresas", hint: String(meetings.length) },
                              ...companyCounts.entries.map((e) => ({
                                value: e.key,
                                label: e.company.name,
                                hint: String(e.count),
                              })),
                              ...(companyCounts.noCompany > 0
                                ? [{ value: "__no_company", label: "Sem empresa", hint: String(companyCounts.noCompany) }]
                                : []),
                            ],
                          }
                        : {
                            type: "radio",
                            value: projectFilter,
                            onValueChange: setProjectFilter,
                            options: [
                              { value: "", label: "Todos os projetos", hint: String(meetings.length) },
                              ...folders
                                .filter((f) => (projectCounts.map.get(f.id) ?? 0) > 0)
                                .map((f) => ({
                                  value: f.id,
                                  label: f.name,
                                  hint: String(projectCounts.map.get(f.id) ?? 0),
                                })),
                              ...(projectCounts.unfiled > 0
                                ? [{ value: "__unfiled", label: "Sem projeto", hint: String(projectCounts.unfiled) }]
                                : []),
                            ],
                          },
                      { type: "separator" },
                      {
                        type: "checkbox",
                        label: "Com ata",
                        checked: withNotes,
                        onCheckedChange: setWithNotes,
                      },
                      {
                        type: "checkbox",
                        label: "Com transcrição",
                        checked: withTranscript,
                        onCheckedChange: setWithTranscript,
                      },
                    ]}
                  />
                </Menu.Popup>
              </Menu.Positioner>
            </Menu.Portal>
          </Menu.Root>
        </div>
      </div>

      {filtered.length === 0 ? (
        <div className="empty">
          {query || projectFilter || companyFilter || withNotes || withTranscript
            ? "Nenhuma reunião corresponde aos filtros atuais."
            : emptyMessage}
        </div>
      ) : (
        groups.map((g) => (
          <div key={g.key}>
            <div className="group-h eyebrow">
              <span>{g.label}</span>
              <span>{g.items.length}</span>
            </div>
            <div className="rows">
              {g.items.map((it) => {
                const proj = it.folderIds?.[0] ? folderById.get(it.folderIds[0]) : undefined;
                const rowCompanies = rowBadgeMode === "company" ? companiesForItem(it) : [];
                const preview = previewLine(it);
                const visiblePeople: Person[] = (it.people ?? []).filter((p) => {
                  const email = p.email?.toLowerCase();
                  return !email || !selfEmails.has(email);
                });
                const sortedPeople = priorityPersonKeys
                  ? [...visiblePeople].sort((a, b) => {
                      const aIn = priorityPersonKeys.has((a.email?.toLowerCase() ?? a.name?.toLowerCase()) || "") ? 0 : 1;
                      const bIn = priorityPersonKeys.has((b.email?.toLowerCase() ?? b.name?.toLowerCase()) || "") ? 0 : 1;
                      return aIn - bIn;
                    })
                  : visiblePeople;
                const passiveSugg = rowBadgeMode === "project" && !proj ? it.suggestions?.[0] : undefined;
                const isSelected = Boolean(inlineTriage) && it.id === effectiveActiveId;
                const spec = rowMenuSpec(it);
                const rowTitle = it.title || it.text || "Reunião";

                return (
                  <div
                    key={it.id}
                    className={"row mrow" + (isSelected ? " open" : "")}
                    data-ctx="item"
                    data-ctx-id={it.id}
                    draggable
                    onDragStart={(e) => {
                      e.dataTransfer.setData(ITEM_MIME, it.id);
                      e.dataTransfer.setData("text/plain", rowTitle);
                      e.dataTransfer.effectAllowed = "move";
                    }}
                    onMouseEnter={inlineTriage ? () => setActiveId(it.id) : undefined}
                  >
                    <button
                      type="button"
                      className="row-hit"
                      onClick={() =>
                        query.trim()
                          ? onOpenMeeting(it.id, "transcript", query.trim())
                          : onOpenMeeting(it.id, "notes")
                      }
                    >
                      <span
                        className="t"
                        data-time={formatShortDay(it.date)}
                        title={fullDateFmt.format(new Date(it.date))}
                      >
                        {formatShortDay(it.date)}
                      </span>
                      <span className="k">
                        <BrandMark
                          source={{ bundleId: it.bundleId, url: it.url, appName: it.appName }}
                          fallback={<Icons.meeting />}
                        />
                      </span>
                      <span className="w">
                        <span className="ttl">{rowTitle}</span>
                        <span className={"sub" + (preview.muted ? " muted" : "")} data-time={formatShortDay(it.date)}>
                          {preview.text}
                          {!inlineTriage && passiveSugg && (
                            <span className="sub-sugg"> · {passiveSugg.name}?</span>
                          )}
                        </span>
                      </span>
                      <span className="row-right">
                        {rowBadgeMode === "company" ? (
                          rowCompanies.length > 0 && (
                            <>
                              {rowCompanies.slice(0, 2).map((co) => {
                                const cid = co.id || co.domain;
                                return (
                                  <span
                                    key={cid || co.name}
                                    className="co-chip"
                                    data-company-id={cid}
                                    title={co.name}
                                  >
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
                              {rowCompanies.length > 2 && (
                                <span
                                  className="co-chip co-chip-more"
                                  title={rowCompanies.map((c) => c.name).join(", ")}
                                >
                                  +{rowCompanies.length - 2}
                                </span>
                              )}
                            </>
                          )
                        ) : (
                          proj && (
                            <span className="proj-chip" title={proj.name}>
                              <Icons.folder />
                              <span>{proj.name}</span>
                            </span>
                          )
                        )}
                        {sortedPeople.length > 0 && <Faces people={sortedPeople} />}
                        <span className="n">{formatDurationShort(it.durationSeconds)}</span>
                      </span>
                    </button>

                    <span className="row-acts">
                      <button
                        type="button"
                        className="row-act"
                        aria-label="Abrir ata"
                        data-tip="Abrir ata"
                        onClick={(e) => {
                          e.stopPropagation();
                          onOpenMeeting(it.id, "notes");
                        }}
                      >
                        <Icons.note />
                      </button>
                      <button
                        type="button"
                        className="row-act"
                        aria-label="Abrir transcrição"
                        data-tip="Abrir transcrição"
                        onClick={(e) => {
                          e.stopPropagation();
                          onOpenMeeting(it.id, "transcript", query.trim() || undefined);
                        }}
                      >
                        <Icons.notes />
                      </button>
                      <MenuSpecButton spec={spec} ariaLabel="Organizar" />
                    </span>

                    {inlineTriage && (
                      <div className="triage-inline">
                        {passiveSugg ? (
                          <>
                            <Icons.folder />
                            <span>Faz parte de <b>{passiveSugg.name}</b>?</span>
                            <button
                              type="button"
                              className="btn s sm"
                              onClick={() => void acceptSuggestion(it, passiveSugg)}
                            >
                              Sim
                            </button>
                            <Menu.Root>
                              <Menu.Trigger className="btn g sm">Outro<Icons.chevDown /></Menu.Trigger>
                              <Menu.Portal>
                                <Menu.Positioner side="bottom" align="start" sideOffset={4} collisionPadding={8}>
                                  <Menu.Popup className="menu">
                                    <MenuSpecItems
                                      entries={[
                                        ...folders.map((f) => ({
                                          type: "item" as const,
                                          label: f.name,
                                          icon: <Icons.folder />,
                                          onSelect: () => { void call("org.addToFolder", { itemId: it.id, folderId: f.id }); },
                                        })),
                                        ...(folders.length > 0 ? [{ type: "separator" as const }] : []),
                                        ...templates.filter((t) => !folders.some((f) => f.id === t.id)).slice(0, 4).map((t) => ({
                                          type: "item" as const,
                                          label: `+ ${t.name}`,
                                          onSelect: () => { void call("org.createFolder", { name: t.name, templateId: t.id, origin: "template", itemId: it.id }); },
                                        })),
                                        ...(onNewProjectForItem ? [{
                                          type: "item" as const,
                                          label: "Novo projeto…",
                                          icon: <Icons.plus />,
                                          onSelect: () => onNewProjectForItem(it),
                                        }] : []),
                                      ]}
                                    />
                                  </Menu.Popup>
                                </Menu.Positioner>
                              </Menu.Portal>
                            </Menu.Root>
                            <button
                              type="button"
                              className="md-ia"
                              aria-label="Dispensar sugestão"
                              onClick={() => void call("org.dismissFilingSuggestion", { meetingId: it.id })}
                            >
                              <Icons.x />
                            </button>
                            <span className="why">{passiveSugg.reason}</span>
                          </>
                        ) : (
                          <Menu.Root>
                            <Menu.Trigger className="proj-chip">
                              <Icons.plus />
                              <span>Adicionar a um projeto</span>
                            </Menu.Trigger>
                            <Menu.Portal>
                              <Menu.Positioner side="bottom" align="start" sideOffset={4} collisionPadding={8}>
                                <Menu.Popup className="menu">
                                  <MenuSpecItems
                                    entries={[
                                      ...folders.map((f) => ({
                                        type: "item" as const,
                                        label: f.name,
                                        icon: <Icons.folder />,
                                        onSelect: () => { void call("org.addToFolder", { itemId: it.id, folderId: f.id }); },
                                      })),
                                      ...(onNewProjectForItem ? [{
                                        type: "item" as const,
                                        label: "Novo projeto…",
                                        icon: <Icons.plus />,
                                        onSelect: () => onNewProjectForItem(it),
                                      }] : []),
                                    ]}
                                  />
                                </Menu.Popup>
                              </Menu.Positioner>
                            </Menu.Portal>
                          </Menu.Root>
                        )}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        ))
      )}
    </>
  );
}

export function CompanyScreen({
  company,
  companies,
  people,
  items,
  folders,
  assignedFolder = null,
  selfEmails,
  ownDomains,
  headerMenu,
  rowMenuSpec,
  pendingAction = null,
  onClearPendingAction,
  onBack,
  onOpenPerson,
  onOpenMeeting,
  onAsk,
  onRemoveDomain,
  onAssignToProject,
}: {
  company: CompanySummary;
  companies: CompanySummary[];
  people: PersonSummary[];
  items: FeedItem[];
  folders: FolderSummary[];
  assignedFolder?: FolderSummary | null;
  selfEmails: Set<string>;
  ownDomains: string[];
  headerMenu: MenuSpec;
  rowMenuSpec: (item: FeedItem) => MenuSpec;
  pendingAction?: "link-person" | "add-domain" | null;
  onClearPendingAction?: () => void;
  onBack: () => void;
  onOpenPerson: (key: string) => void;
  onOpenMeeting: (id: string, tab: "notes" | "transcript", query?: string) => void;
  onAsk: () => void;
  onRemoveDomain?: (domain: string) => Promise<void>;
  onAssignToProject?: (folderId: string | null) => void;
}) {
  const companyId = company.id || `co_dom_${company.domain}`;
  const companyDomains = company.domains?.length ? company.domains : company.domain ? [company.domain] : [];
  const [peopleExpanded, setPeopleExpanded] = useState(false);
  const [maxPeopleVisible, setMaxPeopleVisible] = useState(6);
  const peopleListRef = useRef<HTMLUListElement>(null);
  const [linkPersonOpen, setLinkPersonOpen] = useState(false);
  const [addDomainOpen, setAddDomainOpen] = useState(false);
  const [statusNotice, setStatusNotice] = useState<{ label: string; undo?: () => Promise<boolean> } | null>(null);
  const [undoBusy, setUndoBusy] = useState(false);
  const timerRef = useRef<number | null>(null);
  const prevCompanyIdRef = useRef(companyId);

  useEffect(() => {
    if (prevCompanyIdRef.current === companyId) return;
    prevCompanyIdRef.current = companyId;
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    setStatusNotice(null);
    setUndoBusy(false);
    setPeopleExpanded(false);
  }, [companyId]);

  useEffect(() => {
    if (!pendingAction) return;
    if (pendingAction === "link-person") setLinkPersonOpen(true);
    else if (pendingAction === "add-domain") setAddDomainOpen(true);
    onClearPendingAction?.();
  }, [pendingAction, onClearPendingAction]);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) clearTimeout(timerRef.current);
    };
  }, []);

  const flashNotice = (label: string, undo?: () => Promise<boolean>) => {
    if (timerRef.current !== null) clearTimeout(timerRef.current);
    setUndoBusy(false);
    setStatusNotice({ label, undo });
    timerRef.current = window.setTimeout(() => {
      setStatusNotice(null);
      timerRef.current = null;
    }, 6000);
  };

  const companyMeetings = useMemo(
    () =>
      items.filter((it) => {
        if (it.kind !== "meeting") return false;
        if (it.companyIds !== undefined) {
          return it.companyIds.includes(companyId);
        }
        return (it.people ?? []).some((p) => {
          const d = emailDomain(p.email);
          return !!d && companyDomains.includes(d) && !selfEmails.has(p.email?.toLowerCase() ?? "");
        });
      }),
    [items, companyId, companyDomains, selfEmails]
  );

  // Authoritative visible members from Swift (falling back only to people summaries when omitted in fixtures).
  const companyPeople = useMemo(() => {
    if (company.members !== undefined) {
      return [...company.members]
        .map((m) => ({
          key: m.key,
          name: m.name,
          email: m.email,
          domain: m.domain,
          viaLink: Boolean(m.viaLink),
          count: m.count,
        }))
        .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
    }
    return people
      .filter((p) => p.companyId === companyId)
      .map((p) => ({
        key: p.key,
        name: p.name,
        email: p.email,
        domain: p.domain,
        viaLink: Boolean(p.viaLink),
        count: p.count,
      }))
      .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
  }, [company.members, people, companyId]);

  const priorityKeys = useMemo(() => new Set(companyPeople.map((p) => p.key.toLowerCase())), [companyPeople]);
  const stats = useMemo(() => computeEntityStats(companyMeetings), [companyMeetings]);

  useEffect(() => {
    const el = peopleListRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const update = () => {
      const w = el.clientWidth;
      if (w <= 0) return;
      const cols = Math.max(1, Math.floor((w + 4) / 204));
      setMaxPeopleVisible(cols * 2);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => observer.disconnect();
  }, [companyPeople.length]);

  const visiblePeople = peopleExpanded ? companyPeople : companyPeople.slice(0, maxPeopleVisible);

  return (
    <section className="md-shell">
      <div className="md-scroll">
        <div className="col md-page">
          <div className="md-top">
            <button type="button" className="scr-back" onClick={onBack}>
              <Icons.back />Início
            </button>
            <span className="md-acts">
              <button type="button" className="md-ia" aria-label={`Perguntar sobre ${company.name}`} data-tip={`Perguntar sobre ${company.name}`} onClick={onAsk}>
                <Icons.chat />
              </button>
              <MenuSpecButton spec={headerMenu} triggerClassName="md-ia" ariaLabel={`Opções de ${company.name}`} />
            </span>
          </div>

          <header className="ent-head">
            <div className="ent-mark">
              {company.domain ? (
                <CompanyMark domain={company.domain} name={company.name} className="h1-co" size={40} />
              ) : (
                <span className="h1-co letter" aria-hidden="true">{company.name.slice(0, 1).toUpperCase()}</span>
              )}
            </div>
            <div className="ent-head-w">
              <h1 className="ent-title">{company.name}</h1>
              <div className="ent-sub">
                {companyDomains.map((dom, idx) => (
                  <span key={dom} className="ent-dom">
                    {idx > 0 && <span className="md-sep" aria-hidden="true">·</span>}
                    <span className="md-link">{dom}</span>
                    {companyDomains.length > 1 && (
                      <button
                        type="button"
                        className="ent-dom-x"
                        aria-label={`Remover domínio ${dom}`}
                        onClick={() => {
                          void (async () => {
                            try {
                              if (onRemoveDomain) {
                                await onRemoveDomain(dom);
                              } else {
                                await call("org.removeCompanyDomain", { companyId, domain: dom });
                              }
                            } catch (err) {
                              flashNotice(err instanceof Error ? err.message : "Não foi possível remover o domínio.");
                            }
                          })();
                        }}
                      >
                        <Icons.x />
                      </button>
                    )}
                  </span>
                ))}
                <AddDomainPopover
                  company={company}
                  companies={companies}
                  items={items}
                  open={addDomainOpen}
                  onOpenChange={setAddDomainOpen}
                  onAdded={(label) => flashNotice(label)}
                  trigger={
                    <button type="button" className="md-link ent-add-dom">
                      + Adicionar domínio
                    </button>
                  }
                />
                {onAssignToProject && (folders.length > 0 || assignedFolder) && (
                  <>
                    <span className="md-sep" aria-hidden="true">·</span>
                    <Menu.Root>
                      <Menu.Trigger
                        type="button"
                        className="md-link ent-proj-chip"
                        data-tip={assignedFolder ? "Trocar projeto" : "Atribuir a um projeto"}
                      >
                        <Icons.folder />
                        <span>{assignedFolder ? assignedFolder.name : "Adicionar a um projeto"}</span>
                      </Menu.Trigger>
                      <Menu.Portal>
                        <Menu.Positioner side="bottom" align="start" sideOffset={4} collisionPadding={8}>
                          <Menu.Popup className="menu">
                            {folders.map((f) => (
                              <Menu.Item key={f.id} className="mi" onClick={() => onAssignToProject(f.id)}>
                                <Icons.folder />
                                <span>{f.name}</span>
                                {assignedFolder?.id === f.id && <Icons.check />}
                              </Menu.Item>
                            ))}
                            {assignedFolder && (
                              <>
                                <Menu.Separator className="msep" />
                                <Menu.Item className="mi" onClick={() => onAssignToProject(null)}>
                                  <span>Tirar do projeto</span>
                                </Menu.Item>
                              </>
                            )}
                          </Menu.Popup>
                        </Menu.Positioner>
                      </Menu.Portal>
                    </Menu.Root>
                  </>
                )}
              </div>
            </div>
          </header>

          <dl className="ent-stats">
            <div>
              <dt className="eyebrow">Reuniões</dt>
              <dd>{stats.meetings}</dd>
            </div>
            <div>
              <dt className="eyebrow">Tempo em reunião</dt>
              <dd>{stats.timeMet}</dd>
            </div>
            <div>
              <dt className="eyebrow">Última reunião</dt>
              <dd title={stats.lastMetFull}>{stats.lastMet}</dd>
            </div>
            <div>
              <dt className="eyebrow">Pessoas</dt>
              <dd>{companyPeople.length}</dd>
            </div>
          </dl>

          {company.ruleOffer && (
            <div className="ent-rule-offer">
              <span>
                Sempre arquivar as reuniões de <b>{company.name}</b> em <b>{company.ruleOffer.folderName}</b>?
              </span>
              <button
                type="button"
                className="btn s sm"
                onClick={() => void call("org.setEntityRule", { kind: "company", value: companyId, folderId: company.ruleOffer!.folderId })}
              >
                Sempre
              </button>
              <button
                type="button"
                className="btn g sm"
                onClick={() => void call("org.dismissRuleOffer", { companyId })}
              >
                Agora não
              </button>
            </div>
          )}

          <section className="ent-sec">
            <div className="ent-sec-h">
              <h2 className="md-h">
                Pessoas <span className="md-dim">{companyPeople.length}</span>
              </h2>
              <LinkPersonPopover
                company={company}
                people={people}
                items={items}
                ownDomains={ownDomains}
                open={linkPersonOpen}
                onOpenChange={setLinkPersonOpen}
                onLinked={({ label, undo }) => flashNotice(label, undo)}
                trigger={
                  <button type="button" className="btn g sm">
                    + Vincular pessoa
                  </button>
                }
              />
            </div>

            {companyPeople.length > 0 && (
              <>
                <ul
                  ref={peopleListRef}
                  className="co-people"
                  aria-label={`Pessoas de ${company.name}`}
                >
                  {visiblePeople.map((p) => (
                    <li key={p.key}>
                      <button
                        type="button"
                        data-ctx="person"
                        data-ctx-id={p.key}
                        title={p.email ?? undefined}
                        onClick={() => onOpenPerson(p.key)}
                      >
                        <PersonFace className="face" name={p.name} email={p.email} letters={2} />
                        <span className="co-p-n">{p.name}</span>
                        {p.viaLink && p.domain && <span className="co-p-x">{p.domain}</span>}
                        <span className="co-p-c">{p.count}</span>
                      </button>
                    </li>
                  ))}
                </ul>
                {companyPeople.length > maxPeopleVisible && (
                  <button
                    type="button"
                    className="co-people-more"
                    onClick={() => setPeopleExpanded((e) => !e)}
                  >
                    {peopleExpanded ? "Mostrar menos" : `Mostrar todas (${companyPeople.length})`}
                  </button>
                )}
              </>
            )}

            {statusNotice && (
              <div className="ent-status" role="status">
                <span>{statusNotice.label}</span>
                {statusNotice.undo && (
                  <button
                    type="button"
                    className="md-link"
                    disabled={undoBusy}
                    onClick={async () => {
                      const fn = statusNotice.undo;
                      if (!fn || undoBusy) return;
                      if (timerRef.current !== null) {
                        clearTimeout(timerRef.current);
                        timerRef.current = null;
                      }
                      setUndoBusy(true);
                      try {
                        const applied = await fn();
                        if (applied) {
                          setStatusNotice(null);
                        } else {
                          flashNotice("Não foi possível desfazer porque uma alteração mais recente a substituiu.");
                        }
                      } catch (err) {
                        const msg = err instanceof Error ? err.message : "Não foi possível desfazer.";
                        setStatusNotice({ label: msg, undo: fn });
                      } finally {
                        setUndoBusy(false);
                      }
                    }}
                  >
                    {undoBusy ? "Desfazendo…" : "Desfazer"}
                  </button>
                )}
              </div>
            )}

            {company.linkSuggestion && (
              <div className="ent-sugg">
                <span className="sugg">
                  <button
                    type="button"
                    className="sugg-add"
                    onClick={async () => {
                      const s = company.linkSuggestion!;
                      try {
                        const res = await call("org.setPersonCompany", {
                          email: s.email,
                          companyId,
                          companyName: company.name,
                        });
                        if (res.changed === false || !res.undo) {
                          flashNotice(`${s.name} já está vinculado(a)`);
                          return;
                        }
                        const undoPayload = res.undo;
                        flashNotice(`${s.name} vinculado(a)`, async () => {
                          const undoRes = await call("org.undoCompanyLink", undoPayload);
                          return undoRes.changed !== false;
                        });
                      } catch (err) {
                        flashNotice(err instanceof Error ? err.message : "Não foi possível vincular a pessoa.");
                      }
                    }}
                  >
                    <Icons.plus />
                    Vincular {company.linkSuggestion.name} ({emailDomain(company.linkSuggestion.email)})?
                  </button>
                  <button
                    type="button"
                    className="sugg-x"
                    aria-label={`Dispensar sugestão de vínculo de ${company.linkSuggestion.name}`}
                    onClick={() => void call("org.dismissPersonLink", { companyId, email: company.linkSuggestion!.email })}
                  >
                    <Icons.x />
                  </button>
                </span>
                <span className="why">{company.linkSuggestion.reason}</span>
              </div>
            )}
          </section>

          <MeetingTimeline
            title={company.name}
            meetings={companyMeetings}
            folders={folders}
            selfEmails={selfEmails}
            priorityPersonKeys={priorityKeys}
            rowMenuSpec={rowMenuSpec}
            onOpenMeeting={onOpenMeeting}
            showNextFor={company.name}
            emptyMessage={`Nenhuma reunião com ${company.name} ainda. Elas aparecem aqui depois da primeira chamada.`}
          />
        </div>
      </div>
    </section>
  );
}

export function PersonScreen({
  person,
  allPeople,
  companies,
  items,
  folders,
  selfEmails,
  headerMenu,
  rowMenuSpec,
  onBack,
  onOpenPerson,
  onOpenCompany,
  onOpenMeeting,
  onAsk,
}: {
  person: PersonSummary;
  allPeople: PersonSummary[];
  companies: CompanySummary[];
  items: FeedItem[];
  folders: FolderSummary[];
  selfEmails: Set<string>;
  headerMenu: MenuSpec;
  rowMenuSpec: (item: FeedItem) => MenuSpec;
  onBack: () => void;
  onOpenPerson: (key: string) => void;
  onOpenCompany: (idOrDomain: string) => void;
  onOpenMeeting: (id: string, tab: "notes" | "transcript", query?: string) => void;
  onAsk: () => void;
}) {
  const target = person.key.toLowerCase();
  const personMeetings = useMemo(
    () =>
      items.filter(
        (it) =>
          it.kind === "meeting" &&
          (it.people ?? []).some((p) => (p.email?.toLowerCase() ?? p.name?.toLowerCase()) === target)
      ),
    [items, target]
  );

  const stats = useMemo(() => computeEntityStats(personMeetings), [personMeetings]);
  const oftenWith = useMemo(
    () => findOftenWithPeople(person.key, personMeetings, allPeople, selfEmails, 6),
    [person.key, personMeetings, allPeople, selfEmails]
  );
  const company = useMemo(
    () =>
      person.companyId
        ? companies.find((c) => (c.id || `co_dom_${c.domain}`) === person.companyId)
        : undefined,
    [companies, person.companyId]
  );

  return (
    <section className="md-shell">
      <div className="md-scroll">
        <div className="col md-page">
          <div className="md-top">
            <button type="button" className="scr-back" onClick={onBack}>
              <Icons.back />Início
            </button>
            <span className="md-acts">
              <button type="button" className="md-ia" aria-label={`Perguntar sobre ${person.name}`} data-tip={`Perguntar sobre ${person.name}`} onClick={onAsk}>
                <Icons.chat />
              </button>
              <MenuSpecButton spec={headerMenu} triggerClassName="md-ia" ariaLabel={`Opções de ${person.name}`} />
            </span>
          </div>

          <header className="ent-head">
            <div className="ent-mark">
              <PersonFace className="face h1-face" name={person.name} email={person.email} letters={2} />
            </div>
            <div className="ent-head-w">
              <h1 className="ent-title">{person.name}</h1>
              <div className="ent-sub">
                {person.email && <span>{person.email}</span>}
                {person.email && <span className="md-sep" aria-hidden="true">·</span>}
                {company ? (
                  <>
                    <button
                      type="button"
                      className="md-link ent-co-chip"
                      onClick={() => onOpenCompany(company.id || company.domain)}
                    >
                      {company.domain && <CompanyMark domain={company.domain} name={company.name} size={14} className="nav-co" />}
                      <span>{company.name}</span>
                    </button>
                    <CompanyPickerPopover
                      person={person}
                      companies={companies}
                      trigger={<button type="button" className="md-link ent-add-dom">Trocar</button>}
                    />
                  </>
                ) : (
                  <CompanyPickerPopover
                    person={person}
                    companies={companies}
                    trigger={<button type="button" className="md-link">Definir empresa</button>}
                  />
                )}
              </div>
            </div>
          </header>

          <dl className="ent-stats">
            <div>
              <dt className="eyebrow">Reuniões</dt>
              <dd>{stats.meetings}</dd>
            </div>
            <div>
              <dt className="eyebrow">Tempo em reunião</dt>
              <dd>{stats.timeMet}</dd>
            </div>
            <div>
              <dt className="eyebrow">Última reunião</dt>
              <dd title={stats.lastMetFull}>{stats.lastMet}</dd>
            </div>
            <div>
              <dt className="eyebrow">Primeira reunião</dt>
              <dd title={stats.firstMetFull}>{stats.firstMet}</dd>
            </div>
          </dl>

          {oftenWith.length > 0 && (
            <section className="ent-sec">
              <h2 className="md-h">Costuma estar com</h2>
              <div className="often-pills">
                {oftenWith.map((co) => (
                  <button
                    key={co.key}
                    type="button"
                    className="md-pill"
                    data-ctx="person"
                    data-ctx-id={co.key}
                    title={co.email ?? undefined}
                    onClick={() => onOpenPerson(co.key)}
                  >
                    <PersonFace className="face md-face" name={co.name} email={co.email} letters={2} />
                    <span className="md-pill-n">{co.name}</span>
                  </button>
                ))}
              </div>
            </section>
          )}

          <MeetingTimeline
            title={person.name}
            meetings={personMeetings}
            folders={folders}
            selfEmails={selfEmails}
            rowMenuSpec={rowMenuSpec}
            onOpenMeeting={onOpenMeeting}
            showNextFor={person.name}
            emptyMessage={`Nenhuma reunião com ${person.name} ainda. Elas aparecem aqui depois da primeira chamada.`}
          />
        </div>
      </div>
    </section>
  );
}

/** Batch triage view for unfiled meetings from the last 30 days.
 *  Supports j/k navigation and `y` to accept the top project suggestion. */
export function UnfiledScreen({
  meetings,
  folders,
  templates,
  selfEmails,
  rowMenuSpec,
  onBack,
  onOpenMeeting,
  onNewProjectForItem,
}: {
  meetings: FeedItem[];
  folders: FolderSummary[];
  templates: ProjectTemplateSummary[];
  selfEmails: Set<string>;
  rowMenuSpec: (item: FeedItem) => MenuSpec;
  onBack: () => void;
  onOpenMeeting: (id: string, tab: "notes" | "transcript", query?: string) => void;
  onNewProjectForItem: (item: FeedItem) => void;
}) {
  return (
    <section className="md-shell">
      <div className="md-scroll">
        <div className="col md-page">
          <div className="md-top">
            <button type="button" className="scr-back" onClick={onBack}>
              <Icons.back />Início
            </button>
          </div>
          <header className="ent-head no-mark">
            <div className="ent-head-w">
              <h1 className="ent-title">Reuniões sem projeto</h1>
              <div className="ent-sub">
                <span>Últimos 30 dias · aperte j/k para navegar e y para aceitar a sugestão</span>
              </div>
            </div>
          </header>

          <MeetingTimeline
            title="Sem projeto"
            meetings={meetings}
            folders={folders}
            selfEmails={selfEmails}
            rowMenuSpec={rowMenuSpec}
            onOpenMeeting={onOpenMeeting}
            inlineTriage
            templates={templates}
            onNewProjectForItem={onNewProjectForItem}
            emptyMessage="Todas as reuniões recentes estão organizadas em projetos."
          />
        </div>
      </div>
    </section>
  );
}

/** Meetings-only aggregated view for a Project folder: directly filed meetings
 *  plus all historical meetings of attributed companies and filing rules, each labeled by company. */
export function ProjectScreen({
  folder,
  folders,
  rules,
  companies,
  sidebarCompanies,
  items,
  selfEmails,
  headerMenu,
  rowMenuSpec,
  onBack,
  onOpenCompany,
  onOpenMeeting,
  onAsk,
  onAddCompany,
  onRemoveCompany,
  onOpenRules,
}: {
  folder: FolderSummary;
  folders: FolderSummary[];
  rules: FilingRuleDTO[];
  companies: CompanySummary[];
  sidebarCompanies?: CompanySummary[];
  items: FeedItem[];
  selfEmails: Set<string>;
  headerMenu: MenuSpec;
  rowMenuSpec: (item: FeedItem) => MenuSpec;
  onBack: () => void;
  onOpenCompany: (idOrDomain: string) => void;
  onOpenMeeting: (id: string, tab: "notes" | "transcript", query?: string) => void;
  onAsk: (meetings: FeedItem[]) => void;
  onAddCompany: (company: CompanySummary) => void;
  onRemoveCompany: (company: CompanySummary) => void;
  onOpenRules: () => void;
}) {
  const visibleCompanies = sidebarCompanies ?? companies;
  const liveFolderIds = useMemo(() => new Set(folders.map((f) => f.id)), [folders]);
  const projectMeetings = useMemo(
    () => getProjectMeetings({ folderId: folder.id, items, rules, companies, selfEmails }),
    [folder.id, items, rules, companies, selfEmails]
  );
  const grouped = useMemo(
    () => groupCompaniesByProject(visibleCompanies, rules, folders),
    [visibleCompanies, rules, folders]
  );
  const attributed = grouped.byFolderId.get(folder.id) ?? [];
  const addable = useMemo(
    () =>
      visibleCompanies.filter((co) => {
        const r = findCompanyProjectRule(co, rules, liveFolderIds);
        return r?.folderId !== folder.id;
      }),
    [visibleCompanies, rules, liveFolderIds, folder.id]
  );
  const stats = useMemo(() => computeEntityStats(projectMeetings), [projectMeetings]);
  const distinctCompanyCount = useMemo(() => {
    const ids = new Set<string>();
    for (const co of attributed) {
      const cid = canonicalCompanyId(co).toLowerCase();
      if (cid) ids.add(cid);
    }
    for (const m of projectMeetings) {
      for (const co of meetingDestination(m, folders, companies).companies) {
        const cid = canonicalCompanyId(co).toLowerCase();
        if (cid) ids.add(cid);
      }
    }
    return ids.size;
  }, [attributed, projectMeetings, folders, companies]);

  return (
    <section className="md-shell">
      <div className="md-scroll">
        <div className="col md-page">
          <div className="md-top">
            <button type="button" className="scr-back" onClick={onBack}>
              <Icons.back />Início
            </button>
            <span className="md-acts">
              <button
                type="button"
                className="md-ia"
                aria-label={`Perguntar sobre ${folder.name}`}
                data-tip={`Perguntar sobre ${folder.name}`}
                onClick={() => onAsk(projectMeetings)}
              >
                <Icons.chat />
              </button>
              <MenuSpecButton spec={headerMenu} triggerClassName="md-ia" ariaLabel={`Opções de ${folder.name}`} />
            </span>
          </div>

          <header className="ent-head">
            <div className="ent-mark">
              <span className="h1-co tile ent-folder-mark" aria-hidden="true">
                <Icons.folder />
              </span>
            </div>
            <div className="ent-head-w">
              <h1 className="ent-title">{folder.name}</h1>
              <div className="proj-companies" aria-label="Empresas e regras do projeto">
                {attributed.map((co) => {
                  const cid = co.id || co.domain;
                  return (
                    <span key={cid} className="proj-co-chip">
                      <button
                        type="button"
                        className="proj-co-btn"
                        onClick={() => onOpenCompany(cid)}
                      >
                        {co.domain && <CompanyMark domain={co.domain} name={co.name} size={14} className="nav-co" />}
                        <span>{co.name}</span>
                      </button>
                      <button
                        type="button"
                        className="proj-co-x"
                        aria-label={`Tirar ${co.name} de ${folder.name}`}
                        data-tip="Tirar do projeto"
                        onClick={() => onRemoveCompany(co)}
                      >
                        <Icons.x />
                      </button>
                    </span>
                  );
                })}
                {addable.length > 0 && (
                  <Menu.Root>
                    <Menu.Trigger type="button" className="proj-chip proj-co-add">
                      <Icons.plus />
                      <span>Adicionar empresa</span>
                    </Menu.Trigger>
                    <Menu.Portal>
                      <Menu.Positioner side="bottom" align="start" sideOffset={4} collisionPadding={8}>
                        <Menu.Popup className="menu">
                          {addable.map((co) => {
                            const r = findCompanyProjectRule(co, rules, liveFolderIds);
                            const curFolder = r ? folders.find((f) => f.id === r.folderId) : null;
                            return (
                              <Menu.Item
                                key={co.id || co.domain}
                                className="mi"
                                onClick={() => onAddCompany(co)}
                              >
                                {co.domain && <CompanyMark domain={co.domain} name={co.name} size={14} className="nav-co" />}
                                <span>{co.name}</span>
                                {curFolder && <small>{curFolder.name}</small>}
                              </Menu.Item>
                            );
                          })}
                        </Menu.Popup>
                      </Menu.Positioner>
                    </Menu.Portal>
                  </Menu.Root>
                )}
                <button
                  type="button"
                  className="proj-chip proj-co-add"
                  onClick={onOpenRules}
                >
                  <Icons.folder />
                  <span>Regras de organização</span>
                </button>
              </div>
            </div>
          </header>

          <dl className="ent-stats">
            <div>
              <dt className="eyebrow">Reuniões</dt>
              <dd>{stats.meetings}</dd>
            </div>
            <div>
              <dt className="eyebrow">Tempo em reunião</dt>
              <dd>{stats.timeMet}</dd>
            </div>
            <div>
              <dt className="eyebrow">Última reunião</dt>
              <dd title={stats.lastMetFull}>{stats.lastMet}</dd>
            </div>
            <div>
              <dt className="eyebrow">Empresas</dt>
              <dd>{distinctCompanyCount}</dd>
            </div>
          </dl>

          <SectionWelcome section="folders" />

          <MeetingTimeline
            title={folder.name}
            meetings={projectMeetings}
            folders={folders}
            companies={companies}
            selfEmails={selfEmails}
            filterMode="company"
            rowBadgeMode="company"
            rowMenuSpec={rowMenuSpec}
            onOpenMeeting={onOpenMeeting}
            emptyMessage="Nenhuma reunião aqui ainda. Arraste uma reunião ou uma empresa para este projeto na barra lateral, ou adicione uma empresa acima."
          />
        </div>
      </div>
    </section>
  );
}
