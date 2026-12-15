import { useMemo, useState } from "react";
import { Dialog } from "@base-ui/react/dialog";
import {
  call,
  type CompanySummary,
  type FeedItem,
  type FilingRuleDTO,
  type FilingRuleKind,
  type FolderSummary,
  type PersonSummary,
  type ProjectTemplateSummary,
} from "../bridge";
import { Icons } from "./Icons";

function ruleDescription(
  rule: FilingRuleDTO,
  companies: CompanySummary[],
  people: PersonSummary[]
): { prefix: string; target: string } {
  switch (rule.kind) {
    case "company": {
      const co = companies.find((c) => (c.id || `co_dom_${c.domain}`).toLowerCase() === rule.value.toLowerCase());
      return { prefix: "Empresa é", target: co?.name ?? rule.value.replace(/^co_dom_/, "") };
    }
    case "person": {
      const person = people.find((p) => (p.email ?? p.key).toLowerCase() === rule.value.toLowerCase());
      return { prefix: "Pessoa é", target: person?.name ?? rule.value };
    }
    case "series":
      return { prefix: "Série recorrente", target: rule.value };
    case "titleContains":
      return { prefix: "Título contém", target: rule.value };
  }
}

/** Project Filing Rules dialog: view/delete active rules, add custom rules, and
 *  toggle opt-in suggested keyword rules when the project came from a template. */
export function FilingRulesDialog({
  folder,
  rules,
  templates,
  companies,
  people,
  items = [],
  onOpenChange,
}: {
  folder: FolderSummary | null;
  rules: FilingRuleDTO[];
  templates: ProjectTemplateSummary[];
  companies: CompanySummary[];
  people: PersonSummary[];
  items?: FeedItem[];
  onOpenChange: (open: boolean) => void;
}) {
  const [adding, setAdding] = useState(false);
  const [kind, setKind] = useState<FilingRuleKind>("company");
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const projectRules = useMemo(
    () => (folder ? rules.filter((r) => r.folderId === folder.id) : []),
    [folder, rules]
  );

  const matchedTemplate = useMemo(
    () =>
      folder
        ? templates.find(
            (t) =>
              folder.origin === `template:${t.id}` ||
              t.id === folder.id ||
              t.name.trim().toLowerCase() === folder.name.trim().toLowerCase()
          ) ?? null
        : null,
    [folder, templates]
  );

  const seriesOptions = useMemo(() => {
    const bySeries = new Map<string, { id: string; label: string }>();
    for (const it of items) {
      if (it.kind !== "meeting" || !it.calendarEventID) continue;
      const key = it.calendarEventID.trim().toLowerCase();
      if (!key || bySeries.has(key)) continue;
      bySeries.set(key, { id: it.calendarEventID.trim(), label: it.title || it.calendarEventID.trim() });
    }
    return [...bySeries.values()];
  }, [items]);

  const handleAdd = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!folder || !value.trim()) return;
    setBusy(true);
    setError(null);
    try {
      await call("org.addRule", { folderId: folder.id, kind, value: value.trim() });
      setValue("");
      setAdding(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog.Root
      open={!!folder}
      onOpenChange={(next) => {
        if (!next) {
          setAdding(false);
          setValue("");
          setError(null);
        }
        onOpenChange(next);
      }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="mini-dialog imp">
          <Dialog.Title className="h2 sm">Regras de organização — {folder?.name}</Dialog.Title>
          <p className="dlg-sub">Novas reuniões que seguem estas regras vão direto para {folder?.name}.</p>

          <div className="rules-list">
            {projectRules.length === 0 && !adding && (
              <p className="rules-empty">Este projeto ainda não tem regras de arquivamento automático.</p>
            )}
            {projectRules.map((rule) => {
              const desc = ruleDescription(rule, companies, people);
              return (
                <div key={rule.id} className="set">
                  <div>
                    <b>{desc.prefix} <span className="rule-val">{desc.target}</span></b>
                  </div>
                  <button
                    type="button"
                    className="row-act"
                    aria-label={`Remover regra: ${desc.prefix} ${desc.target}`}
                    onClick={() => void call("org.removeRule", { ruleId: rule.id })}
                  >
                    <Icons.x />
                  </button>
                </div>
              );
            })}
          </div>

          {matchedTemplate?.suggestedKeywords && matchedTemplate.suggestedKeywords.length > 0 && (
            <div className="rules-sugg">
              <span className="eyebrow">Sugestões para {matchedTemplate.name}</span>
              <div className="rules-kw-row">
                {matchedTemplate.suggestedKeywords.map((kw) => {
                  const active = projectRules.find(
                    (r) => r.kind === "titleContains" && r.value.toLowerCase() === kw.toLowerCase()
                  );
                  return (
                    <button
                      key={kw}
                      type="button"
                      className={"tag-chip" + (active ? " on" : " ghost")}
                      onClick={() => {
                        if (!folder) return;
                        if (active) void call("org.removeRule", { ruleId: active.id });
                        else void call("org.addRule", { folderId: folder.id, kind: "titleContains", value: kw });
                      }}
                    >
                      {active && <Icons.check />}
                      título: “{kw}”
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {adding ? (
            <form className="rules-add" onSubmit={handleAdd}>
              <span className="set-select-wrap">
                <select
                  className="set-select"
                  aria-label="Tipo de regra"
                  value={kind}
                  onChange={(e) => {
                    setKind(e.target.value as FilingRuleKind);
                    setValue("");
                    setError(null);
                  }}
                >
                  <option value="company">Empresa</option>
                  <option value="person">Pessoa</option>
                  <option value="series">Série recorrente</option>
                  <option value="titleContains">Título contém</option>
                </select>
                <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
              </span>
              {kind === "company" ? (
                <span className="set-select-wrap">
                  <select
                    className="set-select"
                    aria-label="Escolher empresa"
                    value={value}
                    onChange={(e) => setValue(e.target.value)}
                  >
                    <option value="">Escolha a empresa…</option>
                    {companies.map((c) => {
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
              ) : kind === "person" ? (
                <span className="set-select-wrap">
                  <select
                    className="set-select"
                    aria-label="Escolher pessoa"
                    value={value}
                    onChange={(e) => setValue(e.target.value)}
                  >
                    <option value="">Escolha a pessoa…</option>
                    {people.filter((p) => p.email).map((p) => (
                      <option key={p.key} value={p.email!}>
                        {p.name} ({p.email})
                      </option>
                    ))}
                  </select>
                  <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
                </span>
              ) : kind === "series" && seriesOptions.length > 0 ? (
                <span className="set-select-wrap">
                  <select
                    className="set-select"
                    aria-label="Escolher série da agenda"
                    value={value}
                    onChange={(e) => setValue(e.target.value)}
                  >
                    <option value="">Escolha a série…</option>
                    {seriesOptions.map((s) => (
                      <option key={s.id} value={s.id}>
                        {s.label}
                      </option>
                    ))}
                  </select>
                  <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
                </span>
              ) : (
                <input
                  autoFocus
                  className="ai-input"
                  value={value}
                  onChange={(e) => setValue(e.target.value)}
                  placeholder={kind === "series" ? "ID da série na agenda…" : "Palavra no título da reunião…"}
                  aria-label={kind === "series" ? "ID da série na agenda" : "Palavra-chave do título"}
                />
              )}
              <button type="submit" className="btn p sm" disabled={busy || !value.trim()}>Adicionar</button>
              <button type="button" className="btn g sm" onClick={() => setAdding(false)}>Cancelar</button>
            </form>
          ) : (
            <div className="rules-add-trigger">
              <button type="button" className="btn s sm" onClick={() => setAdding(true)}>
                <Icons.plus />Adicionar regra
              </button>
            </div>
          )}

          {error && <p className="field-err" role="alert">{error}</p>}
          <div className="dlg-a">
            <Dialog.Close className="btn p sm">Concluir</Dialog.Close>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
