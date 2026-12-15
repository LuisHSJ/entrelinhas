import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Keycap } from "./Keys";
import { Dialog } from "@base-ui/react/dialog";
import { call, type FeedItem } from "../bridge";
import { Icons } from "./Icons";

/** One thing ⌘K can do: go somewhere, or run an action. */
export interface Command {
  id: string;
  group: "Actions" | "Go to";
  label: string;
  icon?: ReactNode;
  /** Extra words that should find this command (not shown). */
  keywords?: string;
  shortcut?: string;
  run: () => void;
}

type Entry =
  | { kind: "command"; key: string; group: string; command: Command }
  | { kind: "item"; key: string; group: string; item: FeedItem; snippet?: string };

/** The list scrolls, so the results are not cut at a handful: a search shows what it found. */
const MAX_RESULTS = 30;
const norm = (s: string) => s.toLowerCase().normalize("NFKD").replace(/[̀-ͯ]/g, "");

/** Every word of the query appears somewhere in the haystack. */
function matches(haystack: string, words: string[]): boolean {
  const h = norm(haystack);
  return words.every((w) => h.includes(w));
}

const itemTitle = (it: FeedItem) => (it.kind === "dictation" || it.kind === "command" ? it.text : it.title || it.text);
const KIND: Record<FeedItem["kind"], string> = { dictation: "Ditado", command: "Comando", meeting: "Reunião", memo: "Memo" };
/** Shown group headers. The group values themselves ("Actions", "Go to", "Results") stay internal. */
const GROUP_LABEL: Record<string, string> = { Actions: "Ações", "Go to": "Ir para", Results: "Resultados" };
const groupLabel = (group: string) => GROUP_LABEL[group] ?? group;
const when = (iso: string) => new Date(iso).toLocaleDateString("pt-BR", { day: "numeric", month: "short" });

/** ⌘K: jump anywhere, run any action, or find something you said. */
export function CommandPalette({ open, onOpenChange, commands, items, onOpenItem }: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  commands: Command[];
  items: FeedItem[];
  onOpenItem: (item: FeedItem) => void;
}) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);

  // Every open starts fresh.
  useEffect(() => { if (open) { setQuery(""); setActive(0); } }, [open]);

  // Words said inside a meeting or a dictation (not only titles): asked of the app, a moment
  // after the typing stops. Each hit brings the passage where the words are.
  const [content, setContent] = useState<{ query: string; snippets: Map<string, string> } | null>(null);
  useEffect(() => {
    const q = query.trim();
    if (!open || q.length < 2) { setContent(null); return; }
    let stale = false;
    const id = setTimeout(() => {
      call("search.content", { query: q }).then(
        (r) => { if (!stale) setContent({ query: q, snippets: new Map(r.hits.map((h) => [h.id, h.snippet])) }); },
        () => undefined,
      );
    }, 180);
    return () => { stale = true; clearTimeout(id); };
  }, [open, query]);

  const entries = useMemo<Entry[]>(() => {
    const snippets = content && content.query === query.trim() ? content.snippets : null;
    const words = norm(query).split(/\s+/).filter(Boolean);
    // The Settings pages ("settings:…") are found by typing; unasked, one "Configurações" row is enough.
    const cmds = commands.filter((c) => (words.length ? matches(`${c.label} ${c.keywords ?? ""} ${groupLabel(c.group)}`, words) : !c.id.startsWith("settings:")));
    const out: Entry[] = [];
    // With a query, matching notes come first: that's usually what you typed for.
    if (words.length) {
      items
        .filter((it) => (snippets?.has(it.id) ?? false) || matches(`${itemTitle(it)} ${it.title} ${it.text} ${it.appName ?? ""} ${(it.tags ?? []).map((t) => `#${t} ${t}`).join(" ")} ${(it.people ?? []).map((p) => `${p.name ?? ""} ${p.email ?? ""}`).join(" ")}`, words))
        .slice(0, MAX_RESULTS)
        .forEach((item) => out.push({ kind: "item", key: `i:${item.id}`, group: "Results", item, snippet: snippets?.get(item.id) }));
    }
    for (const group of ["Actions", "Go to"] as const) {
      cmds.filter((c) => c.group === group).forEach((command) => out.push({ kind: "command", key: `c:${command.id}`, group, command }));
    }
    return out;
  }, [query, commands, items, content]);

  useEffect(() => { setActive(0); }, [query]);
  useEffect(() => {
    listRef.current?.querySelector<HTMLElement>(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const choose = (e: Entry | undefined) => {
    if (!e) return;
    onOpenChange(false);
    // Let the dialog close (and hand focus back) before the action moves things.
    requestAnimationFrame(() => (e.kind === "item" ? onOpenItem(e.item) : e.command.run()));
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    const n = entries.length;
    if (e.key === "ArrowDown" || (e.ctrlKey && e.key === "n")) { e.preventDefault(); if (n) setActive((a) => (a + 1) % n); }
    else if (e.key === "ArrowUp" || (e.ctrlKey && e.key === "p")) { e.preventDefault(); if (n) setActive((a) => (a - 1 + n) % n); }
    else if (e.key === "Enter") { e.preventDefault(); choose(entries[active]); }
  };

  let lastGroup = "";
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim cmdk-scrim" />
        <Dialog.Popup className="cmdk" aria-label="Menu de comandos">
          <div className="cmdk-in">
            <Icons.search />
            <input
              autoFocus
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={onKeyDown}
              placeholder="Busque no acervo ou digite um comando"
              aria-label="Busque no acervo ou digite um comando"
              role="combobox"
              aria-expanded="true"
              aria-controls="cmdk-list"
              aria-activedescendant={entries[active] ? `cmdk-${entries[active].key}` : undefined}
              spellCheck={false}
            />
            <Keycap size="inline" k={{ id: "other", text: "esc" }} />
          </div>
          <div className="cmdk-list" id="cmdk-list" role="listbox" ref={listRef} aria-label="Resultados">
            {entries.length === 0 && <div className="cmdk-empty">Nada encontrado para “{query}”.</div>}
            {entries.map((e, i) => {
              const header = e.group !== lastGroup ? <div className="cmdk-h eyebrow" role="presentation">{groupLabel(e.group)}</div> : null;
              lastGroup = e.group;
              const Icon = e.kind === "item" ? Icons[e.item.kind] : null;
              return (
                <div key={e.key} role="presentation">
                  {header}
                  <div
                    id={`cmdk-${e.key}`}
                    role="option"
                    aria-selected={i === active}
                    data-index={i}
                    className="cmdk-o"
                    onMouseMove={() => { if (i !== active) setActive(i); }}
                    onClick={() => choose(e)}
                  >
                    {e.kind === "item" ? (
                      <>
                        <span className="cmdk-ic">{Icon && <Icon />}</span>
                        <span className="cmdk-l">
                          {itemTitle(e.item)}
                          {/* The passage found, when the words are in the content and not in the title. */}
                          {e.snippet && e.item.kind === "meeting" && <span className="cmdk-snip">{e.snippet}</span>}
                        </span>
                        <small>{KIND[e.item.kind]} · {when(e.item.date)}</small>
                      </>
                    ) : (
                      <>
                        <span className="cmdk-ic">{e.command.icon}</span>
                        <span className="cmdk-l">{e.command.label}</span>
                        {e.command.shortcut && <small>{e.command.shortcut}</small>}
                      </>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
