import type { ReactNode } from "react";
import { Icons } from "./components/Icons";
import { isWindowsPlatform } from "./platform";

// Settings information architecture: eight flat pages, two subviews opened from
// Dictation, the table that sends every older page id somewhere sensible, and
// the search index behind "Search settings…". Pure data and functions (no
// screens), so App.tsx, the Settings screens and the tests all read one source.

/** Every id a link, a push (`nav.open`) or `?settings=` may name. The first
 *  eight render; the rest are older pages kept so their links still land. */
export type SettingsPage =
  | "overview"
  | "general"
  | "labs"
  | "dictation"
  | "speech-models"
  | "memos"
  | "writing"
  | "meetings"
  | "live"
  | "indicators"
  | "commands"
  | "privacy"
  | "ai"
  | "vocabulary"
  | "mcp"
  | "account"
  | "diagnostics";

/** What Settings actually renders: the sidebar pages and Dictation's two subviews. */

/** True while voice commands are hidden until they're ready: their Settings page goes away. */
export const COMMANDS_HIDDEN: boolean = false;

export type SettingsView = "dictation" | "meetings" | "live" | "indicators" | "ai" | "commands" | "privacy" | "general" | "speech-models" | "vocabulary";

export const SETTINGS_SIDEBAR: readonly SettingsView[] = ["general", "dictation", "meetings", "live", "indicators", "ai", "commands", "privacy"];
export const SETTINGS_SUBVIEWS: readonly SettingsView[] = ["speech-models", "vocabulary"];

export interface SettingsPageMeta {
  id: SettingsPage;
  label: string;
  title: string;
  sub?: string;
  /** Extra words "Search settings…" matches. */
  keywords?: string;
  icon: () => ReactNode;
  /** Not a sidebar row: a subview or an older id that routes elsewhere. */
  hidden?: boolean;
  /** Subviews open from this page and show a "← Parent" header. */
  parent?: SettingsView;
}

/** The seven sidebar pages in order, then the subviews, then older ids. */
export const SETTINGS_PAGES: SettingsPageMeta[] = [
  {
    id: "general", label: "Geral", title: "Geral",
    sub: "Inicialização, sons, ajuda e backups.",
    keywords: "barra de tarefas bandeja iniciar inicialização login sons volume backup importar exportar diagnóstico experimentos verificar configuração taskbar startup",
    icon: () => <Icons.gear />,
  },
  {
    id: "dictation", label: "Ditado", title: "Ditado",
    sub: "Sua tecla de ativação, o microfone, os idiomas e como as palavras são escritas.",
    keywords: "atalho tecla de ativação segurar alternar microfone mic idioma língua inglês português colar área de transferência enter estilo de escrita vocabulário memo modelo de fala hotkey",
    icon: () => <Icons.dictation />,
  },
  {
    id: "meetings", label: "Reuniões", title: "Reuniões",
    sub: "Quando as reuniões são gravadas, a ata que recebem e o que acontece depois.",
    keywords: "agenda calendário detectar gravar transcrição identificação de voz participante quem fala webhook ata modelos perguntar pausar mídia",
    icon: () => <Icons.meeting />,
  },
  {
    id: "live", label: "Ao vivo", title: "Ao vivo",
    sub: "Legendas e interpretação durante as chamadas, e os serviços que elas usam.",
    keywords: "legendas tradução traduzir interpretação intérprete soniox elevenlabs chave api custo preço nuvem vb-cable microfone virtual voz tecla",
    icon: () => <Icons.captions />,
  },
  {
    id: "indicators", label: "Indicador", title: "Indicador",
    keywords: "indicador notch pílula orbe cursor ponto borda bandeja tela aparência prévia ao vivo palavras monitor fixar seguir pill orb",
    icon: () => <Icons.indicator />,
  },
  {
    id: "ai", label: "IA", title: "IA",
    keywords: "ia processamento ata perguntar motor modelo ollama lm studio local chave de api byok claude codex gemini cli limpeza mcp apps chatgpt cursor ai",
    icon: () => <Icons.cpu />,
  },
  {
    id: "commands", label: "Comandos de voz", title: "Comandos de voz",
    sub: "Fale um pedido e o Entrelinhas o envia ao seu agente de programação.",
    keywords: "comandos de voz agente bot webhook grokbot openclaw hermes destino regras de pasta teste",
    icon: () => <Icons.command />,
    hidden: COMMANDS_HIDDEN,
  },
  {
    id: "privacy", label: "Privacidade", title: "Privacidade",
    sub: "O que o Entrelinhas guarda e o que ele lê.",
    keywords: "privacidade retenção histórico armazenamento áudio gravações apps ignorados contexto http api apagar excluir dados",
    icon: () => <Icons.shield />,
  },
  // Subviews, opened from Dictation.
  { id: "speech-models", label: "Modelos de fala", title: "Modelos de fala", hidden: true, parent: "dictation", icon: () => <Icons.speech />,
    keywords: "modelos parakeet nemotron qwen cohere idioma recomendado baixar download transcrição offline" },
  { id: "vocabulary", label: "Vocabulário", title: "Vocabulário", hidden: true, parent: "dictation", icon: () => <Icons.words />,
    keywords: "palavras dicionário grafia nomes aprendidas termos" },
  // Older ids: kept so links, pushes and ?settings= still land (see LEGACY_SETTINGS_ROUTES).
  { id: "overview", label: "Configurações", title: "Configurações", hidden: true, icon: () => <Icons.gear /> },
  { id: "writing", label: "Escrita", title: "Ditado", hidden: true, icon: () => <Icons.pen /> },
  { id: "memos", label: "Memos", title: "Ditado", hidden: true, icon: () => <Icons.memo /> },
  { id: "mcp", label: "Apps de IA", title: "IA", hidden: true, icon: () => <Icons.mcpLogo /> },
  { id: "account", label: "Ajuda", title: "Geral", hidden: true, icon: () => <Icons.support /> },
  { id: "diagnostics", label: "Relatório de diagnóstico", title: "Geral", hidden: true, icon: () => <Icons.pulse /> },
  { id: "labs", label: "Experimentos", title: "Geral", hidden: true, icon: () => <Icons.labs /> },
];

export const isSettingsPage = (v: string | null | undefined): v is SettingsPage => SETTINGS_PAGES.some((p) => p.id === v);
export const isSettingsView = (v: string | null | undefined): v is SettingsView =>
  SETTINGS_SIDEBAR.includes(v as SettingsView) || SETTINGS_SUBVIEWS.includes(v as SettingsView);

// ── routing ────────────────────────────────────────────────────────────────

export interface SettingsRoute {
  page: SettingsView;
  /** Element id to reveal once the page renders. */
  anchor?: string;
  /** The anchor sits inside the page's collapsed Advanced section. */
  openAdvanced?: boolean;
}

/** Every older page id (and the section names Swift and older links send) → where it lives now.
 *  `?settings=`, `nav.open` and `openSettings` all go through this one table. */
export const LEGACY_SETTINGS_ROUTES: Readonly<Record<string, SettingsRoute>> = {
  overview: { page: "general" },
  writing: { page: "dictation", anchor: "sec-writing-style" },
  memos: { page: "dictation", anchor: "sec-memos" },
  mcp: { page: "ai", anchor: "sec-ai-apps" },
  "ai-apps": { page: "ai", anchor: "sec-ai-apps" },
  account: { page: "general" },
  support: { page: "general" },
  backup: { page: "general", anchor: "sec-backup-import" },
  diagnostics: { page: "general", anchor: "sec-diagnostic-report", openAdvanced: true },
  labs: { page: "general", anchor: "sec-labs", openAdvanced: true },
  models: { page: "speech-models" },
  speech: { page: "speech-models" },
  dictionary: { page: "vocabulary" },
  indicator: { page: "indicators" },
  // Subtitles and interpretation lived on Reuniões until they got their own page.
  captions: { page: "live", anchor: "sec-captions" },
  interpret: { page: "live", anchor: "sec-interpret" },
  "dictation-indicator": { page: "indicators" },
  "meeting-indicator": { page: "indicators" },
};

/** Older in-page anchors that moved with their page (e.g. `#diagnostics` on Support). */
const LEGACY_ANCHORS: Readonly<Record<string, string>> = {
  diagnostics: "sec-diagnostic-report",
};

const MOVED_TO_LIVE = new Set(["sec-captions", "sec-interpret"]);
/** Voice commands lived on IA until they got their own page: where each of their sections is now. */
const MOVED_TO_COMMANDS: Readonly<Record<string, string>> = {
  "sec-voice-commands": "sec-command-mode",
  "sec-command-replies": "sec-command-mode",
  "sec-command-webhooks": "sec-command-webhooks",
  "sec-command-more": "sec-advanced",
};

/** Where a page id (current or older) and an optional anchor land. An explicit
 *  anchor wins over the table's; unknown ids open General. */
export function resolveSettingsRoute(id: string | null | undefined, anchor?: string | null): Required<Omit<SettingsRoute, "anchor">> & { anchor: string | null } {
  const key = (id ?? "").trim();
  const named = anchor?.trim() || null;
  const fixed = named ? (LEGACY_ANCHORS[named] ?? named) : null;
  // Subtitles and interpretation moved from Reuniões to Ao vivo: older links to them still land.
  if (key === "meetings" && fixed && MOVED_TO_LIVE.has(fixed)) return { page: "live", anchor: fixed, openAdvanced: false };
  if (key === "ai" && fixed && MOVED_TO_COMMANDS[fixed]) return { page: "commands", anchor: MOVED_TO_COMMANDS[fixed], openAdvanced: false };
  if (isSettingsView(key)) return { page: key, anchor: fixed, openAdvanced: false };
  const legacy = LEGACY_SETTINGS_ROUTES[key];
  if (legacy) return { page: legacy.page, anchor: fixed ?? legacy.anchor ?? null, openAdvanced: Boolean(legacy.openAdvanced) && !fixed };
  return { page: "general", anchor: fixed, openAdvanced: false };
}

export type ResolvedSettingsRoute = ReturnType<typeof resolveSettingsRoute>;

/** `?settings=<id>` (or the older `?vocabulary` / `?mcp`), with an optional `&anchor=`. Null when the URL names no Settings page. */
export function settingsRouteFromSearch(search: string): ResolvedSettingsRoute | null {
  const p = new URLSearchParams(search);
  const id = p.has("vocabulary") ? "vocabulary" : p.has("mcp") ? "mcp" : p.has("settings") ? p.get("settings") : null;
  if (id === null) return null;
  return resolveSettingsRoute(id, p.get("anchor"));
}

/** A `nav.open` push from Swift or Windows, when it names a Settings destination. */
export function settingsRouteFromNav(route: { screen: string; section?: string | null; anchor?: string | null }): ResolvedSettingsRoute | null {
  if (route.screen === "vocabulary" || route.screen === "ai-apps") return resolveSettingsRoute(route.screen, route.anchor);
  if (route.screen === "settings") return resolveSettingsRoute(route.section ?? "general", route.anchor);
  return null;
}

/** The sidebar row a view belongs to (subviews highlight Dictation). */
export function sidebarPageFor(page: SettingsPage | SettingsView): SettingsView {
  const r = resolveSettingsRoute(page);
  const meta = SETTINGS_PAGES.find((p) => p.id === r.page);
  return meta?.parent ?? r.page;
}

export const settingsPageMeta = (page: SettingsPage | SettingsView): SettingsPageMeta =>
  SETTINGS_PAGES.find((p) => p.id === resolveSettingsRoute(page).page) ?? SETTINGS_PAGES[0]!;

/** The sidebar rows, in order. */
export const settingsSidebarPages = (): SettingsPageMeta[] =>
  SETTINGS_SIDEBAR.map((id) => SETTINGS_PAGES.find((p) => p.id === id)!).filter((p) => !p.hidden);

// ── search ─────────────────────────────────────────────────────────────────

/** A section inside a page, so "Search settings…" can land on it. */
export interface SettingsSectionEntry {
  page: SettingsView;
  label: string;
  /** The element id to reveal. */
  anchor?: string;
  keywords?: string;
  /** Lives in the page's collapsed Advanced section. */
  advanced?: boolean;
  /** The page only draws it on the Mac (Meetings.tsx hides it on Windows). */
  macOnly?: boolean;
}

/** Lowercase without accents, so "configuracoes" finds "Configurações". */
const fold = (text: string) => text.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();

/** "Input & Language" → "input-language" ("Gravação" → "gravacao"). SettingsSection ids use it, so anchors stay in sync. */
export const sectionSlug = (title: string) =>
  fold(title).replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

const sec = (page: SettingsView, label: string, keywords = "", anchor = `sec-${sectionSlug(label)}`): SettingsSectionEntry => ({
  page, label, anchor, keywords,
});
const adv = (page: SettingsView, label: string, keywords = "", anchor = `sec-${sectionSlug(label)}`): SettingsSectionEntry => ({
  ...sec(page, label, keywords, anchor), advanced: true,
});

// Anchors are spelled out: section ids are the English slugs the pages set
// explicitly, so translating a label never moves a deep link.
export const SETTINGS_SECTIONS: SettingsSectionEntry[] = [
  // Dictation
  sec("dictation", "Tecla de ativação", "atalho fn segurar alternar mãos livres hotkey mouse botão lateral extra outra tecla", "sec-trigger-key"),
  sec("dictation", "Microfone", "mic entrada dispositivo testar", "sec-microphone"),
  sec("dictation", "Idiomas", "idioma língua inglês português detectar automaticamente trocar próximo ditado", "sec-languages"),
  sec("dictation", "Modelo de fala", "modelo parakeet baixar download", "sec-speech-model"),
  { ...sec("dictation", "Estilo de escrita", "literal limpo polido tom limpeza", "sec-writing-style"), macOnly: true },
  sec("dictation", "Vocabulário", "palavras dicionário grafia nomes aprendidas termos", "sec-vocabulary"),
  sec("dictation", "Atalho de memo", "memo nota de voz ctrl control combinação", "sec-memos"),
  sec("dictation", "Apertar Enter automaticamente", "enter enviar mandar automático", "sec-auto-press-enter"),
  adv("dictation", "Teclas de ativação extras", "teclas alternativas atalho mãos livres barra de espaço toque duplo travar", "sec-trigger-options"),
  adv("dictation", "Entrega", "colar área de transferência digitação direta tecla a tecla copiar", "sec-delivery"),
  adv("dictation", "Áudio", "abaixar som do sistema volume", "sec-audio"),
  adv("dictation", "Prévia ao vivo dos memos", "memo texto ao vivo streaming", "sec-memo-preview"),
  adv("dictation", "Limpeza do texto", "pontuação vícios de linguagem recomeços números marcadores", "sec-text-cleanup"),
  adv("dictation", "Reescrever com a voz", "reescrever selecionado seleção mais curto comando", "sec-writing-style-per-app"),
  { ...adv("dictation", "Despedida do e-mail", "email rodapé assinatura despedida nome", "sec-email-footer"), macOnly: true },
  adv("dictation", "Links inteligentes", "links inteligentes url frase-gatilho", "smart-links"),
  adv("dictation", "Memória de personalização", "personalização aprendidas memória correção redefinir", "personalization"),
  // Speech models and Vocabulary (subviews)
  sec("speech-models", "Idiomas e modelos", "idioma língua recomendado melhor opção", "sec-your-setup"),
  sec("speech-models", "Modelos de ditado", "baixar download parakeet nemotron qwen", "sec-dictation-models"),
  sec("speech-models", "Modelos de reunião", "transcrição de reunião baixar download", "sec-meeting-models"),
  sec("vocabulary", "Termos aprendidos", "personalização dicionário aprendidas desativar restaurar", "learned-terms"),
  // Meetings
  sec("meetings", "Gravar reuniões", "ativar gravação de reunião detectar", "sec-record-meetings"),
  sec("meetings", "Transcrever reuniões ao vivo", "soniox nuvem transcrição ao vivo custo quem falou", "sec-meetings-live"),
  sec("meetings", "Início", "começar automaticamente perguntar aviso agenda parar automaticamente", "sec-meeting-start"),
  sec("meetings", "Agenda", "agenda calendário google icloud exchange conectar", "sec-calendar"),
  sec("meetings", "Modelo de ata padrão", "modelo ata gerenciar template", "sec-note-template"),
  sec("meetings", "Depois da reunião", "abrir ata quando pronta ata flutuante", "sec-after-a-meeting"),
  adv("meetings", "Durante a gravação", "pausar mídia microfone fixo ata flutuante reunião começa parada automática inteligente", "sec-while-recording"),
  adv("meetings", "Resumos", "resumo detalhe ia ata", "sec-summaries"),
  adv("meetings", "Pessoas", "seus e-mails participantes fotos perfil gravatar", "sec-people"),
  adv("meetings", "Modelos de pergunta", "perguntar receitas modelos", "sec-ask-templates"),
  adv("meetings", "Identificação de voz e participantes", "identificação de voz quem fala cadastrar vozes aprendidas impressões de voz", "sec-voice-id-speaker-learning"),
  adv("meetings", "Webhooks após a reunião", "webhook url segredo envios", "sec-post-meeting-webhooks"),
  { ...adv("meetings", "Backup no Apple Notes", "apple notes sincronizar backup", "sec-apple-notes-backup"), macOnly: true },
  { ...adv("meetings", "Sincronização com o iPhone (offline)", "iphone sincronizar parear offline local", "sec-iphone-sync-offline"), macOnly: true },
  // Indicator
  sec("live", "Serviços e chaves", "soniox elevenlabs chave api custo preço nuvem conta créditos", "sec-live-services"),
  sec("live", "Legendas ao vivo", "legendas tradução traduzir soniox barra rascunho tamanho da letra", "sec-captions"),
  sec("live", "Interpretação simultânea", "interpretação intérprete falar voz vb-cable microfone virtual tecla segurar idioma", "sec-interpret"),

  { ...sec("indicators", "Mostrar as palavras enquanto você fala", "prévia ao vivo palavras indicador", "sec-live-preview"), macOnly: true },
  sec("indicators", "Tela", "tela monitor fixar seguir ativa externa vários monitores display", "sec-display"),
  // AI
  sec("ai", "Motor ativo", "ata perguntar reuniões motor quem processa modo automático testar conexão", "sec-notes-ask-engine"),
  sec("ai", "Limpar ditados com IA", "limpeza ia ditado", "sec-ai-cleanup"),
  sec("ai", "Conectar uma IA", "assinatura cli ia local ollama lm studio chave de api byok", "sec-connect-an-engine"),
  sec("ai", "Conectar apps de IA", "mcp model context protocol claude chatgpt cursor conectar apps", "sec-ai-apps"),
  adv("ai", "Opções das CLIs por assinatura", "cli preferida modo automático claude codex gemini", "sec-cli-options"),
  adv("ai", "URL base personalizada", "personalizada compatível openai url base endpoint", "sec-custom-base-url"),
  sec("commands", "Modo de comando", "comandos de voz agente bot destino padrão respostas", "sec-command-mode"),
  sec("commands", "Webhooks de comandos", "webhook grokbot openclaw hermes conectar", "sec-command-webhooks"),
  sec("commands", "Pasta de trabalho, regras e teste", "regras de pasta pasta de trabalho teste comando", "sec-advanced"),
  // Privacy
  sec("privacy", "Modo 100% local", "local offline nuvem privacidade sem internet sigilo baixar modelos instalação", "sec-local-only"),
  sec("privacy", "Tempo de histórico", "retenção apagar dias armazenamento histórico gravações sem item soltas limpar espaço", "sec-your-data"),
  sec("privacy", "Guardar gravações de áudio", "salvar áudio gravações reuniões memos ditados", "sec-keep-audio"),
  sec("privacy", "Apagar dados locais", "apagar excluir acervo espaço de trabalho perigo", "sec-danger-zone"),
  adv("privacy", "Pastas do acervo", "acervo espaço de trabalho arquivo pasta explorador de arquivos", "sec-workspace-folders"),
  adv("privacy", "Captura de contexto", "contexto apps ignorados contexto da tela", "sec-context-capture"),
  adv("privacy", "API HTTP local", "api token porta curl", "sec-local-http-api"),
  // General
  sec("general", "Aparência", "tema claro escuro sistema cores modo noturno", "sec-appearance"),
  sec("general", "Atualizações", "versão nova atualizar update baixar procurar", "sec-updates"),
  sec("general", "Atalhos de teclado", "atalhos teclas teclado ctrl k lista", "sec-app-shortcuts"),
  sec("general", "Verificar minha configuração", "microfone teste colar teste mic", "sec-check-my-setup"),
  sec("general", "Backup e importação", "backup exportar importar granola otter", "sec-backup-import"),
  adv("general", "Volume dos sons", "sons volume toque", "sec-sound-volume"),
  adv("general", "Atalhos da barra lateral", "barra lateral atalhos início ditados reuniões memos", "sec-sidebar"),
  adv("general", "Guia de boas-vindas", "boas-vindas guia configuração inicial rever", "sec-welcome-guide"),
  adv("general", "Relatório de diagnóstico", "diagnóstico registros logs relatório exportar", "sec-diagnostic-report"),
  adv("general", "Experimentos", "experimentos beta recursos em teste indicadores extras vidro transparente pílula digitar ao vivo etiquetas de reunião parada automática inteligente labs", "sec-labs"),
];

export interface SettingsSearchHit extends SettingsSectionEntry {
  /** The page it lives on ("Dictation", or "Dictation › Speech models" for a subview). */
  pageLabel: string;
}

export interface SettingsSearchResult {
  /** Sidebar pages whose name, line or keywords match. */
  pages: SettingsPageMeta[];
  /** Sections inside pages (including Advanced ones) that match, for jumping straight there. */
  sections: SettingsSearchHit[];
}

const words = (q: string) => fold(q).split(/\s+/).filter(Boolean);
const haystack = (...parts: (string | undefined)[]) => fold(parts.filter(Boolean).join(" "));
const matchesAll = (text: string, terms: string[]) => terms.every((t) => text.includes(t));

const pageLabelFor = (page: SettingsView) => {
  const meta = SETTINGS_PAGES.find((p) => p.id === page)!;
  return meta.parent ? `${SETTINGS_PAGES.find((p) => p.id === meta.parent)!.label} › ${meta.label}` : meta.label;
};

/** "Buscar nas configurações…": every term must appear in a page's (or section's) name, line or keywords. */
export function searchSettings(query: string): SettingsSearchResult {
  const terms = words(query);
  const visible = settingsSidebarPages();
  if (terms.length === 0) return { pages: visible, sections: [] };
  const pages = visible.filter((p) => matchesAll(haystack(p.label, p.title, p.sub, p.keywords), terms));
  const byName = (label: string) => (matchesAll(haystack(label), terms) ? 0 : 1);
  const win = isWindowsPlatform();
  const sections = SETTINGS_SECTIONS
    .filter((s) => !(win && s.macOnly) && matchesAll(haystack(s.label, s.keywords), terms))
    // Sections named by the query first, then main-page matches before Advanced
    // ones (labelled as such).
    .sort((a, b) => byName(a.label) - byName(b.label) || Number(Boolean(a.advanced)) - Number(Boolean(b.advanced)))
    .map((s) => ({ ...s, pageLabel: pageLabelFor(s.page) }))
    .slice(0, 10);
  return { pages, sections };
}

/** First match for Enter in the search field: a page named by the query, else a
 *  section named by it (opening Advanced if that's where it lives), else the best
 *  keyword match. "telemetry" opens Privacy › Telemetry, not just Privacy. */
export function firstSettingsMatch(query: string): { page: SettingsView; anchor: string | null } | null {
  const terms = words(query);
  const r = searchSettings(query);
  const named = (...text: (string | undefined)[]) => matchesAll(haystack(...text), terms);
  const page = r.pages.find((p) => named(p.label, p.title));
  if (page) return { page: page.id as SettingsView, anchor: null };
  const section = r.sections.find((s) => named(s.label));
  if (section) return { page: section.page, anchor: section.anchor ?? null };
  if (r.pages[0]) return { page: r.pages[0].id as SettingsView, anchor: null };
  if (r.sections[0]) return { page: r.sections[0].page, anchor: r.sections[0].anchor ?? null };
  return null;
}

/** True when a key press should focus "Search settings…": "/" outside any text field or menu. */
export function isSlashShortcut(e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey">, target: EventTarget | null): boolean {
  if (e.key !== "/" || e.metaKey || e.ctrlKey || e.altKey) return false;
  const el = target as HTMLElement | null;
  if (!el || typeof el.closest !== "function") return true;
  if (el.isContentEditable) return false;
  return !el.closest("input, textarea, select, [contenteditable=''], [contenteditable='true'], [role='textbox'], [role='combobox'], [role='menu'], [role='dialog']");
}

// ── reveal ─────────────────────────────────────────────────────────────────

function findScrollContainer(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p && p !== document.body && p !== document.documentElement; p = p.parentElement) {
    const overflowY = getComputedStyle(p).overflowY;
    if ((overflowY === "auto" || overflowY === "scroll" || overflowY === "overlay") && typeof p.scrollTo === "function") {
      return p;
    }
  }
  return null;
}

/** Scroll to an element by id, first opening every collapsed `<details>` around it
 *  (Advanced sections, disclosures). Returns false while it isn't rendered yet. */
export function revealAnchor(id: string, { behavior = "smooth" }: { behavior?: ScrollBehavior } = {}): boolean {
  if (typeof document === "undefined") return false;
  const el = document.getElementById(id);
  if (!el) return false;
  for (let p: HTMLElement | null = el; p; p = p.parentElement) {
    if (p.tagName === "DETAILS" && !(p as HTMLDetailsElement).open) (p as HTMLDetailsElement).open = true;
  }
  const scroller = findScrollContainer(el);
  if (scroller) {
    const marginTop = parseFloat(getComputedStyle(el).scrollMarginTop) || 0;
    const top = scroller.scrollTop + (el.getBoundingClientRect().top - scroller.getBoundingClientRect().top) - marginTop;
    scroller.scrollTo({ top: Math.max(0, top), behavior });
  } else {
    el.scrollIntoView?.({ behavior, block: "start" });
  }
  return true;
}
