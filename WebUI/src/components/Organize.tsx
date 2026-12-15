import { useEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { PersonFace, useDomainIcon } from "./PersonFace";
import { BrandMark, luminance } from "./AppLogo";
import { resolveBrand, type BrandSource } from "../brands";
import { companyGlyph } from "../companies";
import { Menu } from "@base-ui/react/menu";
import { Dialog } from "@base-ui/react/dialog";
import { AlertDialog } from "@base-ui/react/alert-dialog";
import { Popover } from "@base-ui/react/popover";
import {
  call,
  type CompanySummary,
  type FeedItem,
  type FilingRuleDTO,
  type FolderSummary,
  type HideableSection,
  type PersonSummary,
  type ProjectTemplateSummary,
  type SidebarOrder,
  type SidebarSection as SidebarSectionKey,
  type SidebarSortMode,
  type Suggestion,
  type TagSummary,
} from "../bridge";
import { reorderIds } from "../sidebarOrder";
import { MenuSpecButton, type MenuEntry, type MenuSpec } from "./ContextMenu";
import { COMMANDS_HIDDEN } from "../screens/Settings";
import { Icons } from "./Icons";
import { byPlatform, fileManagerName, isWindowsPlatform, modShortcut } from "../platform";
import {
  canonicalCompanyId,
  diffAddedTags,
  enqueueAutoTag,
  enqueueTagEdit,
  findCompanyProjectRule,
  getItemTags,
  groupCompaniesByProject,
  hashTags,
  LARGE_IMPACT_THRESHOLD,
  MAX_TAG_LENGTH,
  meetingDestination,
  mergeTagLists,
  normalizeTag,
  subscribeItemTags,
  suggestMeetingTags,
  validateTag,
  type CompanyProjectDropImpact,
} from "../organization";

// Projects, tags, companies, and people: the organize layer over meetings,
// memos and dictations. Swift owns the data (OrganizationStore + MeetingFolderStore);
// these helpers issue org.* RPC calls.

export const ITEM_MIME = "application/x-entrelinhas-item";
export const FOLDER_MIME = "application/x-entrelinhas-folder";
export const COMPANY_MIME = "application/x-entrelinhas-company";

export async function acceptSuggestion(item: FeedItem, s: Suggestion) {
  if (s.kind === "folder" && s.folderID) await call("org.addToFolder", { itemId: item.id, folderId: s.folderID });
  else await call("org.createFolder", { name: s.name, itemId: item.id });
}

export const initials = (name: string) =>
  name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]!.toUpperCase())
    .join("");

/** Up to three non-self people as overlapping initials; the rest as "+n". */
export function Faces({
  people,
  max = 3,
  selfEmails,
}: {
  people: { name: string | null; email: string | null }[];
  max?: number;
  selfEmails?: Set<string>;
}) {
  const visible = selfEmails
    ? people.filter((p) => !p.email || !selfEmails.has(p.email.toLowerCase()))
    : people;
  const shown = visible.slice(0, max);
  const extra = visible.length - shown.length;
  if (!visible.length) return null;
  const label = visible.map((p) => p.name ?? p.email).join(", ");
  return (
    <span className="faces-sm" role="img" aria-label={label} title={label}>
      {shown.map((p, i) => (
        <PersonFace key={i} name={p.name} email={p.email} />
      ))}
      {extra > 0 && <span className="face more">+{extra}</span>}
    </span>
  );
}

/** One-click project suggestion chip shown inside an expanded row. */
export function SuggestionChip({ item, onDismiss }: { item: FeedItem; onDismiss: () => void }) {
  const s = item.suggestions?.[0];
  const [busy, setBusy] = useState(false);
  if (!s) return null;
  return (
    <span className="sugg" title={s.reason}>
      <button
        className="sugg-add"
        disabled={busy}
        onClick={async (e) => {
          e.stopPropagation();
          setBusy(true);
          try {
            await acceptSuggestion(item, s);
          } finally {
            setBusy(false);
          }
        }}
      >
        <Icons.folder />
        {s.kind === "newFolder" ? `Novo projeto “${s.name}”` : `Incluir em ${s.name}`}
      </button>
      <button className="sugg-x" aria-label={`Dispensar sugestão ${s.name}`} onClick={(e) => { e.stopPropagation(); onDismiss(); }}>
        <Icons.x />
      </button>
    </span>
  );
}

export interface ItemMenuActions {
  onOpenNotes?: (item: FeedItem) => void;
  onOpenTranscript?: (item: FeedItem) => void;
  onContinueMeeting?: (item: FeedItem) => void;
  onAsk?: (item: FeedItem) => void;
  onExpandToggle?: (item: FeedItem) => void;
  expanded?: boolean;
  onRunCommand?: (item: FeedItem) => void;
  commandBotName?: string;
  onRevealCommandFolder?: (path: string) => void;
  onNewFolder: (item: FeedItem) => void;
  onEditTags: (item: FeedItem) => void;
  onAutoTag?: (item: FeedItem) => void;
  showTags?: boolean;
  appleNotes?: { synced: boolean; copied?: boolean; busy?: boolean; onSelect: () => void };
  onDelete?: (item: FeedItem) => void;
}

/** Shared declarative builder for both row right-click context menus and `⋯` buttons. */
export function buildItemMenuSpec(item: FeedItem, folders: FolderSummary[], actions: ItemMenuActions): MenuSpec {
  const current = item.folderIds?.[0] ?? "";
  const isMeeting = item.kind === "meeting";
  const isCommand = item.kind === "command";
  const isMemo = item.kind === "memo";
  const isDictation = item.kind === "dictation";
  const suggestion = isMeeting && !current ? item.suggestions?.[0] : undefined;
  const entries: MenuEntry[] = [];

  if (isMeeting) {
    if (suggestion) {
      entries.push({
        type: "item",
        label: suggestion.kind === "newFolder" ? `Novo projeto “${suggestion.name}”` : `Incluir em ${suggestion.name}`,
        icon: <Icons.folder />,
        hint: "Sugerido",
        onSelect: () => { void acceptSuggestion(item, suggestion); },
      });
      entries.push({ type: "separator" });
    }
    if (actions.onOpenNotes) {
      entries.push({
        type: "item",
        label: "Abrir ata",
        icon: <Icons.note />,
        shortcut: "↵",
        onSelect: () => actions.onOpenNotes!(item),
      });
    }
    if (actions.onOpenTranscript) {
      entries.push({
        type: "item",
        label: "Abrir transcrição",
        icon: <Icons.notes />,
        onSelect: () => actions.onOpenTranscript!(item),
      });
    }
    if (actions.onContinueMeeting && !isWindowsPlatform()) {
      entries.push({
        type: "item",
        label: "Continuar gravação",
        icon: <Icons.record />,
        onSelect: () => actions.onContinueMeeting!(item),
      });
    }
    if (actions.onAsk && item.hasTranscript) {
      entries.push({
        type: "item",
        label: "Perguntar sobre esta reunião…",
        icon: <Icons.chat />,
        onSelect: () => actions.onAsk!(item),
      });
    }
    if (actions.onOpenNotes || actions.onOpenTranscript) {
      entries.push({ type: "separator" });
    }

    const projectOptions = folders.map((f) => ({ value: f.id, label: f.name }));
    const moveEntries: MenuEntry[] = [
      ...(suggestion
        ? [
            {
              type: "item" as const,
              label: suggestion.kind === "newFolder" ? `Novo projeto “${suggestion.name}”` : suggestion.name,
              icon: <Icons.folder />,
              hint: "Sugerido",
              onSelect: () => { void acceptSuggestion(item, suggestion); },
            },
            { type: "separator" as const },
          ]
        : []),
      ...(projectOptions.length > 0
        ? [
            {
              type: "radio" as const,
              value: current,
              options: projectOptions,
              onValueChange: (v: string) => {
                if (v) void call("org.addToFolder", { itemId: item.id, folderId: v });
              },
            },
            { type: "separator" as const },
          ]
        : []),
      {
        type: "item",
        label: "Novo projeto…",
        icon: <Icons.plus />,
        onSelect: () => actions.onNewFolder(item),
      },
      ...(current
        ? [
            {
              type: "item" as const,
              label: "Remover do projeto",
              icon: <Icons.x />,
              onSelect: () => { void call("org.removeFromFolder", { itemId: item.id, folderId: current }); },
            },
          ]
        : []),
    ];

    entries.push({
      type: "submenu",
      label: "Mover para projeto",
      icon: <Icons.folder />,
      entries: moveEntries,
    });
    if (actions.showTags !== false) {
      entries.push({
        type: "item",
        label: item.tags?.length ? "Etiquetas…" : "Adicionar etiquetas…",
        icon: <Icons.tag />,
        onSelect: () => actions.onEditTags(item),
      });
      if (actions.onAutoTag) {
        entries.push({
          type: "item",
          label: "Etiquetar a partir da ata",
          icon: <Icons.tag />,
          onSelect: () => actions.onAutoTag!(item),
        });
      }
    }
    entries.push({ type: "separator" });
    entries.push({
      type: "item",
      label: "Copiar ata",
      icon: <Icons.copy />,
      onSelect: () => {
        void call("meetings.detail", { id: item.id })
          .then((d) => {
            const notes = [d.summary, d.enhancedNotes, d.userNotes, d.postMeetingNotes].filter(Boolean).join("\n\n");
            if (notes) return call("clipboard.write", { text: notes });
            return call("item.copy", { id: item.id });
          })
          .catch(() => call("item.copy", { id: item.id }));
      },
    });
    if (item.hasTranscript) {
      entries.push({
        type: "item",
        label: "Copiar transcrição",
        icon: <Icons.copy />,
        onSelect: () => {
          void call("meetings.detail", { id: item.id })
            .then((d) => call("clipboard.write", { text: d.transcript ?? item.text }))
            .catch(() => call("item.copy", { id: item.id }));
        },
      });
      entries.push({
        type: "item",
        label: `Mostrar no ${fileManagerName()}`,
        icon: <Icons.folder />,
        onSelect: () => { void call("meetings.revealFile", { id: item.id }); },
      });
    }
    if (actions.appleNotes && !isWindowsPlatform()) {
      const { synced, copied, busy, onSelect } = actions.appleNotes;
      entries.push({
        type: "item",
        label: copied ? "Backup feito no Apple Notes" : synced ? "Abrir no Apple Notes" : "Fazer backup no Apple Notes",
        icon: copied ? <Icons.check /> : <Icons.note />,
        disabled: busy,
        onSelect,
      });
    }
    if (actions.onDelete) {
      entries.push({ type: "separator" });
      entries.push({
        type: "item",
        label: "Excluir reunião…",
        icon: <Icons.trash />,
        danger: true,
        onSelect: () => actions.onDelete!(item),
      });
    }
    return { entries };
  }

  if (isCommand) {
    if (actions.onRunCommand && !COMMANDS_HIDDEN) {
      entries.push({
        type: "item",
        label: `Executar de novo em ${actions.commandBotName ?? "agente"}`,
        icon: <Icons.repeat />,
        onSelect: () => actions.onRunCommand!(item),
      });
    }
    entries.push({
      type: "item",
      label: "Copiar prompt",
      icon: <Icons.copy />,
      onSelect: () => { void call("item.copy", { id: item.id }); },
    });
    if (item.folderPath && actions.onRevealCommandFolder) {
      entries.push({
        type: "item",
        label: "Mostrar pasta",
        icon: <Icons.folder />,
        onSelect: () => actions.onRevealCommandFolder!(item.folderPath!),
      });
    }
    entries.push({
      type: "item",
      label: item.tags?.length ? "Etiquetas…" : "Adicionar etiquetas…",
      icon: <Icons.tag />,
      onSelect: () => actions.onEditTags(item),
    });
    if (actions.onDelete) {
      entries.push({ type: "separator" });
      entries.push({
        type: "item",
        label: "Excluir comando…",
        icon: <Icons.trash />,
        danger: true,
        onSelect: () => actions.onDelete!(item),
      });
    }
    return { entries };
  }

  if (isMemo) {
    if (actions.onExpandToggle) {
      entries.push({
        type: "item",
        label: actions.expanded ? "Recolher" : "Expandir",
        icon: <Icons.chevDown />,
        onSelect: () => actions.onExpandToggle!(item),
      });
    }
    entries.push({
      type: "item",
      label: "Copiar transcrição",
      icon: <Icons.copy />,
      onSelect: () => { void call("item.copy", { id: item.id }); },
    });
    entries.push({
      type: "item",
      label: item.tags?.length ? "Etiquetas…" : "Adicionar etiquetas…",
      icon: <Icons.tag />,
      onSelect: () => actions.onEditTags(item),
    });
    entries.push({
      type: "item",
      label: `Mostrar no ${fileManagerName()}`,
      icon: <Icons.folder />,
      onSelect: () => { void call("vault.reveal"); },
    });
    if (actions.onDelete) {
      entries.push({ type: "separator" });
      entries.push({
        type: "item",
        label: "Excluir memo…",
        icon: <Icons.trash />,
        danger: true,
        onSelect: () => actions.onDelete!(item),
      });
    }
    return { entries };
  }

  // Dictation
  if (isDictation) {
    entries.push({
      type: "item",
      label: "Copiar",
      icon: <Icons.copy />,
      shortcut: modShortcut("C"),
      onSelect: () => { void call("item.copy", { id: item.id }); },
    });
    if (actions.onExpandToggle) {
      entries.push({
        type: "item",
        label: actions.expanded ? "Recolher" : "Expandir",
        icon: <Icons.chevDown />,
        onSelect: () => actions.onExpandToggle!(item),
      });
    }
    entries.push({
      type: "item",
      label: item.tags?.length ? "Etiquetas…" : "Adicionar etiquetas…",
      icon: <Icons.tag />,
      onSelect: () => actions.onEditTags(item),
    });
    if (actions.onDelete) {
      entries.push({ type: "separator" });
      entries.push({
        type: "item",
        label: "Excluir ditado…",
        icon: <Icons.trash />,
        danger: true,
        onSelect: () => actions.onDelete!(item),
      });
    }
  }

  return { entries };
}

/** Row "⋯" menu rendered from the shared MenuSpec. */
export function ItemMenu({
  item,
  folders,
  onNewFolder,
  onEditTags,
  onAutoTag,
  showTags,
  appleNotes,
  onDelete,
  onOpenNotes,
  onOpenTranscript,
  onAsk,
  onExpandToggle,
  expanded,
  onRunCommand,
  commandBotName,
  onRevealCommandFolder,
}: {
  item: FeedItem;
  folders: FolderSummary[];
  onNewFolder: () => void;
  onEditTags: () => void;
  onAutoTag?: () => void;
  showTags?: boolean;
  appleNotes?: { synced: boolean; copied?: boolean; busy?: boolean; onSelect: () => void };
  onDelete?: (item: FeedItem) => void;
  onOpenNotes?: (item: FeedItem) => void;
  onOpenTranscript?: (item: FeedItem) => void;
  onAsk?: (item: FeedItem) => void;
  onExpandToggle?: (item: FeedItem) => void;
  expanded?: boolean;
  onRunCommand?: (item: FeedItem) => void;
  commandBotName?: string;
  onRevealCommandFolder?: (path: string) => void;
}) {
  const spec = buildItemMenuSpec(item, folders, {
    onNewFolder: () => onNewFolder(),
    onEditTags: () => onEditTags(),
    onAutoTag: onAutoTag ? () => onAutoTag() : undefined,
    showTags,
    appleNotes,
    onDelete,
    onOpenNotes,
    onOpenTranscript,
    onAsk,
    onExpandToggle,
    expanded,
    onRunCommand,
    commandBotName,
    onRevealCommandFolder,
  });
  return <MenuSpecButton spec={spec} ariaLabel="Organizar" />;
}

/** Small dialog: name a project (new, or rename). Shows store errors inline. */
export function FolderNameDialog({
  open,
  onOpenChange,
  title,
  initial = "",
  submitLabel,
  onSubmit,
}: {
  open: boolean;
  onOpenChange: (o: boolean) => void;
  title: string;
  initial?: string;
  submitLabel: string;
  onSubmit: (name: string) => Promise<unknown>;
}) {
  const [name, setName] = useState(initial);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (open) {
      setName(initial);
      setError(null);
    }
  }, [open, initial]);
  const submit = async () => {
    try {
      await onSubmit(name);
      onOpenChange(false);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="mini-dialog">
          <Dialog.Title className="h2 sm">{title}</Dialog.Title>
          <form onSubmit={(e) => { e.preventDefault(); void submit(); }}>
            <label className="field">
              <span className="field-l">Nome</span>
              <input
                autoFocus
                value={name}
                onChange={(e) => { setName(e.target.value); setError(null); }}
                placeholder="Vendas, Contratações, 1:1s…"
                aria-invalid={!!error}
                aria-describedby={error ? "folder-err" : undefined}
              />
            </label>
            {error && <p className="field-err" id="folder-err">{error}</p>}
            <div className="dlg-a">
              <Dialog.Close className="btn g">Cancelar</Dialog.Close>
              <button className="btn p" type="submit">{submitLabel}</button>
            </div>
          </form>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Rename a tag across all items. */
export function TagRenameDialog({
  tag,
  onOpenChange,
}: {
  tag: TagSummary | null;
  onOpenChange: (o: boolean) => void;
}) {
  const [name, setName] = useState(tag?.name ?? "");
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (tag) {
      setName(tag.name);
      setError(null);
    }
  }, [tag]);
  const submit = async () => {
    if (!tag) return;
    const clean = name.replace(/^#+/, "").trim();
    if (!clean) {
      setError("Dê um nome à etiqueta.");
      return;
    }
    try {
      await call("org.renameTag", { oldName: tag.name, newName: clean });
      onOpenChange(false);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <Dialog.Root open={!!tag} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="mini-dialog">
          <Dialog.Title className="h2 sm">Renomear etiqueta</Dialog.Title>
          <form onSubmit={(e) => { e.preventDefault(); void submit(); }}>
            <label className="field">
              <span className="field-l">Nome da etiqueta</span>
              <input
                autoFocus
                value={name}
                onChange={(e) => { setName(e.target.value); setError(null); }}
                placeholder="contratação, 4tri…"
              />
            </label>
            {error && <p className="field-err">{error}</p>}
            <div className="dlg-a">
              <Dialog.Close className="btn g">Cancelar</Dialog.Close>
              <button className="btn p" type="submit">Renomear etiqueta</button>
            </div>
          </form>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Confirm deleting a tag (keeps items). */
export function DeleteTagDialog({
  tag,
  onOpenChange,
}: {
  tag: TagSummary | null;
  onOpenChange: (o: boolean) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setError(null);
  }, [tag?.name]);
  return (
    <AlertDialog.Root open={!!tag} onOpenChange={(next) => { if (!busy || next) onOpenChange(next); }}>
      <AlertDialog.Portal>
        <AlertDialog.Backdrop className="scrim" />
        <AlertDialog.Popup className="mini-dialog">
          <AlertDialog.Title className="h2 sm">Excluir #{tag?.name}?</AlertDialog.Title>
          <AlertDialog.Description className="dlg-sub">
            Remove #{tag?.name} de {tag?.count === 1 ? "1 item" : `${tag?.count ?? 0} itens`}. Os itens continuam no Início.
          </AlertDialog.Description>
          {error && <p className="field-err" role="alert">{error}</p>}
          <div className="dlg-a">
            <AlertDialog.Close className="btn g" disabled={busy}>Cancelar</AlertDialog.Close>
            <button
              className="btn danger"
              disabled={busy}
              onClick={async () => {
                if (!tag) return;
                setBusy(true);
                setError(null);
                try {
                  await call("org.deleteTag", { name: tag.name });
                  onOpenChange(false);
                } catch (e) {
                  setError(e instanceof Error ? e.message : "Não foi possível excluir essa etiqueta. Tente de novo.");
                } finally {
                  setBusy(false);
                }
              }}
            >
              Excluir etiqueta
            </button>
          </div>
        </AlertDialog.Popup>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}

/** Merge a company record into another company. */
export function MergeCompanyDialog({
  source,
  companies,
  onOpenChange,
  onMerged,
}: {
  source: CompanySummary | null;
  companies: CompanySummary[];
  onOpenChange: (o: boolean) => void;
  onMerged: (intoId: string) => void;
}) {
  const sourceId = source ? source.id || `co_dom_${source.domain}` : "";
  const targets = companies.filter((c) => (c.id || `co_dom_${c.domain}`) !== sourceId);
  const [targetId, setTargetId] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (source) {
      setTargetId(targets[0] ? targets[0].id || `co_dom_${targets[0].domain}` : "");
      setBusy(false);
      setError(null);
    }
  }, [source]); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <Dialog.Root open={!!source} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="mini-dialog">
          <Dialog.Title className="h2 sm">Mesclar {source?.name} com…</Dialog.Title>
          <p className="dlg-sub">Junta domínios, pessoas vinculadas e regras de organização em uma só empresa.</p>
          <form
            onSubmit={async (e) => {
              e.preventDefault();
              if (!source || !targetId || busy) return;
              setBusy(true);
              setError(null);
              try {
                await call("org.mergeCompanies", { fromId: sourceId, intoId: targetId });
                onOpenChange(false);
                onMerged(targetId);
              } catch (err) {
                setError(err instanceof Error ? err.message : String(err));
              } finally {
                setBusy(false);
              }
            }}
          >
            <label className="field">
              <span className="field-l">Empresa de destino</span>
              <span className="set-select-wrap">
                <select className="set-select" value={targetId} onChange={(e) => { setTargetId(e.target.value); setError(null); }}>
                  {targets.map((c) => {
                    const cid = c.id || `co_dom_${c.domain}`;
                    return (
                      <option key={cid} value={cid}>
                        {c.name}{c.domain ? ` (${c.domain})` : ""}
                      </option>
                    );
                  })}
                </select>
                <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
              </span>
            </label>
            {error && <p className="field-err">{error}</p>}
            <div className="dlg-a">
              <Dialog.Close className="btn g">Cancelar</Dialog.Close>
              <button className="btn p" type="submit" disabled={busy || !targetId}>Mesclar</button>
            </div>
          </form>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Confirmation dialog when attributing a company to a project via drag-drop or menu. */
export function AssignCompanyToProjectDialog({
  company,
  targetFolder,
  previousFolder = null,
  impact,
  busy = false,
  onConfirm,
  onCancel,
}: {
  company: CompanySummary | null;
  targetFolder: FolderSummary | null;
  previousFolder?: FolderSummary | null;
  impact: CompanyProjectDropImpact | null;
  busy?: boolean;
  onConfirm: (opts: { applyToExisting: boolean; skipFutureSmallPrompts: boolean }) => void;
  onCancel: () => void;
}) {
  const open = !!(company && targetFolder && impact);
  const [applyToExisting, setApplyToExisting] = useState(true);
  const [skipFutureSmallPrompts, setSkipFutureSmallPrompts] = useState(false);

  useEffect(() => {
    if (open) {
      setApplyToExisting(true);
      setSkipFutureSmallPrompts(false);
    }
  }, [open, company?.id, company?.domain, targetFolder?.id]);

  const affected = impact?.totalAffectedCount ?? 0;
  const unfiledCount = impact?.unfiledCount ?? 0;
  const ruleMovedCount = impact?.ruleMovedCount ?? 0;
  const keptManualCount = impact?.keptManualCount ?? 0;
  const keptPersonRuleCount = impact?.keptPersonRuleCount ?? 0;
  const isLargeImpact = impact?.isLargeImpact ?? false;

  const breakdownParts: string[] = [];
  if (unfiledCount > 0) breakdownParts.push(`${unfiledCount} sem projeto`);
  if (ruleMovedCount > 0) {
    breakdownParts.push(`${ruleMovedCount} ${ruleMovedCount === 1 ? "incluída" : "incluídas"} automaticamente em ${previousFolder?.name ?? "projeto anterior"}`);
  }
  const verb = previousFolder ? "Mover" : "Adicionar";
  const verbPrep = previousFolder ? "para" : "a";
  const moving = ruleMovedCount > 0 && unfiledCount === 0;
  const actionVerb = moving ? "Mover" : "Incluir";
  const actionPrep = moving ? "para" : "em";

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen && !busy) onCancel();
      }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="mini-dialog">
          <Dialog.Title className="h2 sm">
            {company && targetFolder ? `${verb} ${company.name} ${verbPrep} ${targetFolder.name}` : "Atribuir empresa a projeto"}
          </Dialog.Title>
          {company && targetFolder && impact && (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                if (busy) return;
                onConfirm({
                  applyToExisting: affected > 0 ? applyToExisting : false,
                  skipFutureSmallPrompts: !isLargeImpact && skipFutureSmallPrompts,
                });
              }}
            >
              <p className="dlg-sub">
                Coloca <strong>{company.name}</strong> dentro de <strong>{targetFolder.name}</strong> na barra lateral e
                inclui automaticamente as próximas reuniões com {company.name} em <strong>{targetFolder.name}</strong>.
              </p>

              {isLargeImpact && applyToExisting && (
                <div className="mini-dialog-warn" role="note">
                  Isso vai atualizar {affected} reuniões existentes de uma vez. Você pode desfazer logo em seguida pela barra lateral.
                </div>
              )}

              {affected > 0 ? (
                <div className="mini-dialog-block">
                  <label className="mini-dialog-check">
                    <input
                      type="checkbox"
                      checked={applyToExisting}
                      onChange={(e) => setApplyToExisting(e.target.checked)}
                      disabled={busy}
                    />
                    <span>
                      {actionVerb} agora {affected} {affected === 1 ? "reunião existente" : "reuniões existentes"} {actionPrep}{" "}
                      {targetFolder.name}
                    </span>
                  </label>
                  {breakdownParts.length > 0 && (
                    <p className="mini-dialog-summary">{breakdownParts.join(" · ")}</p>
                  )}
                </div>
              ) : (
                <p className="mini-dialog-note">
                  Nenhuma reunião existente será movida: isso só coloca {company.name} dentro de {targetFolder.name} e inclui
                  as próximas reuniões.
                </p>
              )}

              {keptManualCount > 0 && (
                <p className="mini-dialog-note">
                  {keptManualCount === 1 ? "1 reunião organizada" : `${keptManualCount} reuniões organizadas`} manualmente{" "}
                  {keptManualCount === 1 ? "vai continuar" : "vão continuar"} onde você colocou.
                </p>
              )}

              {keptPersonRuleCount > 0 && (
                <p className="mini-dialog-note">
                  {keptPersonRuleCount} {keptPersonRuleCount === 1 ? "reunião" : "reuniões"} com regra de organização
                  por pessoa não {keptPersonRuleCount === 1 ? "vai mudar" : "vão mudar"}.
                </p>
              )}

              {!isLargeImpact && (
                <label className="mini-dialog-check quiet">
                  <input
                    type="checkbox"
                    checked={skipFutureSmallPrompts}
                    onChange={(e) => setSkipFutureSmallPrompts(e.target.checked)}
                    disabled={busy}
                  />
                  <span>Não perguntar de novo quando menos de {LARGE_IMPACT_THRESHOLD} reuniões forem afetadas</span>
                </label>
              )}

              <div className="dlg-a">
                <button type="button" className="btn g" onClick={onCancel} disabled={busy}>
                  Cancelar
                </button>
                <button className="btn p" type="submit" disabled={busy}>
                  {busy ? "Salvando…" : `${verb} ${verbPrep} ${targetFolder.name}`}
                </button>
              </div>
            </form>
          )}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Create a new company by naming it and linking a person (or opening from a Person's menu). */
export function NewCompanyDialog({
  target,
  people,
  onOpenChange,
  onCreated,
}: {
  target: PersonSummary | "sidebar" | null;
  people: PersonSummary[];
  onOpenChange: (o: boolean) => void;
  onCreated: (companyId: string) => void;
}) {
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const emailCandidates = people.filter((p) => p.email);

  useEffect(() => {
    if (!target) return;
    setName("");
    setError(null);
    if (target === "sidebar") {
      setEmail(emailCandidates[0]?.email ?? "");
    } else {
      setEmail(target.email ?? "");
    }
  }, [target]); // eslint-disable-line react-hooks/exhaustive-deps

  const resolvedEmail = email.trim().toLowerCase();

  return (
    <Dialog.Root open={!!target} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="mini-dialog">
          <Dialog.Title className="h2 sm">Nova empresa</Dialog.Title>
          <p className="dlg-sub">
            {target && target !== "sidebar"
              ? `Crie uma empresa para ${target.name} e vincule as reuniões dessa pessoa a ela.`
              : "Dê um nome à empresa e escolha a pessoa a vincular."}
          </p>
          <form
            onSubmit={async (e) => {
              e.preventDefault();
              const cleanName = name.trim();
              if (!cleanName || !resolvedEmail.includes("@")) return;
              setBusy(true);
              setError(null);
              try {
                const res = await call("org.setPersonCompany", {
                  email: resolvedEmail,
                  companyId: `co_custom_${crypto.randomUUID()}`,
                  companyName: cleanName,
                });
                onOpenChange(false);
                if (res.companyId) onCreated(res.companyId);
              } catch (err) {
                setError(err instanceof Error ? err.message : String(err));
              } finally {
                setBusy(false);
              }
            }}
          >
            <label className="field">
              <span className="field-l">Nome da empresa</span>
              <input
                autoFocus
                value={name}
                onChange={(e) => { setName(e.target.value); setError(null); }}
                placeholder="Acme Labs"
              />
            </label>
            {target === "sidebar" && (
              <label className="field">
                <span className="field-l">Pessoa inicial</span>
                {emailCandidates.length > 0 ? (
                  <span className="set-select-wrap">
                    <select className="set-select" value={email} onChange={(e) => setEmail(e.target.value)}>
                      {emailCandidates.map((p) => (
                        <option key={p.key} value={p.email!}>
                          {p.name} ({p.email})
                        </option>
                      ))}
                    </select>
                    <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
                  </span>
                ) : (
                  <input
                    value={email}
                    onChange={(e) => setEmail(e.target.value)}
                    placeholder="alex@exemplo.com"
                  />
                )}
              </label>
            )}
            {error && <p className="field-err">{error}</p>}
            <div className="dlg-a">
              <Dialog.Close className="btn g">Cancelar</Dialog.Close>
              <button className="btn p" type="submit" disabled={busy || !name.trim() || !resolvedEmail.includes("@")}>
                Criar empresa
              </button>
            </div>
          </form>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Tag editor: chips you can remove, an input that adds on Enter or comma, and existing tags to pick. */
export function TagDialog({ item, allTags, onChanged, onOpenChange }: { item: FeedItem | null; allTags: TagSummary[]; onChanged?: () => void; onOpenChange: (o: boolean) => void }) {
  const [tags, setTags] = useState<string[]>([]);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const openedTagsRef = useRef<string[]>([]);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (item) {
      const initial = getItemTags(item.id, item.tags ?? []);
      openedTagsRef.current = initial;
      setTags(initial);
      setDraft("");
      setError(null);
    }
  }, [item?.id]);
  const add = (raw: string) => {
    const v = validateTag(raw);
    if (!v.ok) {
      if (v.reason === "tooLong") setError(`Uma etiqueta pode ter no máximo ${MAX_TAG_LENGTH} caracteres.`);
      else setDraft("");
      return;
    }
    setError(null);
    const canonical = allTags.find((t) => t.name.toLowerCase() === v.tag.toLowerCase())?.name ?? v.tag;
    setTags(mergeTagLists(tags, [canonical]));
    setDraft("");
  };
  const save = async () => {
    if (!item) return;
    if (draft.trim()) {
      const v = validateTag(draft);
      if (!v.ok && v.reason === "tooLong") {
        setError(`Uma etiqueta pode ter no máximo ${MAX_TAG_LENGTH} caracteres.`);
        return;
      }
    }
    const finalDraft = draft.trim()
      ? [allTags.find((t) => t.name.toLowerCase() === normalizeTag(draft).toLowerCase())?.name ?? draft]
      : [];
    const final = mergeTagLists(tags, finalDraft);
    const opened = openedTagsRef.current;
    const finalKeys = new Set(final.map((t) => normalizeTag(t).toLowerCase()));
    const removedKeys = new Set(opened.map((t) => normalizeTag(t).toLowerCase()).filter((k) => k && !finalKeys.has(k)));
    const added = diffAddedTags(opened, final);
    if (removedKeys.size === 0 && added.length === 0) {
      onOpenChange(false);
      return;
    }
    const res = await enqueueTagEdit(
      item.id,
      item.tags ?? [],
      (cur) => mergeTagLists(cur.filter((t) => !removedKeys.has(normalizeTag(t).toLowerCase())), added),
      (next) => call("org.setTags", { itemId: item.id, tags: next }),
    );
    if (!res.ok) {
      setError(res.error instanceof Error ? res.error.message : "Não foi possível salvar. Tente de novo.");
      return;
    }
    if (res.changed) onChanged?.();
    onOpenChange(false);
  };
  const picks = allTags
    .map((t) => t.name)
    .filter(
      (t) =>
        !tags.some((x) => x.toLowerCase() === t.toLowerCase()) &&
        t.toLowerCase().includes(draft.trim().toLowerCase().replace(/^#/, ""))
    )
    .slice(0, 8);
  return (
    <Dialog.Root open={!!item} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="mini-dialog">
          <Dialog.Title className="h2 sm">Etiquetas</Dialog.Title>
          <p className="dlg-sub">{item?.kind === "dictation" ? item.text : item?.title || item?.text}</p>
          <div className="tag-box" onClick={() => input.current?.focus()}>
            {tags.map((t) => (
              <span key={t} className="tag-chip">
                #{t}
                <button aria-label={`Remover etiqueta ${t}`} onClick={() => setTags(tags.filter((x) => x !== t))}>
                  <Icons.x />
                </button>
              </span>
            ))}
            <input
              ref={input}
              autoFocus
              value={draft}
              placeholder={tags.length ? "" : "contratação, 4tri, design…"}
              aria-label="Adicionar uma etiqueta"
              onChange={(e) => {
                setError(null);
                const v = e.target.value;
                if (v.endsWith(",")) add(v.slice(0, -1));
                else setDraft(v);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  draft.trim() ? add(draft) : save();
                }
                if (e.key === "Backspace" && !draft && tags.length) setTags(tags.slice(0, -1));
              }}
            />
          </div>
          {error && <p className="field-err" role="alert">{error}</p>}
          {picks.length > 0 && (
            <div className="tag-picks">
              {picks.map((t) => (
                <button key={t} className="tag-chip ghost" onClick={() => add(t)}>
                  #{t}
                </button>
              ))}
            </div>
          )}
          <div className="dlg-a">
            <Dialog.Close className="btn g">Cancelar</Dialog.Close>
            <button className="btn p" onClick={() => void save()}>Salvar</button>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** The control that opens the Organize popover: a row's tag icon, or the meeting page's button. */
export interface OrganizeTrigger {
  className: string;
  /** Accessible name. Never "Organize": that name belongs to the ⋯ menu. */
  label: string;
  /** Instant tooltip (tips.ts). */
  tip?: string;
  /** Incremented on repeated identical feedback so tips.ts re-shows after pointerdown. */
  tipSeq?: number;
  /** Busy (e.g. auto-tagging) without `disabled`, so hover and the tooltip keep working. */
  busy?: boolean;
  onContextMenu?: (e: ReactMouseEvent<HTMLButtonElement>) => void;
  children: ReactNode;
}

type OrgStatus = { tone: "ok" | "quiet" | "err"; text: string };

const TAG_PICKS = 6;

/** One place to see and change where a meeting lives: its automatic company
 * folders, its folder, and its tags, with topic tags it could get. Changes
 * apply as you make them (org.*); `onChanged` reloads the snapshot. */
export function MeetingOrganizePopover({ item, folders, companies, allTags, notesText, onOpenScope, onNewFolder, onChanged, trigger }: {
  item: FeedItem;
  folders: FolderSummary[];
  companies: CompanySummary[];
  allTags: TagSummary[];
  /** The fullest text we have for topic suggestions (the meeting page passes its notes). */
  notesText?: string;
  onOpenScope: (s: Scope) => void;
  onNewFolder: (it: FeedItem) => void;
  onChanged: () => void;
  trigger: OrganizeTrigger;
}) {
  const [open, setOpen] = useState(false);
  const [tags, setTags] = useState<string[]>(() => getItemTags(item.id, item.tags ?? []));
  const [folderId, setFolderId] = useState<string | null>(item.folderIds?.[0] ?? null);
  const [draft, setDraft] = useState("");
  const [status, setStatus] = useState<OrgStatus | null>(null);
  const [autoBusy, setAutoBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  // Leaving for a dialog or another page: don't pull focus back to the trigger.
  const handoff = useRef(false);
  const folderQueue = useRef<Promise<void>>(Promise.resolve());
  const folderPending = useRef(0);
  const confirmedFolder = useRef<string | null>(item.folderIds?.[0] ?? null);
  const optimisticFolder = useRef<string | null>(item.folderIds?.[0] ?? null);

  // Share optimistic/confirmed tag updates across detail strip, dialog, and popover.
  // `getItemTags` preserves confirmed/pending edits until `reconcileSnapshotTags` clears dirty state.
  useEffect(() => subscribeItemTags(item.id, setTags), [item.id]);
  useEffect(() => {
    setTags(getItemTags(item.id, item.tags ?? []));
  }, [item.id, item.tags]);

  const itemFolderId = item.folderIds?.[0] ?? null;
  useEffect(() => {
    if (folderPending.current === 0) {
      confirmedFolder.current = itemFolderId;
      optimisticFolder.current = itemFolderId;
      setFolderId(itemFolderId);
    }
  }, [item.id, itemFolderId]);

  const dest = useMemo(() => meetingDestination({ ...item, folderIds: folderId ? [folderId] : [] }, folders, companies), [item, folderId, folders, companies]);
  const suggested = useMemo(() => suggestMeetingTags(item.title, notesText ?? item.text, tags), [item.title, item.text, notesText, tags]);
  const q = normalizeTag(draft).toLowerCase();
  const picks = allTags
    .map((t) => t.name)
    .filter((t) => !tags.some((x) => x.toLowerCase() === t.toLowerCase()) && !suggested.includes(t.toLowerCase()) && t.toLowerCase().includes(q))
    .slice(0, TAG_PICKS);

  const fail = (e: unknown) => setStatus({ tone: "err", text: e instanceof Error ? e.message : "Não foi possível salvar. Tente de novo." });

  const editTags = async (transform: (current: string[]) => string[]) => {
    const res = await enqueueTagEdit(item.id, item.tags ?? [], transform, (next) => call("org.setTags", { itemId: item.id, tags: next }));
    if (res.ok) {
      if (res.changed) onChanged();
    } else {
      fail(res.error);
    }
  };
  const addTag = (raw: string) => {
    const v = validateTag(raw);
    if (!v.ok) {
      if (v.reason === "tooLong") setStatus({ tone: "err", text: `Uma etiqueta pode ter no máximo ${MAX_TAG_LENGTH} caracteres.` });
      else setDraft("");
      return;
    }
    setDraft("");
    setStatus(null);
    const canonical = allTags.find((t) => t.name.toLowerCase() === v.tag.toLowerCase())?.name ?? v.tag;
    void editTags((cur) => mergeTagLists(cur, [canonical]));
  };
  const removeTag = (t: string) => {
    setStatus(null);
    void editTags((cur) => cur.filter((x) => x.toLowerCase() !== t.toLowerCase()));
  };

  const pickFolder = (f: FolderSummary) => {
    const target = optimisticFolder.current === f.id ? null : f.id;
    optimisticFolder.current = target;
    setFolderId(target);
    setStatus(null);
    folderPending.current += 1;
    folderQueue.current = folderQueue.current.then(async () => {
      try {
        if (target === null) {
          if (confirmedFolder.current !== null) await call("org.removeFromFolder", { itemId: item.id, folderId: confirmedFolder.current });
        } else {
          await call("org.addToFolder", { itemId: item.id, folderId: target });
        }
        confirmedFolder.current = target;
        onChanged();
      } catch (e) {
        if (folderPending.current === 1) {
          optimisticFolder.current = confirmedFolder.current;
          setFolderId(confirmedFolder.current);
        }
        fail(e);
      } finally {
        folderPending.current -= 1;
      }
    });
  };

  const autoTag = async () => {
    if (autoBusy) return;
    setAutoBusy(true);
    setStatus(null);
    try {
      const res = await enqueueAutoTag(item.id, item.tags ?? [], () => call("org.autoTag", { itemId: item.id }));
      if (!res.ok) {
        if (res.error) fail(res.error);
        else setStatus({ tone: "err", text: "Não foi possível etiquetar esta reunião automaticamente." });
        return;
      }
      setStatus(res.added.length ? { tone: "ok", text: `${res.added.length === 1 ? "Adicionada" : "Adicionadas"}: ${hashTags(res.added)}` } : { tone: "quiet", text: "Nenhuma etiqueta nova encontrada." });
      onChanged();
    } finally {
      setAutoBusy(false);
    }
  };

  const onOpenChange = (o: boolean) => {
    setOpen(o);
    if (o) {
      setDraft("");
      setStatus(null);
      setTags(getItemTags(item.id, item.tags ?? []));
      if (folderPending.current === 0) {
        confirmedFolder.current = itemFolderId;
        optimisticFolder.current = itemFolderId;
        setFolderId(itemFolderId);
      }
    }
  };
  const leave = () => { handoff.current = true; setOpen(false); };
  const go = (s: Scope) => { leave(); onOpenScope(s); };
  const ids = { auto: `org-auto-${item.id}`, folder: `org-folder-${item.id}`, tags: `org-tags-${item.id}` };

  return (
    <Popover.Root open={open} onOpenChange={onOpenChange}>
      <Popover.Trigger
        className={trigger.className}
        aria-label={trigger.label}
        aria-disabled={trigger.busy || undefined}
        data-ctx-ignore={trigger.onContextMenu ? "true" : undefined}
        data-tip={trigger.tip}
        data-tip-seq={trigger.tipSeq}
        onClick={(e) => e.stopPropagation()}
        onContextMenu={trigger.onContextMenu}
      >
        {trigger.children}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner side="bottom" align="end" sideOffset={6} collisionPadding={8}>
          <Popover.Popup className="org-pop" initialFocus={input}
            finalFocus={() => { const back = !handoff.current; handoff.current = false; return back; }}
            onClick={(e) => e.stopPropagation()}>
            <Popover.Title className="sr-only">Organizar “{item.title || "reunião"}”</Popover.Title>

            <section className="org-sec" aria-labelledby={ids.auto}>
              <h3 className="org-h" id={ids.auto}>Empresa</h3>
              {dest.companies.length ? (
                <div className="org-pills">
                  {dest.companies.map((c) => (
                    <button key={c.id || c.domain} type="button" className="org-pill" data-tip={`Abrir ${c.name} · ${c.count === 1 ? "1 reunião" : `${c.count} reuniões`}`}
                      onClick={() => go({ type: "company", domain: c.id || c.domain })}>
                      <CompanyMark className="org-co" domain={c.domain} name={c.name} size={16} />
                      <span className="org-pill-n">{c.name}</span>
                    </button>
                  ))}
                </div>
              ) : (
                <p className="org-note">Nenhuma · com base nos participantes externos</p>
              )}
            </section>

            <section className="org-sec" aria-labelledby={ids.folder}>
              <h3 className="org-h" id={ids.folder}>Projeto</h3>
              <div className="org-pills">
                {folders.map((f) => {
                  const on = folderId === f.id;
                  const sugg = !folderId && dest.suggestion?.folderID === f.id;
                  return (
                    <button key={f.id} type="button" className={"org-pill" + (on ? " on" : "") + (sugg ? " sugg" : "")} aria-pressed={on}
                      title={sugg ? dest.suggestion!.reason : on ? `Remover de ${f.name}` : undefined}
                      onClick={() => void pickFolder(f)}>
                      {on ? <Icons.check /> : <Icons.folder />}
                      <span className="org-pill-n">{f.name}</span>
                      {sugg && <small className="org-pill-tag">Sugerido</small>}
                    </button>
                  );
                })}
                <button type="button" className="org-pill ghost" onClick={() => { leave(); onNewFolder(item); }}>
                  <Icons.plus /><span className="org-pill-n">Novo projeto…</span>
                </button>
              </div>
            </section>

            <section className="org-sec" aria-labelledby={ids.tags}>
              <h3 className="org-h" id={ids.tags}>Etiquetas</h3>
              <div className="tag-box org-tag-box" onClick={() => input.current?.focus()}>
                {tags.map((t) => (
                  <span key={t} className="tag-chip">#{t}<button type="button" aria-label={`Remover etiqueta ${t}`} onClick={() => removeTag(t)}><Icons.x /></button></span>
                ))}
                <input ref={input} value={draft} placeholder={tags.length ? "Adicionar etiqueta" : "contratação, 4tri, design…"} aria-label="Adicionar uma etiqueta"
                  onChange={(e) => { const v = e.target.value; if (v.endsWith(",")) addTag(v.slice(0, -1)); else setDraft(v); }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") { e.preventDefault(); if (normalizeTag(draft)) addTag(draft); }
                    if (e.key === "Backspace" && !draft && tags.length) removeTag(tags[tags.length - 1]!);
                  }} />
              </div>
              {suggested.length > 0 && (
                <div className="org-row" aria-label="Etiquetas sugeridas">
                  <span className="org-sub">Sugeridas</span>
                  {suggested.map((t) => (
                    <button key={t} type="button" className="tag-chip ghost org-add" aria-label={`Adicionar etiqueta sugerida ${t}`} onClick={() => addTag(t)}><Icons.plus />#{t}</button>
                  ))}
                </div>
              )}
              {picks.length > 0 && (
                <div className="org-row" aria-label="Suas etiquetas">
                  {picks.map((t) => <button key={t} type="button" className="tag-chip ghost" onClick={() => addTag(t)}>#{t}</button>)}
                </div>
              )}
              <div className="org-foot">
                <button type="button" className="org-auto" aria-disabled={autoBusy || undefined} onClick={() => void autoTag()}>
                  <Icons.tag />{autoBusy ? "Lendo a ata…" : "Etiquetar a partir da ata"}
                </button>
                {status && <span className={"org-status " + status.tone} role="status">{status.text}</span>}
              </div>
            </section>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

export interface AppSummary {
  key: string;
  name: string;
  count: number;
  source: BrandSource;
}

export type Scope =
  | { type: "all" }
  | { type: "folder"; id: string }
  | { type: "unfiled" }
  | { type: "app"; key: string }
  | { type: "person"; key: string }
  | { type: "company"; domain: string }
  | { type: "tag"; name: string };

/** A company's logo on a small rounded tile or entity badge. */
export function CompanyMark({
  domain,
  name,
  className = "nav-co",
  size = 16,
}: {
  domain: string;
  name: string;
  className?: string;
  size?: number;
}) {
  const source = { url: `https://${domain}` };
  const brand = resolveBrand(source);
  const glyph = brand ? undefined : companyGlyph(domain);
  const site = useDomainIcon(brand || glyph ? null : `team@${domain}`);
  const inner = Math.round(size * 0.75);
  if (brand) {
    return (
      <span className={className + " tile"} title={name}>
        <BrandMark source={source} size={inner} fallback={name.slice(0, 1).toUpperCase()} />
      </span>
    );
  }
  if (glyph) {
    const hex = `#${glyph.hex}`;
    const lum = luminance(hex);
    const fill = lum < 60 || lum > 235 ? "var(--ink)" : hex;
    return (
      <span className={className + " tile"} title={name}>
        <svg role="img" aria-label={name} viewBox="0 0 24 24" width={inner} height={inner} fill={fill}>
          <path d={glyph.path} />
        </svg>
      </span>
    );
  }
  return site ? (
    <img className={className} src={site} alt="" title={name} draggable={false} />
  ) : (
    <span className={className + " letter"} aria-hidden="true">
      {name.slice(0, 1).toUpperCase()}
    </span>
  );
}

/** Computes overflow edge flags for a scrollable sidebar section body. */
export function computeScrollFadeFlags(el: Pick<HTMLElement, "scrollTop" | "scrollHeight" | "clientHeight">) {
  return {
    moreAbove: el.scrollTop > 2,
    moreBelow: el.scrollTop + el.clientHeight < el.scrollHeight - 2,
  };
}

/** Collapsible Finder-style sidebar section capped at 8 rows with inner scroll & fade masks. */
export function SidebarSection({
  id,
  title,
  collapsed,
  onToggleCollapse,
  totalCount,
  plusAction,
  ariaLabel,
  activeKey,
  itemCount,
  className,
  sectionDragProps,
  children,
}: {
  id: string;
  title: string;
  collapsed: boolean;
  onToggleCollapse: () => void;
  totalCount?: number;
  plusAction?: ReactNode;
  ariaLabel: string;
  activeKey?: string;
  itemCount: number;
  className?: string;
  sectionDragProps?: React.HTMLAttributes<HTMLElement>;
  children: ReactNode;
}) {
  const bodyId = `nav-sec-${id}`;
  const bodyRef = useRef<HTMLElement>(null);
  const [fade, setFade] = useState({ moreAbove: false, moreBelow: false });

  const syncFade = () => {
    const el = bodyRef.current;
    if (!el) return;
    const next = computeScrollFadeFlags(el);
    setFade((prev) =>
      prev.moreAbove === next.moreAbove && prev.moreBelow === next.moreBelow ? prev : next
    );
  };

  useEffect(() => {
    syncFade();
    const el = bodyRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => syncFade());
    observer.observe(el);
    return () => observer.disconnect();
  }, [collapsed, itemCount]);

  useEffect(() => {
    if (collapsed || !activeKey || !bodyRef.current) return;
    const active = bodyRef.current.querySelector<HTMLElement>("[aria-current='page']");
    if (active && typeof active.scrollIntoView === "function") {
      active.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  }, [collapsed, activeKey]);

  return (
    <section
      className={"nav-sec" + (className ? ` ${className}` : "")}
      data-ctx="sidebar-section"
      data-ctx-id={id}
      data-collapsed={collapsed ? "" : undefined}
      {...sectionDragProps}
    >
      <div className="nav-sec-h">
        <button
          type="button"
          className="nav-sec-toggle"
          aria-expanded={!collapsed}
          aria-controls={bodyId}
          onClick={onToggleCollapse}
        >
          <span className="eyebrow">{title}</span>
        </button>
        {totalCount != null && <span className="nav-sec-c">{totalCount}</span>}
        <span className="nav-sec-tools">
          {plusAction}
          <button
            type="button"
            className="nav-sec-chev"
            tabIndex={-1}
            aria-label={collapsed ? `Expandir ${title}` : `Recolher ${title}`}
            onClick={(e) => {
              e.stopPropagation();
              onToggleCollapse();
            }}
          >
            <Icons.chevDown />
          </button>
        </span>
      </div>
      <div className="nav-sec-wrap" data-collapsed={collapsed ? "" : undefined}>
        <div className="nav-sec-inner" inert={collapsed ? true : undefined}>
          <nav
            className="nav nav-sec-body"
            id={bodyId}
            ref={bodyRef}
            aria-label={ariaLabel}
            data-more-above={fade.moreAbove ? "" : undefined}
            data-more-below={fade.moreBelow ? "" : undefined}
            onScroll={syncFade}
            onDragOver={(e) => {
              const el = bodyRef.current;
              const types = Array.from(e.dataTransfer?.types ?? []);
              if (!el || (!types.includes(ITEM_MIME) && !types.includes(COMPANY_MIME))) return;
              const rect = el.getBoundingClientRect();
              if (e.clientY - rect.top < 24) el.scrollTop -= 12;
              else if (rect.bottom - e.clientY < 24) el.scrollTop += 12;
            }}
          >
            {children}
          </nav>
        </div>
      </div>
    </section>
  );
}

/** Shared Project row menu spec (right-click and sidebar `⋯`). */
export function buildProjectMenuSpec(
  folder: FolderSummary,
  opts: {
    onOpen: (f: FolderSummary) => void;
    onRename: (f: FolderSummary) => void;
    onRules?: (f: FolderSummary) => void;
    onDelete: (f: FolderSummary) => void;
  }
): MenuSpec {
  return {
    entries: [
      { type: "item", label: "Abrir", onSelect: () => opts.onOpen(folder) },
      { type: "item", label: "Renomear…", onSelect: () => opts.onRename(folder) },
      ...(opts.onRules ? [{ type: "item" as const, label: "Regras de organização…", onSelect: () => opts.onRules!(folder) }] : []),
      { type: "separator" },
      { type: "item", label: "Excluir projeto…", danger: true, onSelect: () => opts.onDelete(folder) },
    ],
  };
}

export type SidebarOrderUpdate = { section: SidebarSectionKey; sort?: SidebarSortMode; order?: string[] };

const FOLDER_SORT_OPTIONS: readonly { value: SidebarSortMode; label: string }[] = [
  { value: "az", label: "A a Z" },
  { value: "recent", label: "Reunião mais recente" },
  { value: "count", label: "Mais reuniões" },
];

const COMPANY_SORT_OPTIONS: readonly { value: SidebarSortMode; label: string }[] = [
  { value: "az", label: "A a Z" },
  { value: "recent", label: "Reunião mais recente" },
  { value: "count", label: "Mais reuniões" },
];

const PEOPLE_SORT_OPTIONS: readonly { value: SidebarSortMode; label: string }[] = [
  { value: "az", label: "A a Z" },
  { value: "recent", label: "Reunião mais recente" },
  { value: "count", label: "Mais reuniões" },
];

const TAG_SORT_OPTIONS: readonly { value: SidebarSortMode; label: string }[] = [
  { value: "az", label: "A a Z" },
  { value: "recent", label: "Mais recentes" },
  { value: "count", label: "Mais usadas" },
];

const SIDEBAR_SORT_META: Record<
  SidebarSectionKey,
  { label: string; dragNoun?: string; options: readonly { value: SidebarSortMode; label: string }[] }
> = {
  folders: { label: "Ordenar projetos", dragNoun: "os projetos", options: FOLDER_SORT_OPTIONS },
  companies: { label: "Ordenar empresas", dragNoun: "as empresas", options: COMPANY_SORT_OPTIONS },
  people: { label: "Ordenar pessoas", options: PEOPLE_SORT_OPTIONS },
  tags: { label: "Ordenar etiquetas", options: TAG_SORT_OPTIONS },
};

/** Declarative sort-radio + drag hint MenuSpec entries for right-click menus on sidebar sections and rows. */
export function sidebarSortMenuEntries(
  section: SidebarSectionKey,
  order: SidebarOrder,
  onSelect: (update: SidebarOrderUpdate) => void,
  opts?: { pendingSections?: ReadonlySet<SidebarSectionKey>; currentIds?: string[] },
): MenuEntry[] {
  const meta = SIDEBAR_SORT_META[section];
  const value = order.sort[section];
  const yourOrder = meta.dragNoun !== undefined && value === "custom";
  const customLocked = Boolean(opts?.pendingSections?.has(section) && order.customOrder[section].length === 0);
  const radioOptions: { value: string; label: string; disabled?: boolean }[] = [
    ...(yourOrder ? [{ value: "custom", label: "Sua ordem", disabled: customLocked }] : []),
    ...meta.options.map((opt) => ({ ...opt })),
  ];
  return [
    {
      type: "radio",
      label: meta.label,
      value,
      options: radioOptions,
      onValueChange: (raw) => {
        const mode = raw as SidebarSortMode;
        if (mode === value) return;
        if (mode === "custom" && order.customOrder[section].length === 0) {
          if (opts?.pendingSections?.has(section)) return;
          if (opts?.currentIds) {
            onSelect({ section, sort: "custom", order: opts.currentIds });
            return;
          }
        }
        onSelect({ section, sort: mode });
      },
    },
    ...(meta.dragNoun
      ? [
          {
            type: "hint" as const,
            text: yourOrder
              ? `Na ordem em que você arrastou. Arraste ${meta.dragNoun} para reorganizar.`
              : `Arraste ${meta.dragNoun} para definir sua própria ordem.`,
          },
        ]
      : []),
  ];
}

/** "Hidden companies" / "Hidden people" right-click MenuSpec entries: the way back for anything you hid. */
export function sidebarHiddenMenuEntries(
  label: string,
  items: readonly { key: string; name: string }[],
  onShow: (keys: string[]) => void,
): MenuEntry[] {
  if (items.length === 0) return [];
  return [
    { type: "separator" },
    { type: "label", label },
    ...items.map((it) => ({
      type: "item" as const,
      label: `Mostrar ${it.name}`,
      icon: <Icons.eye />,
      onSelect: () => onShow([it.key]),
    })),
    ...(items.length > 1
      ? [
          {
            type: "item" as const,
            label: `Mostrar todos (${items.length})`,
            onSelect: () => onShow(items.map((it) => it.key)),
          },
        ]
      : []),
  ];
}

/** Sidebar library sections: Projects, Companies, People, Tags (drag-to-reorder & right-click via AppContextMenuHost). */
export function SidebarLibrary({
  folders,
  projectMeetingCount,
  templates = [],
  rules = [],
  unfiledCount = 0,
  companies = [],
  people,
  tags,
  hiddenCompanies = [],
  hiddenPeople = [],
  onSetHidden: _onSetHidden,
  onDeleteTag: _onDeleteTag,
  scope,
  setScope,
  onNewFolder,
  onCreateTemplate,
  onNewCompany,
  onRename,
  onRules,
  onDelete,
  collapsedSections,
  onToggleSection,
  collapsedFolders,
  onToggleFolderExpand,
  onDropCompanyToFolder,
  onDropCompanyToUnassign,
  sidebarNotice,
  sidebarOrder: _sidebarOrder,
  onSidebarOrderChange,
  pendingSortSections,
  sidebarOrderError,
  onRetrySidebarOrder,
  onDismissSidebarOrderError,
  active = true,
}: {
  folders: FolderSummary[];
  projectMeetingCount?: number;
  templates?: ProjectTemplateSummary[];
  rules?: FilingRuleDTO[];
  unfiledCount?: number;
  companies?: CompanySummary[];
  people: PersonSummary[];
  tags: TagSummary[];
  hiddenCompanies?: CompanySummary[];
  hiddenPeople?: PersonSummary[];
  onSetHidden?: (section: HideableSection, keys: string[], hidden: boolean) => void;
  onDeleteTag?: (tag: TagSummary) => void;
  scope: Scope;
  setScope: (s: Scope) => void;
  onNewFolder: () => void;
  onCreateTemplate?: (template: ProjectTemplateSummary) => void;
  onNewCompany?: () => void;
  onRename: (f: FolderSummary) => void;
  onRules?: (f: FolderSummary) => void;
  onDelete: (f: FolderSummary) => void;
  collapsedSections?: Set<string>;
  onToggleSection?: (sectionId: string) => void;
  collapsedFolders?: ReadonlySet<string>;
  onToggleFolderExpand?: (folderId: string) => void;
  onDropCompanyToFolder?: (company: CompanySummary, folder: FolderSummary) => void;
  onDropCompanyToUnassign?: (company: CompanySummary) => void;
  sidebarNotice?: {
    message: string;
    undoLabel?: string;
    undoBusy?: boolean;
    onUndo?: () => void;
    onDismiss?: () => void;
  } | null;
  sidebarOrder?: SidebarOrder;
  onSidebarOrderChange?: (update: SidebarOrderUpdate) => void;
  pendingSortSections?: ReadonlySet<SidebarSectionKey>;
  sidebarOrderError?: { message: string; retryable?: boolean } | null;
  onRetrySidebarOrder?: () => void;
  onDismissSidebarOrderError?: () => void;
  active?: boolean;
}) {
  const collapsed = collapsedSections ?? new Set<string>();
  const toggleSection = onToggleSection ?? (() => undefined);
  const [internalCollapsedFolders, setInternalCollapsedFolders] = useState<Set<string>>(() => new Set());
  const effectiveCollapsedFolders = collapsedFolders ?? internalCollapsedFolders;
  const toggleFolderExpand = (folderId: string) => {
    if (onToggleFolderExpand) {
      onToggleFolderExpand(folderId);
    } else {
      setInternalCollapsedFolders((prev) => {
        const next = new Set(prev);
        if (next.has(folderId)) next.delete(folderId);
        else next.add(folderId);
        return next;
      });
    }
  };

  const liveFolderIds = useMemo(() => new Set(folders.map((f) => f.id)), [folders]);
  const groupedCompanies = useMemo(
    () => groupCompaniesByProject(companies, rules, folders),
    [companies, rules, folders],
  );
  const ungroupedCompanies = groupedCompanies.ungrouped;
  const foldersDraggable = folders.length > 1 && !pendingSortSections?.has("folders");
  const companiesCanReorder = ungroupedCompanies.length > 1 && !pendingSortSections?.has("companies");
  const companiesDraggable =
    !pendingSortSections?.has("companies") && (ungroupedCompanies.length > 1 || folders.length > 0);
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const [unassignDropActive, setUnassignDropActive] = useState(false);
  const [dragging, setDragging] = useState<{
    section: "folders" | "companies";
    id: string;
    assignedFolderId?: string | null;
  } | null>(null);
  const draggingRef = useRef<{
    section: "folders" | "companies";
    id: string;
    assignedFolderId?: string | null;
  } | null>(null);
  const pointerDownOnMoreRef = useRef(false);
  const [reorderTarget, setReorderTarget] = useState<{ section: "folders" | "companies"; id: string; position: "before" | "after" } | null>(null);
  const [plusMenuOpen, setPlusMenuOpen] = useState(false);

  const clearDrag = () => {
    draggingRef.current = null;
    pointerDownOnMoreRef.current = false;
    setDragging(null);
    setReorderTarget(null);
    setDropTarget(null);
    setUnassignDropActive(false);
  };

  const hasMimeType = (dt: DataTransfer | null | undefined, mime: string): boolean =>
    Array.from(dt?.types ?? []).includes(mime);

  const findCompanyByDragId = (rawId: string): CompanySummary | undefined => {
    const clean = rawId.trim().toLowerCase();
    if (!clean) return undefined;
    return companies.find((co) => {
      const cid = (co.id || co.domain).toLowerCase();
      const canonical = canonicalCompanyId(co).toLowerCase();
      return cid === clean || canonical === clean || co.domain.toLowerCase() === clean;
    });
  };

  const isCompanyDrag = (dt: DataTransfer | null | undefined): boolean =>
    draggingRef.current?.section === "companies" || hasMimeType(dt, COMPANY_MIME);

  const isAssignedCompanyDrag = (dt: DataTransfer | null | undefined): boolean => {
    if (draggingRef.current?.section === "companies") {
      return Boolean(draggingRef.current.assignedFolderId);
    }
    const rawId = dt?.getData(COMPANY_MIME) ?? "";
    if (!rawId) return false;
    const co = findCompanyByDragId(rawId);
    return Boolean(co && findCompanyProjectRule(co, rules, liveFolderIds));
  };

  const dropPosition = (el: HTMLElement, clientY: number): "before" | "after" => {
    const rect = el.getBoundingClientRect();
    return clientY < rect.top + rect.height / 2 ? "before" : "after";
  };

  const reorderClass = (section: "folders" | "companies", id: string) => {
    const isDragging = dragging?.section === section && dragging.id === id;
    const isTarget = reorderTarget?.section === section && reorderTarget.id === id;
    return (isDragging ? " dragging" : "") + (isTarget ? ` drop-${reorderTarget.position}` : "");
  };

  const activeScopeKey =
    scope.type === "folder"
      ? `folder:${scope.id}`
      : scope.type === "unfiled"
        ? "unfiled"
        : scope.type === "company"
          ? `company:${scope.domain}`
          : scope.type === "person"
            ? `person:${scope.key}`
            : scope.type === "tag"
              ? `tag:${scope.name}`
              : undefined;

  const projectPlusMenu = (
    <Menu.Root open={plusMenuOpen} onOpenChange={setPlusMenuOpen}>
      <Menu.Trigger className="nav-add" aria-label="Novo projeto ou modelo" onClick={(e) => e.stopPropagation()}>
        <Icons.plus />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner side="right" align="start" sideOffset={4} collisionPadding={8}>
          <Menu.Popup className="menu">
            <Menu.Item className="mi" onClick={onNewFolder}>
              <Icons.plus />
              <span>Novo projeto…</span>
              <small>{byPlatform("⌘⇧N", "Ctrl+Shift+N")}</small>
            </Menu.Item>
            {templates.length > 0 && (
              <>
                <Menu.Separator className="msep" />
                <Menu.Group>
                  <Menu.GroupLabel className="menu-label">Modelos</Menu.GroupLabel>
                  {templates.map((t) => {
                    const exists = folders.some(
                      (f) =>
                        f.origin === `template:${t.id}` ||
                        f.id === t.id ||
                        f.name.trim().toLowerCase() === t.name.trim().toLowerCase()
                    );
                    return (
                      <Menu.Item
                        key={t.id}
                        className="mi"
                        disabled={exists}
                        onClick={() => onCreateTemplate?.(t)}
                      >
                        <Icons.folder />
                        <span>{t.name}</span>
                        {exists ? (
                          <small><Icons.check /></small>
                        ) : (
                          <small>{t.hint.split(",")[0]}</small>
                        )}
                      </Menu.Item>
                    );
                  })}
                </Menu.Group>
              </>
            )}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );

  const starterTemplates = templates.filter((t) => ["sales_calls", "one_on_ones", "hiring"].includes(t.id));
  const resolvedProjectMeetingCount = projectMeetingCount ?? folders.reduce((sum, f) => sum + f.count, 0);

  return (
    <>
      {sidebarOrderError && (
        <div className="nav-err" role="alert">
          <span className="nav-err-t">{sidebarOrderError.message}</span>
          {sidebarOrderError.retryable && onRetrySidebarOrder && (
            <button type="button" className="nav-err-btn" onClick={onRetrySidebarOrder}>Tentar de novo</button>
          )}
          {onDismissSidebarOrderError && (
            <button type="button" className="nav-err-x" aria-label="Dispensar erro" onClick={onDismissSidebarOrderError}><Icons.x /></button>
          )}
        </div>
      )}

      {sidebarNotice && (
        <div className="nav-notice" role="status">
          <span className="nav-notice-t">{sidebarNotice.message}</span>
          {sidebarNotice.onUndo && (
            <button
              type="button"
              className="nav-notice-btn"
              disabled={sidebarNotice.undoBusy}
              onClick={sidebarNotice.onUndo}
            >
              {sidebarNotice.undoLabel ?? "Desfazer"}
            </button>
          )}
          {sidebarNotice.onDismiss && (
            <button
              type="button"
              className="nav-notice-x"
              aria-label="Dispensar aviso"
              onClick={sidebarNotice.onDismiss}
            >
              <Icons.x />
            </button>
          )}
        </div>
      )}

      <SidebarSection
        id="projects"
        title="Projetos"
        ariaLabel="Projetos"
        collapsed={collapsed.has("projects")}
        onToggleCollapse={() => toggleSection("projects")}
        totalCount={folders.length > 0 ? resolvedProjectMeetingCount : undefined}
        plusAction={projectPlusMenu}
        activeKey={active && (scope.type === "folder" || scope.type === "unfiled") ? activeScopeKey : undefined}
        itemCount={folders.length + (unfiledCount > 0 ? 1 : 0)}
      >
        {folders.length === 0 && (
          <div className="nav-empty-sugg">
            <button type="button" className="nav-hint" onClick={onNewFolder}>
              Agrupe reuniões em projetos.
            </button>
            {starterTemplates.map((t) => (
              <button
                key={t.id}
                type="button"
                className="nav-hint-sub"
                onClick={() => onCreateTemplate?.(t)}
              >
                <Icons.plus />
                <span>{t.name}</span>
              </button>
            ))}
            {templates.length > starterTemplates.length && (
              <button
                type="button"
                className="nav-hint-sub"
                onClick={() => setPlusMenuOpen(true)}
              >
                Mais modelos…
              </button>
            )}
          </div>
        )}

        {folders.map((f) => {
          const spec = buildProjectMenuSpec(f, {
            onOpen: (fo) => setScope({ type: "folder", id: fo.id }),
            onRename,
            onRules,
            onDelete,
          });
          const nested = groupedCompanies.byFolderId.get(f.id) ?? [];
          const isExpanded = nested.length > 0 && !effectiveCollapsedFolders.has(f.id);
          return (
            <div key={f.id} className="nav-folder-group">
              <div
                data-folder-id={f.id}
                className={
                  "nav-folder" +
                  (nested.length > 0 ? " has-companies" : "") +
                  (nested.length > 0 && !isExpanded ? " companies-collapsed" : "") +
                  (dropTarget === f.id ? " drop" : "") +
                  reorderClass("folders", f.id)
                }
                data-ctx="project"
                data-ctx-id={f.id}
                draggable={foldersDraggable}
                onPointerDown={(e) => {
                  pointerDownOnMoreRef.current = Boolean(
                    (e.target as HTMLElement | null)?.closest?.(".nav-more, .nav-folder-toggle"),
                  );
                }}
                onMouseDown={(e) => {
                  if ((e.target as HTMLElement | null)?.closest?.(".nav-more, .nav-folder-toggle")) {
                    pointerDownOnMoreRef.current = true;
                  }
                }}
                onPointerUp={() => { pointerDownOnMoreRef.current = false; }}
                onDragStart={(e) => {
                  if (
                    !foldersDraggable ||
                    pointerDownOnMoreRef.current ||
                    (e.target as HTMLElement | null)?.closest?.(".nav-more, .nav-folder-toggle")
                  ) {
                    pointerDownOnMoreRef.current = false;
                    e.preventDefault();
                    return;
                  }
                  draggingRef.current = { section: "folders", id: f.id };
                  setDragging({ section: "folders", id: f.id });
                  e.dataTransfer.setData(FOLDER_MIME, f.id);
                  e.dataTransfer.setData("text/plain", f.name);
                  e.dataTransfer.effectAllowed = "move";
                }}
                onDragEnd={clearDrag}
                onDragOver={(e) => {
                  if (hasMimeType(e.dataTransfer, ITEM_MIME)) {
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "move";
                    setDropTarget(f.id);
                    setReorderTarget(null);
                    return;
                  }
                  if (isCompanyDrag(e.dataTransfer)) {
                    if (draggingRef.current?.section === "companies" && draggingRef.current.assignedFolderId === f.id) {
                      return;
                    }
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "move";
                    setDropTarget(f.id);
                    setReorderTarget(null);
                    setUnassignDropActive(false);
                    return;
                  }
                  if (foldersDraggable && (draggingRef.current?.section === "folders" || hasMimeType(e.dataTransfer, FOLDER_MIME))) {
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "move";
                    if (draggingRef.current?.id === f.id) {
                      setReorderTarget(null);
                      return;
                    }
                    const position = dropPosition(e.currentTarget, e.clientY);
                    setReorderTarget((prev) =>
                      prev?.section === "folders" && prev.id === f.id && prev.position === position
                        ? prev
                        : { section: "folders", id: f.id, position },
                    );
                  }
                }}
                onDragLeave={(e) => {
                  if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
                  setDropTarget((d) => (d === f.id ? null : d));
                  setReorderTarget((prev) => (prev?.section === "folders" && prev.id === f.id ? null : prev));
                }}
                onDrop={(e) => {
                  e.preventDefault();
                  setDropTarget(null);
                  const itemId = e.dataTransfer.getData(ITEM_MIME);
                  if (itemId) {
                    clearDrag();
                    void call("org.addToFolder", { itemId, folderId: f.id });
                    return;
                  }
                  if (isCompanyDrag(e.dataTransfer)) {
                    const rawCompanyId =
                      e.dataTransfer.getData(COMPANY_MIME) ||
                      (draggingRef.current?.section === "companies" ? draggingRef.current.id : "");
                    const co = findCompanyByDragId(rawCompanyId);
                    clearDrag();
                    if (co) {
                      const existingRule = findCompanyProjectRule(co, rules, liveFolderIds);
                      if (existingRule?.folderId !== f.id) {
                        onDropCompanyToFolder?.(co, f);
                      }
                    }
                    return;
                  }
                  if (!foldersDraggable) {
                    clearDrag();
                    return;
                  }
                  const draggedId = e.dataTransfer.getData(FOLDER_MIME) || (draggingRef.current?.section === "folders" ? draggingRef.current.id : "");
                  const position =
                    reorderTarget?.section === "folders" && reorderTarget.id === f.id
                      ? reorderTarget.position
                      : dropPosition(e.currentTarget, e.clientY);
                  clearDrag();
                  if (!draggedId || draggedId === f.id) return;
                  const next = reorderIds(folders.map((x) => x.id), draggedId, f.id, position);
                  if (next) onSidebarOrderChange?.({ section: "folders", sort: "custom", order: next });
                }}
              >
                <button
                  aria-current={active && scope.type === "folder" && scope.id === f.id ? "page" : undefined}
                  onClick={() => setScope({ type: "folder", id: f.id })}
                >
                  <span className="nav-folder-glyph" aria-hidden="true">
                    <Icons.folder />
                  </span>
                  <span className="nav-l" title={f.name}>{f.name}</span>
                  <span className="c">{f.count}</span>
                </button>
                {nested.length > 0 && (
                  <button
                    type="button"
                    className="nav-folder-toggle"
                    aria-expanded={isExpanded}
                    aria-label={isExpanded ? `Recolher empresas de ${f.name}` : `Expandir empresas de ${f.name}`}
                    data-tip={isExpanded ? "Ocultar empresas" : "Mostrar empresas"}
                    onClick={(e) => {
                      e.stopPropagation();
                      toggleFolderExpand(f.id);
                    }}
                  >
                    {isExpanded ? <Icons.chevDown /> : <Icons.chev />}
                  </button>
                )}
                <MenuSpecButton
                  spec={spec}
                  triggerClassName="nav-more"
                  ariaLabel={`Opções do projeto ${f.name}`}
                  side="right"
                  align="start"
                />
              </div>
              {nested.length > 0 && isExpanded && (
                <ul className="nav-sublist" data-folder-companies={f.id}>
                  {nested.map((c) => {
                    const cid = c.id || c.domain;
                    const canonicalCid = canonicalCompanyId(c);
                    const current =
                      scope.type === "company" &&
                      (scope.domain === cid || scope.domain === canonicalCid || scope.domain === c.domain || Boolean(c.domains?.includes(scope.domain)));
                    const canDragNested = !pendingSortSections?.has("companies");
                    return (
                      <li key={cid}>
                        <div
                          data-company-domain={c.domain}
                          data-company-id={cid}
                          data-parent-folder-id={f.id}
                          data-ctx="company"
                          data-ctx-id={cid}
                          className={
                            "nav-company nav-company-nested" +
                            (dragging?.section === "companies" && dragging.id === cid ? " dragging" : "")
                          }
                          draggable={canDragNested}
                          onDragStart={(e) => {
                            if (!canDragNested) {
                              e.preventDefault();
                              return;
                            }
                            draggingRef.current = { section: "companies", id: cid, assignedFolderId: f.id };
                            setDragging({ section: "companies", id: cid, assignedFolderId: f.id });
                            e.dataTransfer.setData(COMPANY_MIME, cid);
                            e.dataTransfer.setData("text/plain", c.name);
                            e.dataTransfer.effectAllowed = "move";
                          }}
                          onDragEnd={clearDrag}
                        >
                          <button
                            title={`${(c.domains?.length ? c.domains : [c.domain]).filter(Boolean).join(", ") || c.name} · ${c.people === 1 ? "1 pessoa" : `${c.people} pessoas`}`}
                            aria-current={active && current ? "page" : undefined}
                            onClick={() => setScope({ type: "company", domain: cid })}
                          >
                            {c.domain ? (
                              <CompanyMark domain={c.domain} name={c.name} />
                            ) : (
                              <span className="nav-co letter" aria-hidden="true">{c.name.slice(0, 1).toUpperCase()}</span>
                            )}
                            <span className="nav-l">{c.name}</span>
                            <span className="c">{c.count}</span>
                          </button>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          );
        })}

        {unfiledCount > 0 && (
          <button
            type="button"
            className="nav-unfiled"
            aria-current={active && scope.type === "unfiled" ? "page" : undefined}
            onClick={() => setScope({ type: "unfiled" })}
          >
            <Icons.folder />
            <span className="nav-l">Sem projeto</span>
            <span className="c">{unfiledCount}</span>
          </button>
        )}
      </SidebarSection>

      {(companies.length > 0 || hiddenCompanies.length > 0 || onNewCompany) && (
        <SidebarSection
          id="companies"
          title="Empresas"
          ariaLabel="Empresas"
          collapsed={collapsed.has("companies")}
          onToggleCollapse={() => toggleSection("companies")}
          totalCount={ungroupedCompanies.length > 0 ? ungroupedCompanies.length : undefined}
          plusAction={
            onNewCompany ? (
              <button
                type="button"
                className="nav-add"
                aria-label="Nova empresa"
                onClick={(e) => {
                  e.stopPropagation();
                  onNewCompany();
                }}
              >
                <Icons.plus />
              </button>
            ) : undefined
          }
          activeKey={active && scope.type === "company" ? activeScopeKey : undefined}
          itemCount={ungroupedCompanies.length}
          className={unassignDropActive ? "drop-unassign" : undefined}
          sectionDragProps={{
            onDragOver: (e) => {
              if (!isAssignedCompanyDrag(e.dataTransfer)) return;
              e.preventDefault();
              e.dataTransfer.dropEffect = "move";
              setUnassignDropActive(true);
              setReorderTarget(null);
            },
            onDragLeave: (e) => {
              if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
              setUnassignDropActive(false);
            },
            onDrop: (e) => {
              if (!isCompanyDrag(e.dataTransfer)) return;
              const rawCompanyId =
                e.dataTransfer.getData(COMPANY_MIME) ||
                (draggingRef.current?.section === "companies" ? draggingRef.current.id : "");
              const co = findCompanyByDragId(rawCompanyId);
              const existingRule = co ? findCompanyProjectRule(co, rules, liveFolderIds) : null;
              if (!co || (!existingRule && !draggingRef.current?.assignedFolderId)) return;
              e.preventDefault();
              clearDrag();
              onDropCompanyToUnassign?.(co);
            },
          }}
        >
          {ungroupedCompanies.length === 0 && hiddenCompanies.length > 0 && (
            <span className="nav-hint">
              {hiddenCompanies.length === 1 ? "1 empresa está oculta" : `${hiddenCompanies.length} empresas estão ocultas`}. Clique com o botão direito para mostrar.
            </span>
          )}
          {ungroupedCompanies.length === 0 && companies.length > 0 && hiddenCompanies.length === 0 && (
            <span className="nav-hint">
              {unassignDropActive ? "Solte para voltar para Empresas." : "Todas as empresas estão agrupadas em projetos."}
            </span>
          )}
          {ungroupedCompanies.map((c) => {
            const cid = c.id || c.domain;
            const current =
              scope.type === "company" &&
              (scope.domain === cid || scope.domain === c.domain || Boolean(c.domains?.includes(scope.domain)));
            return (
              <div
                key={cid}
                data-company-domain={c.domain}
                data-company-id={cid}
                data-ctx="company"
                data-ctx-id={cid}
                className={"nav-company" + reorderClass("companies", cid)}
                draggable={companiesDraggable}
                onDragStart={(e) => {
                  if (!companiesDraggable) {
                    e.preventDefault();
                    return;
                  }
                  draggingRef.current = { section: "companies", id: cid, assignedFolderId: null };
                  setDragging({ section: "companies", id: cid, assignedFolderId: null });
                  e.dataTransfer.setData(COMPANY_MIME, cid);
                  e.dataTransfer.setData("text/plain", c.name);
                  e.dataTransfer.effectAllowed = "move";
                }}
                onDragEnd={clearDrag}
                onDragOver={(e) => {
                  if (isAssignedCompanyDrag(e.dataTransfer)) {
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "move";
                    setUnassignDropActive(true);
                    setReorderTarget(null);
                    return;
                  }
                  if (companiesCanReorder && (draggingRef.current?.section === "companies" || hasMimeType(e.dataTransfer, COMPANY_MIME))) {
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "move";
                    if (draggingRef.current?.id === cid) {
                      setReorderTarget(null);
                      return;
                    }
                    const position = dropPosition(e.currentTarget, e.clientY);
                    setReorderTarget((prev) =>
                      prev?.section === "companies" && prev.id === cid && prev.position === position
                        ? prev
                        : { section: "companies", id: cid, position },
                    );
                  }
                }}
                onDragLeave={(e) => {
                  if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
                  setReorderTarget((prev) => (prev?.section === "companies" && prev.id === cid ? null : prev));
                }}
                onDrop={(e) => {
                  e.preventDefault();
                  const draggedId = e.dataTransfer.getData(COMPANY_MIME) || (draggingRef.current?.section === "companies" ? draggingRef.current.id : "");
                  if (isAssignedCompanyDrag(e.dataTransfer)) {
                    e.stopPropagation();
                    const co = findCompanyByDragId(draggedId);
                    clearDrag();
                    if (co) onDropCompanyToUnassign?.(co);
                    return;
                  }
                  if (!companiesCanReorder) {
                    clearDrag();
                    return;
                  }
                  const position =
                    reorderTarget?.section === "companies" && reorderTarget.id === cid
                      ? reorderTarget.position
                      : dropPosition(e.currentTarget, e.clientY);
                  clearDrag();
                  if (!draggedId || draggedId === cid) return;
                  const next = reorderIds(ungroupedCompanies.map((x) => x.id || x.domain), draggedId, cid, position);
                  if (next) onSidebarOrderChange?.({ section: "companies", sort: "custom", order: next });
                }}
              >
                <button
                  title={`${(c.domains?.length ? c.domains : [c.domain]).filter(Boolean).join(", ") || c.name} · ${c.people === 1 ? "1 pessoa" : `${c.people} pessoas`}`}
                  aria-current={active && current ? "page" : undefined}
                  onClick={() => setScope({ type: "company", domain: cid })}
                >
                  {c.domain ? (
                    <CompanyMark domain={c.domain} name={c.name} />
                  ) : (
                    <span className="nav-co letter" aria-hidden="true">{c.name.slice(0, 1).toUpperCase()}</span>
                  )}
                  <span className="nav-l">{c.name}</span>
                  <span className="c">{c.count}</span>
                </button>
              </div>
            );
          })}
        </SidebarSection>
      )}

      {(people.length > 0 || hiddenPeople.length > 0) && (
        <SidebarSection
          id="people"
          title="Pessoas"
          ariaLabel="Pessoas"
          collapsed={collapsed.has("people")}
          onToggleCollapse={() => toggleSection("people")}
          totalCount={people.length > 0 ? people.length : undefined}
          activeKey={active && scope.type === "person" ? activeScopeKey : undefined}
          itemCount={people.length}
        >
          {people.length === 0 && hiddenPeople.length > 0 && (
            <span className="nav-hint">
              {hiddenPeople.length === 1 ? "1 pessoa está oculta" : `${hiddenPeople.length} pessoas estão ocultas`}. Clique com o botão direito para mostrar.
            </span>
          )}
          {people.map((p) => (
            <button
              key={p.key}
              data-person-key={p.key}
              data-ctx="person"
              data-ctx-id={p.key}
              title={p.email ?? undefined}
              aria-current={active && scope.type === "person" && scope.key === p.key ? "page" : undefined}
              onClick={() => setScope({ type: "person", key: p.key })}
            >
              <PersonFace className="face nav-face" name={p.name} email={p.email} />
              <span className="nav-l">{p.name}</span>
              <span className="c">{p.count}</span>
            </button>
          ))}
        </SidebarSection>
      )}

      {tags.length > 0 && (
        <SidebarSection
          id="tags"
          title="Etiquetas"
          ariaLabel="Etiquetas"
          collapsed={collapsed.has("tags")}
          onToggleCollapse={() => toggleSection("tags")}
          totalCount={tags.length > 0 ? tags.length : undefined}
          activeKey={active && scope.type === "tag" ? activeScopeKey : undefined}
          itemCount={tags.length}
        >
          {tags.map((t) => (
            <button
              key={t.name}
              data-tag-name={t.name}
              data-ctx="tag"
              data-ctx-id={t.name}
              aria-current={active && scope.type === "tag" && scope.name === t.name ? "page" : undefined}
              onClick={() => setScope({ type: "tag", name: t.name })}
            >
              <span className="nav-hash" aria-hidden="true">#</span>
              <span className="nav-l" title={t.name}>{t.name}</span>
              <span className="c">{t.count}</span>
            </button>
          ))}
        </SidebarSection>
      )}
    </>
  );
}

/** Deleting a project never deletes its meetings; every project is deletable. */
export function DeleteFolderDialog({
  folder,
  onOpenChange,
}: {
  folder: FolderSummary | null;
  onOpenChange: (o: boolean) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setError(null);
  }, [folder?.id]);
  return (
    <AlertDialog.Root open={!!folder} onOpenChange={(next) => { if (!busy || next) onOpenChange(next); }}>
      <AlertDialog.Portal>
        <AlertDialog.Backdrop className="scrim" />
        <AlertDialog.Popup className="mini-dialog">
          <AlertDialog.Title className="h2 sm">Excluir o projeto “{folder?.name}”?</AlertDialog.Title>
          <AlertDialog.Description className="dlg-sub">
            {folder?.count === 1 ? "A reunião dele continua" : `As ${folder?.count ?? 0} reuniões dele continuam`} no Início, com as etiquetas.
          </AlertDialog.Description>
          {error && <p className="field-err" role="alert">{error}</p>}
          <div className="dlg-a">
            <AlertDialog.Close className="btn g" disabled={busy}>Cancelar</AlertDialog.Close>
            <button
              className="btn danger"
              disabled={busy}
              onClick={async () => {
                if (!folder) return;
                setBusy(true);
                setError(null);
                try {
                  await call("org.deleteFolder", { folderId: folder.id });
                  onOpenChange(false);
                } catch (e) {
                  setError(e instanceof Error ? e.message : "Não foi possível excluir esse projeto. Tente de novo.");
                } finally {
                  setBusy(false);
                }
              }}
            >
              Excluir projeto
            </button>
          </div>
        </AlertDialog.Popup>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}

/** Confirmation before permanently deleting a meeting, dictation, command, or memo. */
export function DeleteItemDialog({
  item,
  onOpenChange,
  onDeleted,
  onConfirm,
}: {
  item: FeedItem | null;
  onOpenChange: (o: boolean) => void;
  onDeleted?: () => void;
  /** When given, the caller deletes (after a moment in which it can be undone). */
  onConfirm?: (item: FeedItem) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setError(null);
  }, [item?.id]);
  const kind = item?.kind ?? "meeting";
  const noun = kind === "dictation" ? "ditado" : kind === "memo" ? "memo" : kind === "command" ? "comando" : "reunião";
  const thisNoun = kind === "meeting" ? `esta ${noun}` : `este ${noun}`;
  const raw = item?.title || item?.text || thisNoun;
  const label = raw.length > 60 ? `${raw.slice(0, 57).trimEnd()}…` : raw;
  const lost =
    kind === "dictation"
      ? "este ditado e o áudio"
      : kind === "memo"
        ? "este memo, o áudio e a transcrição"
        : kind === "command"
          ? "este comando de voz"
          : "esta reunião, a gravação, a transcrição e a ata";
  return (
    <AlertDialog.Root open={!!item} onOpenChange={onOpenChange}>
      <AlertDialog.Portal>
        <AlertDialog.Backdrop className="scrim" />
        <AlertDialog.Popup className="mini-dialog">
          <AlertDialog.Title className="h2 sm">Excluir “{label}”?</AlertDialog.Title>
          <AlertDialog.Description className="dlg-sub">
            {onConfirm
              ? `Isso exclui ${lost} do Entrelinhas. Você tem alguns segundos para desfazer; depois, é para sempre.`
              : `Isso exclui ${lost} do Entrelinhas para sempre. Não dá para desfazer.`}
          </AlertDialog.Description>
          {error && <p className="field-err" role="alert">{error}</p>}
          <div className="dlg-a">
            <AlertDialog.Close className="btn g" disabled={busy}>Cancelar</AlertDialog.Close>
            <button
              className="btn danger"
              disabled={busy}
              onClick={async () => {
                if (!item) return;
                if (onConfirm) {
                  onConfirm(item);
                  onOpenChange(false);
                  return;
                }
                setBusy(true);
                setError(null);
                try {
                  const res = await call("item.delete", { id: item.id });
                  if (!res?.ok) {
                    setError(`Não é possível excluir ${thisNoun} durante a gravação ou a finalização. Tente de novo quando terminar de salvar.`);
                    return;
                  }
                  onDeleted?.();
                  onOpenChange(false);
                } catch (e) {
                  setError(e instanceof Error ? e.message : `Não foi possível excluir ${thisNoun}. Tente de novo.`);
                } finally {
                  setBusy(false);
                }
              }}
            >
              Excluir {noun}
            </button>
          </div>
        </AlertDialog.Popup>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}
