import { useState } from "react";
import { call, type AskRecipe } from "../bridge";
import { notifyAIChanged } from "./AIStatusPill";
import { Icons } from "./Icons";
import "./ai-status.css";
import { ConfirmButton } from "./ConfirmButton";

const STARTER_PRESETS: { title: string; prompt: string }[] = [
  {
    title: "E-mail de acompanhamento",
    prompt: "Escreva um e-mail curto de acompanhamento resumindo as principais decisões, os responsáveis e os próximos passos, com datas.",
  },
  {
    title: "Resumo executivo",
    prompt: "Resuma os resultados estratégicos, as escolhas feitas e os impedimentos em 3 tópicos executivos objetivos.",
  },
  {
    title: "Objeções do cliente",
    prompt: "Liste cada objeção do cliente, cada preocupação com prazo ou preço e como a equipe respondeu.",
  },
  {
    title: "Decisões técnicas",
    prompt: "Extraia as decisões de arquitetura, as restrições do sistema e as questões de engenharia ainda em aberto.",
  },
];

export function AskTemplatesManager({
  recipes,
  onRecipesChange,
  onRunRecipe,
}: {
  recipes: AskRecipe[];
  onRecipesChange: (next: AskRecipe[]) => void;
  onRunRecipe?: (recipe: AskRecipe) => void;
}) {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [title, setTitle] = useState("");
  const [prompt, setPrompt] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const openCreate = (preset?: { title: string; prompt: string }) => {
    setEditingId(null);
    setCreating(true);
    setTitle(preset?.title ?? "");
    setPrompt(preset?.prompt ?? "");
    setError(null);
  };

  const openEdit = (recipe: AskRecipe) => {
    if (recipe.isBuiltIn) {
      openCreate({ title: `${recipe.title} (personalizado)`, prompt: recipe.prompt ?? recipe.title });
      return;
    }
    setCreating(true);
    setEditingId(recipe.id);
    setTitle(recipe.title);
    setPrompt(recipe.prompt ?? "");
    setError(null);
  };

  const closeForm = () => {
    setCreating(false);
    setEditingId(null);
    setTitle("");
    setPrompt("");
    setError(null);
  };

  const save = async (saveTitle = title, savePrompt = prompt, saveId = editingId) => {
    const cleanTitle = saveTitle.trim();
    const cleanPrompt = savePrompt.trim();
    if (!cleanTitle || !cleanPrompt) {
      setError("Informe o nome do botão e as instruções do prompt.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const next = await call("meetings.saveRecipe", {
        ...(saveId ? { id: saveId } : {}),
        title: cleanTitle,
        prompt: cleanPrompt,
      });
      onRecipesChange(next);
      notifyAIChanged();
      closeForm();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: string) => {
    setBusy(true);
    setError(null);
    try {
      const next = await call("meetings.deleteRecipe", { id });
      onRecipesChange(next);
      notifyAIChanged();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="ask-tpl-mgr" aria-label="Modelos de pergunta rápida">
      <div className="ask-tpl-head">
        <strong>Modelos de pergunta rápida</strong>
        <button
          type="button"
          className="btn s sm"
          disabled={busy}
          onClick={() => openCreate()}
        >
          <Icons.plus />
          Novo modelo
        </button>
      </div>

      <div className="ask-tpl-starters">
        <span>Adicionar sugestão:</span>
        {STARTER_PRESETS.map((preset) => (
          <button
            key={preset.title}
            type="button"
            className="md-ask-chip"
            disabled={busy}
            onClick={() => void save(preset.title, preset.prompt, null)}
          >
            + {preset.title}
          </button>
        ))}
      </div>

      {creating && (
        <div className="ask-tpl-form">
          <input
            type="text"
            aria-label="Nome do modelo"
            placeholder="Nome do botão (ex.: Resumo executivo)"
            value={title}
            disabled={busy}
            onChange={(e) => setTitle(e.target.value)}
          />
          <textarea
            aria-label="Prompt do modelo"
            placeholder="Prompt enviado à IA quando você clica nesta pergunta rápida…"
            value={prompt}
            disabled={busy}
            onChange={(e) => setPrompt(e.target.value)}
          />
          {error && <small role="alert" style={{ color: "var(--err)" }}>{error}</small>}
          <div className="ask-tpl-form-acts">
            <button type="button" className="btn g sm" disabled={busy} onClick={closeForm}>
              Cancelar
            </button>
            <button type="button" className="btn p sm" disabled={busy} onClick={() => void save()}>
              {busy ? "Salvando…" : editingId ? "Salvar modelo" : "Adicionar modelo"}
            </button>
          </div>
        </div>
      )}

      {error && !creating && (
        <small role="alert" style={{ color: "var(--err)" }}>{error}</small>
      )}

      <div className="ask-tpl-list">
        {recipes.map((r) => (
          <div key={r.id} className="ask-tpl-item">
            <div className="ask-tpl-item-w">
              <div className="ask-tpl-item-top">
                <b>{r.title}</b>
                {r.isBuiltIn && <span className="ask-tpl-badge">Embutido</span>}
              </div>
              <small>{r.prompt || r.title}</small>
            </div>
            <div className="ask-tpl-acts">
              {onRunRecipe && (
                <button
                  type="button"
                  className="btn g sm"
                  disabled={busy}
                  onClick={() => onRunRecipe(r)}
                >
                  Perguntar
                </button>
              )}
              <button
                type="button"
                className="btn g sm"
                disabled={busy}
                onClick={() => openEdit(r)}
              >
                {r.isBuiltIn ? "Duplicar" : "Editar"}
              </button>
              {!r.isBuiltIn && (
                <ConfirmButton
                  className="btn g sm"
                  question="Excluir?"
                  disabled={busy}
                  aria-label={`Excluir ${r.title}`}
                  onConfirm={() => void remove(r.id)}
                >
                  Excluir
                </ConfirmButton>
              )}
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
