// Mock bridge for the Vite dev server and the design canvas.
//
// Only `call()` in bridge.ts loads this, through a dynamic import behind
// `import.meta.env.DEV`, so none of it (sample people, emails, meetings)
// ships in the production bundle (Windows/assets/webui/index.html).

import { getProjectMeetings, mergeTagLists, topicTags } from "./organization";
import type {
  AIBYOKProvider,
  AIEngineResolution,
  AIStatus,
  AITestResult,
  AIUpdate,
  AppleNotesMeetingSyncResult,
  AppleNotesStatus,
  LocalSyncStatus,
  AskAnswer,
  AskRecipe,
  CalendarState,
  CompanyLinkUndo,
  CompanyMemberSummary,
  DictionaryEntry,
  DisplayOption,
  EntityRuleUndo,
  FullSettings,
  HomeSnapshot,
  ImportSource,
  InsightsSnapshot,
  MCPCheck,
  MCPClientInfo,
  MCPStatus,
  MeetingDetail,
  MeetingTemplateDTO,
  MeetingsToday,
  ModelsSnapshot,
  MovedMeetingUndo,
  OnboardingSnapshot,
  PersonSummary,
  PersonalizationStatus,
  MemoryStatus,
  PreviousRuleSnapshot,
  PrivacyExcludedApps,
  ProjectTemplateSummary,
  CompanySummary,
  FilingRuleDTO,
  QuickSettings,
  SmartLinkDTO,
  Suggestion,
  VaultInfo,
  VoiceProfileStatus,
  WebhookDeliveryDTO,
  AudioSource,
  ClientLaunchResult,
  CommandPairingPayload,
  CommandPairingStartResult,
  CommandTarget,
  CommandWebhookDTO,
  CommandWebhookPreset,
  CommandWebhookTestResult,
  CaptionsEngine,
  SaveCommandWebhookParams,
  SidebarOrder,
  SidebarSection,
  SidebarSortMode,
} from "./bridge";
import { buildAgentSetupInstructions, resolveCommandTarget, validateWebhookUrl, webhookEndpointOrigin } from "./commands";
import { applySidebarOrderUpdate, DEFAULT_SIDEBAR_ORDER, normalizeSidebarOrder, sortSidebarItems } from "./sidebarOrder";
import { isWindowsPlatform } from "./platform";

/** `?soniox` starts with a Soniox key saved (subtitles, interpretation and live meetings). */
const mockHasSoniox = new URLSearchParams(location.search).has("soniox");
/** `?captionModels` starts with the subtitles' own models here. */
const mockHasCaptionModels = new URLSearchParams(location.search).has("captionModels");
/** `?local` starts in the 100% local mode. */
/** `?aiGpu=none|modest`: a computer without a graphics card, or with a small one. */
const mockGraphics = ((v): "strong" | "modest" | "none" => (v === "none" || v === "modest" ? v : "strong"))(new URLSearchParams(location.search).get("aiGpu"));
const mockStartsLocal = new URLSearchParams(location.search).has("local");
const mockCaptions = {
  running: false,
  blocked: mockStartsLocal,
  hasKey: mockHasSoniox,
  keyHint: mockHasSoniox ? "abcd…wxyz" : null,
  error: null as string | null,
  paused: false,
  device: null as string | null,
  textSize: 18,
  draft: true,
  meetingsLive: true,
  secondHearing: true,
  /** What was picked; `captionsSnapshot` says which one it is. */
  preferLocal: false,
  draftModels: { installed: mockHasCaptionModels, megabytes: 1494, progress: null as number | null, error: null as string | null },
};

function captionsSnapshot() {
  const { preferLocal, ...rest } = mockCaptions;
  const engine: CaptionsEngine = preferLocal || rest.blocked || !rest.hasKey ? "local" : "soniox";
  return { ...rest, engine };
}

/** Like the app: every change to the subtitles is pushed, so other surfaces (top bar, Ctrl+K)
 *  follow what Configurações did. */
function pushCaptions() {
  // Interpretation hears through the same Soniox key.
  mockInterpret.hasSonioxKey = mockCaptions.hasKey;
  const snap = captionsSnapshot();
  queueMicrotask(() => window.__resonantPush?.("captions.changed", snap));
  return snap;
}

/** Like the app: the 100% local mode stops what uses the cloud, and every screen hears about it. */
function setMockLocalOnly(on: boolean) {
  mockFullSettings.localOnlyMode = on;
  mockCaptions.blocked = on;
  if (on) mockCaptions.running = false;
  mockInterpret.blocked = on;
  pushCaptions();
  queueMicrotask(() => window.__resonantPush?.("meeting.changed", null));
}

/** Like the app: Soniox hears the meeting when there is a key and live meetings are on. */
function mockTranscriber(): "soniox" | "local" {
  return !mockCaptions.blocked && mockCaptions.hasKey && mockCaptions.meetingsLive ? "soniox" : "local";
}

const MOCK_LANGS = ["en", "es", "fr", "de", "it", "pt", "ja", "zh", "ko"];
const MOCK_LANG_NAMES: Record<string, string> = { en: "inglês", es: "espanhol", fr: "francês", de: "alemão", it: "italiano", pt: "português", ja: "japonês", zh: "chinês", ko: "coreano" };
const mockInterpret = {
  blocked: mockStartsLocal,
  enabled: false,
  talkKey: "rcontrol",
  talkKeyLabel: "Ctrl direito",
  talkKeyNote: "Só conta segurada sozinha: atalhos como Ctrl C não começam a falar." as string | null,
  talkKeys: [
    { name: "rcontrol", label: "Ctrl direito" },
    { name: "lcontrol", label: "Ctrl esquerdo" },
    { name: "rshift", label: "Shift direito" },
    { name: "capslock", label: "Caps Lock" },
    { name: "f13", label: "F13" },
  ],
  clashesWithDictation: false,
  from: "pt",
  to: "room",
  target: "en",
  targetName: "inglês",
  roomLang: null as string | null,
  languages: MOCK_LANGS.map((code) => ({ code, name: MOCK_LANG_NAMES[code]! })),
  hasSonioxKey: mockHasSoniox,
  eleven: {
    hasKey: false,
    keyHint: null as string | null,
    voices: [] as { id: string; name: string; tags: string; language: string }[],
    loaded: false,
    error: null as string | null,
  },
  voices: [
    { lang: "en", name: "inglês", chosen: "system", windows: true, local: true },
    { lang: "es", name: "espanhol", chosen: "system", windows: false, local: true },
  ],
  cable: { ready: false, output: false, isDefaultSpeaker: false, installing: null as string | null, error: null as string | null },
  last: null as { said: string; heard: string; to: string; voice: string } | null,
  problem: null as string | null,
};
const MOCK_ELEVEN_VOICES = [
  { id: "eleven:mock1", name: "Minha voz", tags: "ElevenLabs · clone", language: "en" },
  { id: "eleven:mock2", name: "George", tags: "ElevenLabs · british", language: "en" },
];

const today = (h: number, m: number) => {
  const d = new Date();
  d.setHours(h, m, 0, 0);
  return d.toISOString();
};
const yesterday = (h: number, m: number) => {
  const d = new Date();
  d.setDate(d.getDate() - 1);
  d.setHours(h, m, 0, 0);
  return d.toISOString();
};

const dictating = new URLSearchParams(location.search).has("dictating");

// The preview's story (Entrelinhas, pt-BR): Rafael, at Vela in São Paulo, dictates in Portuguese
// and meets clients in English (Nordfrete, Hamburg) and Spanish (Andes Cargo, Santiago), with
// subtitles and interpretation. Every name, company and domain here is made up.
export const MOCK_SNAPSHOT: HomeSnapshot = {
  firstName: "Rafael",
  wordsToday: 1840,
  counts: { dictation: 214, meeting: 31, memo: 12, command: 2 },
  isRecording: dictating,
  recordingStartedAt: dictating ? new Date(Date.now() - 4200).toISOString() : null,
  activeMicName: dictating ? "Microfone (Realtek(R) Audio)" : null,
  activeAudioSource: dictating ? "dictation" : null,
  items: [
    { id: "1", kind: "dictation", title: "", text: "Bora subir a versão 2.4 hoje à tarde, depois que o teste da colagem passar.", date: today(14, 32), appName: "Slack", bundleId: "com.tinyspeck.slackmacgap", url: null, durationSeconds: 9, wordCount: 16 },
    { id: "2", kind: "meeting", title: "Nordfrete — piloto de rastreamento", text: "O atraso maior está na integração com o TMS.", notesPreview: "O atraso maior está na integração com o TMS; o Nik libera o sandbox até quinta.", hasNotes: true, hasTranscript: true, date: today(13, 58), appName: "Google Meet", bundleId: null, url: null, durationSeconds: 2460, wordCount: 5210, people: [{ name: "Nik Weber", email: "nik@nordfrete.de" }, { name: "Lena Ortiz", email: "lena@nordfrete.de" }, { name: "Rafael Moura", email: "rafael@vela.com.br" }] },
    { id: "3", kind: "dictation", title: "", text: "Tô uns dez minutos atrasado, podem começar sem mim que eu leio a ata depois.", date: today(13, 2), appName: "WhatsApp", bundleId: "net.whatsapp.WhatsApp", url: null, durationSeconds: 5, wordCount: 15 },
    { id: "4", kind: "dictation", title: "", text: "Oi Carla, segue o relatório do trimestre com os números de novembro.", date: today(12, 40), appName: "Outlook", bundleId: "com.microsoft.Outlook", url: null, durationSeconds: 8, wordCount: 12 },
    { id: "5", kind: "dictation", title: "", text: "A integração com o TMS da Nordfrete precisa de um ambiente de testes separado.", date: today(12, 10), appName: "Google Chrome", bundleId: "com.google.Chrome", url: "https://www.notion.so/vela/piloto-nordfrete", durationSeconds: 6, wordCount: 14 },
    { id: "6", kind: "dictation", title: "", text: "Consegue me mandar o contrato assinado quando puder?", date: today(11, 52), appName: "Microsoft Teams", bundleId: "com.microsoft.teams2", url: null, durationSeconds: 4, wordCount: 8 },
    { id: "7", kind: "memo", title: "Legenda com o nome de quem fala", text: "Nota de voz sobre as legendas.", date: today(11, 47), appName: null, bundleId: null, url: null, durationSeconds: 134, wordCount: 310 },
    { id: "8", kind: "dictation", title: "", text: "Chego na sexta, o jantar de sábado tá confirmado.", date: today(10, 15), appName: "Telegram", bundleId: "ru.keepcoder.Telegram", url: null, durationSeconds: 3, wordCount: 9 },
    { id: "9", kind: "meeting", title: "Seixas Capital — atualização do trimestre", text: "", notesPreview: null, hasNotes: false, hasTranscript: true, date: today(9, 0), appName: "Zoom", bundleId: null, url: null, durationSeconds: 1800, wordCount: 4100, people: [{ name: "Carla Mendes", email: "carla@seixas-capital.com" }, { name: "Bruna Costa", email: "bruna@vela.com.br" }, { name: "Rafael Moura", email: "rafael@vela.com.br" }] },
    { id: "10", kind: "meeting", title: "Andes Cargo — proposta comercial", text: "", notesPreview: "A Sofía quer o piloto em março; o preço por veículo foi aprovado, falta o jurídico.", hasNotes: true, hasTranscript: true, date: yesterday(16, 0), appName: "Teams", bundleId: null, url: null, durationSeconds: 1800, wordCount: 3900, people: [{ name: "Sofía Herrera", email: "sofia@andes-cargo.cl" }, { name: "Matías Rojas", email: "matias@andes-cargo.cl" }, { name: "Bruna Costa", email: "bruna@vela.com.br" }, { name: "Diego Alves", email: "diego@vela.com.br" }, { name: "Rafael Moura", email: "rafael@vela.com.br" }] },
    { id: "11", kind: "dictation", title: "", text: "Troca o título da ata pelo nome do cliente e deixa a data no fim.", date: yesterday(11, 20), appName: "Claude", bundleId: "com.anthropic.claudefordesktop", url: null, durationSeconds: 7, wordCount: 14 },
    { id: "12", kind: "dictation", title: "", text: "Obrigado pela apresentação, Sofía. Coloco o Diego na conversa.", date: yesterday(10, 5), appName: "Outlook", bundleId: "com.microsoft.Outlook", url: null, durationSeconds: 3, wordCount: 10 },
    { id: "c1", kind: "command", title: "", text: "Abre um PR com as mudanças da tela de reuniões e resume as correções visuais.", date: today(13, 45), appName: "Claude Code", bundleId: "claude-code", url: null, folderPath: "~/Code/entrelinhas", durationSeconds: 8, wordCount: 15 },
    { id: "c2", kind: "command", title: "", text: "Vê as issues abertas atribuídas a mim e resume o que está travando a versão.", date: yesterday(17, 15), appName: "OpenClaw", bundleId: "openclaw", url: null, folderPath: "~/Code/ops-agent", durationSeconds: 6, wordCount: 14, replyText: "2 bloqueios: ENG-412 (renovar o certificado de assinatura do Windows) e ENG-418 (foco da tecla de atalho com Ctrl+Shift).", commandSteps: ["Consultando o Linear…", "Conferindo o marco da versão…"] },
  ],
};

const minutesFromNow = (m: number) => new Date(Date.now() + m * 60_000).toISOString();

const mockLive = { paused: false, micUid: null as string | null, recordingOverride: false, continuingId: null as string | null };
/** Notes written during the mock recording (none yet: the sample notes show). */
let mockLiveNotes: string | null = null;
const mockMics = [{ uid: "builtin", name: "Microfone (Realtek(R) Audio)" }, { uid: "headset", name: "Headset (Jabra Evolve2 65)" }, { uid: "shure", name: "Shure MV7+" }];
const mockDisplays: DisplayOption[] = [
  { id: 1, name: "Tela do notebook", isPrimary: true },
  { id: 2, name: "Dell P2723QE", isPrimary: false },
];

function mockMeetings(): MeetingsToday {
  const q = new URLSearchParams(location.search);
  const live = mockLive.recordingOverride ? "recording" : q.get("live");
  const activeMicUid = mockLive.micUid ?? "builtin";
  const micName = mockMics.find((m) => m.uid === activeMicUid)?.name ?? "Microfone (Realtek(R) Audio)";
  return {
    calendarAccess: true,
    live: (() => {
      const resolvedAI = mockResolve("meetings");
      const continuingItem = mockLive.continuingId
        ? MOCK_SNAPSHOT.items.find((i) => i.id === mockLive.continuingId)
        : undefined;
      const raw = live === "recording"
        ? { phase: "recording" as const, title: continuingItem?.title ?? "Nordfrete — piloto de rastreamento", appName: continuingItem?.appName ?? "Google Meet", startedAt: minutesFromNow(-12.1),
            status: mockLive.paused ? "Pausada" : "Gravando", micName, systemAudio: true, audioHealth: null,
            liveTranscriber: mockTranscriber(),
            paused: mockLive.paused, activeSeconds: 726, clockStartedAt: minutesFromNow(-12.1), mics: mockMics, micUid: mockLive.micUid, activeMicUid,
            meetingId: mockLive.continuingId ?? "2", eventId: continuingItem ? null : "e2",
            notes: mockLiveNotes ?? continuingItem?.notesPreview ?? "- O atraso maior é a integração com o TMS\n- Pedir o acesso ao sandbox" }
        : live === "processing"
          ? { phase: "processing" as const, meetingId: "2", title: "Nordfrete — piloto de rastreamento", appName: "Google Meet", startedAt: null, status: "Escrevendo a ata",
              processing: [{ title: "Terminando a transcrição", state: "complete" as const }, { title: "Identificando quem falou", state: "active" as const }, { title: "Resumo e tarefas", state: "pending" as const }] }
          : live === "detecting"
            ? { phase: "detecting" as const, title: "Nordfrete — piloto de rastreamento", appName: "Google Meet", startedAt: null, canStartRoomMode: true, detectUrl: "https://meet.google.com/abc-defg-hij" }
            : live === "saved"
              ? (() => {
                  const folder = mockOrg.folders.find((f) => f.itemIDs.includes("2"));
                  return {
                    phase: "saved" as const,
                    title: "Nordfrete — piloto de rastreamento",
                    appName: "Google Meet",
                    startedAt: null,
                    savedMeetingId: "2",
                    savedFolderId: folder?.id ?? null,
                    savedFolderName: folder?.name ?? null,
                    savedFiledReason: mockOrg.filedReason["2"] ?? null,
                    savedFilingDismissed: mockOrg.dismissedFiling.has("2"),
                    savedFolders: mockOrg.folders.map((f) => ({ id: f.id, name: f.name, count: f.itemIDs.length, builtIn: false, origin: f.origin })),
                    savedSuggestions: folder
                      ? []
                      : [{ kind: "newFolder" as const, folderID: null, name: "Nordfrete", reason: "Há pessoas de nordfrete.de nesta reunião" }],
                    savedCompanyId: "co_dom_nordfrete.de",
                    savedCompanyName: "Nordfrete",
                    savedCompanyDomain: "nordfrete.de",
                    savedRuleCompanyHasOffer: !mockOrg.rules.some((r) => r.kind === "company" && r.value === "co_dom_nordfrete.de") && !mockOrg.dismissedRuleOffers.has("co_dom_nordfrete.de"),
                  };
                })()
              : null;
      return raw ? { ...raw, aiEngineId: resolvedAI.engineId, aiEngineLabel: resolvedAI.label } : null;
    })(),
    events: [
      { id: "e1", title: "Seixas Capital — atualização do trimestre", start: minutesFromNow(-300), end: minutesFromNow(-270), url: "https://zoom.us/j/123", attendees: 6 },
      { id: "e2", title: "Nordfrete — piloto de rastreamento", start: minutesFromNow(live || q.get("meeting") === "now" ? -12 : 6), end: minutesFromNow(live || q.get("meeting") === "now" ? 18 : 36), url: "https://meet.google.com/abc-defg-hij", attendees: 4 },
      { id: "e3", title: "Andes Cargo — revisão do contrato", start: minutesFromNow(95), end: minutesFromNow(125), url: "https://teams.microsoft.com/l/meetup-join/1", attendees: 3 },
      { id: "e4", title: "Café com a Bruna", start: minutesFromNow(180), end: minutesFromNow(210), url: null, attendees: 1 },
    ],
  };
}

// ── mock organization (mirrors WebUIBridge.organize; Swift is the source of truth) ──
const q = new URLSearchParams(location.search);
const PROJECT_TEMPLATES: ProjectTemplateSummary[] = [
  { id: "sales_calls", name: "Prospecção", hint: "Conversas com clientes em potencial e empresas novas", suggestedKeywords: ["demo", "preço", "piloto", "proposta", "vendas", "discovery"] },
  { id: "customers", name: "Clientes", hint: "Implantação, acompanhamento e renovações", suggestedKeywords: ["implantação", "onboarding", "renovação", "suporte", "cliente"] },
  { id: "hiring", name: "Contratação", hint: "Entrevistas e conversas sobre candidatos", suggestedKeywords: ["entrevista", "candidato", "debrief", "triagem", "vaga"] },
  { id: "one_on_ones", name: "Reuniões 1:1", hint: "Conversas 1:1 recorrentes", suggestedKeywords: ["1:1", "1-1", "one on one", "check-in"] },
  { id: "engineering", name: "Produto e engenharia", hint: "Revisões de design, arquitetura e sprints", suggestedKeywords: ["daily", "sprint", "arquitetura", "revisão de design", "retro"] },
  { id: "leadership", name: "Equipe e estratégia", hint: "Planejamento, OKRs e alinhamentos da liderança", suggestedKeywords: ["roadmap", "estratégia", "okr", "all hands", "liderança"] },
];
const mockDeletedIds = new Set<string>();
const mockOrg: {
  folders: { id: string; name: string; itemIDs: string[]; origin: string }[];
  tags: Record<string, string[]>;
  rules: FilingRuleDTO[];
  companyLinks: Record<string, { domains: string[]; members: string[]; excluded: string[]; hidden?: boolean; explicit?: boolean }>;
  selfEmails: string[];
  hiddenPeople: string[];
  dismissedFiling: Set<string>;
  dismissedRuleOffers: Set<string>;
  dismissedPersonLinks: Set<string>;
  filedReason: Record<string, string>;
  sidebarCollapsedSections: string[];
  sidebarHiddenShortcuts: string[];
} = q.has("organized")
  ? {
      folders: [
        { id: "customers", name: "Clientes", itemIDs: ["10"], origin: "template" },
        { id: "f-nord", name: "Nordfrete", itemIDs: ["2"], origin: "user" },
      ],
      tags: { "2": ["piloto"], "9": ["investidores", "trimestre"], "7": ["legendas"] },
      rules: [],
      companyLinks: {},
      selfEmails: ["rafael@vela.com.br"],
      hiddenPeople: [],
      dismissedFiling: new Set(),
      dismissedRuleOffers: new Set(),
      dismissedPersonLinks: new Set(),
      filedReason: {},
      sidebarCollapsedSections: [],
      sidebarHiddenShortcuts: [],
    }
  : {
      folders: [],
      tags: {},
      rules: [],
      companyLinks: {},
      selfEmails: ["rafael@vela.com.br"],
      hiddenPeople: [],
      dismissedFiling: new Set(),
      dismissedRuleOffers: new Set(),
      dismissedPersonLinks: new Set(),
      filedReason: {},
      sidebarCollapsedSections: [],
      sidebarHiddenShortcuts: [],
    };
let mockCompanyGraphRevision = 0;
let mockRuleSeq = 0;
let looseCleared = false;
let mockSidebarOrder: SidebarOrder = normalizeSidebarOrder(DEFAULT_SIDEBAR_ORDER);
const PERSONAL = new Set(["gmail.com", "googlemail.com", "outlook.com", "hotmail.com", "live.com", "icloud.com", "me.com", "proton.me", "protonmail.com", "yahoo.com", "hey.com", "fastmail.com", "uol.com.br", "bol.com.br", "terra.com.br", "hotmail.com.br", "outlook.com.br", "yahoo.com.br"]);
const domainOf = (e: string | null) => (e && e.includes("@") ? e.split("@")[1].toLowerCase() : null);
const companyNameForDomain = (d: string) => d.split(".").slice(-2, -1)[0].replace(/(^|-)(\w)/g, (_m, sep, c) => (sep ? " " : "") + c.toUpperCase());
const mockAutoFiled = new Set<string>();
function resolveMockPersonState(email: string): {
  emailDom: string | null;
  isGeneric: boolean;
  priorExplicitId: string | null;
  priorDomOwnerId: string | null;
  wasExcluded: boolean;
  effectivePriorId: string | null;
} {
  const norm = email.trim().toLowerCase();
  const emailDom = domainOf(norm);
  const isGeneric = !emailDom || PERSONAL.has(emailDom);
  const priorExplicitEntry = norm
    ? Object.entries(mockOrg.companyLinks).find(([, rec]) => rec.members.includes(norm))
    : undefined;
  const priorExplicitId = priorExplicitEntry?.[0] ?? null;
  const priorDomOwnerEntry = emailDom
    ? Object.entries(mockOrg.companyLinks).find(([, rec]) => rec.domains.includes(emailDom))
    : undefined;
  const priorDomOwnerId = priorDomOwnerEntry?.[0] ?? null;
  const wasExcluded = Boolean(norm && priorDomOwnerEntry?.[1].excluded.includes(norm));
  let effectivePriorId: string | null;
  if (priorExplicitEntry) {
    effectivePriorId = priorExplicitEntry[1].hidden ? null : priorExplicitEntry[0];
  } else if (wasExcluded) {
    effectivePriorId = null;
  } else if (priorDomOwnerEntry) {
    effectivePriorId = priorDomOwnerEntry[1].hidden ? null : priorDomOwnerEntry[0];
  } else if (!isGeneric && emailDom) {
    effectivePriorId = `co_dom_${emailDom}`;
  } else {
    effectivePriorId = null;
  }
  return { emailDom, isGeneric, priorExplicitId, priorDomOwnerId, wasExcluded, effectivePriorId };
}
function resolveMockCompany(email: string | null, own: Set<string>): { id: string; name: string; domain: string; viaLink: boolean } | null {
  const norm = email?.trim().toLowerCase() ?? "";
  if (norm) {
    if (mockOrg.selfEmails.includes(norm)) return null;
    for (const [cid, rec] of Object.entries(mockOrg.companyLinks)) {
      if (rec.members.includes(norm)) {
        if (rec.hidden) return null;
        const prim = rec.domains[0] ?? "";
        return { id: cid, name: companyNameForDomain(prim || cid.replace(/^co_dom_/, "")), domain: prim, viaLink: !rec.domains.includes(domainOf(norm) ?? "") };
      }
    }
  }
  const d = domainOf(norm);
  if (!d) return null;
  for (const [cid, rec] of Object.entries(mockOrg.companyLinks)) {
    if (rec.domains.includes(d)) {
      if (norm && rec.excluded.includes(norm)) return null;
      if (rec.hidden) return null;
      const prim = rec.domains[0] ?? d;
      return { id: cid, name: companyNameForDomain(prim), domain: prim, viaLink: false };
    }
  }
  if (PERSONAL.has(d) || own.has(d)) return null;
  return { id: `co_dom_${d}`, name: companyNameForDomain(d), domain: d, viaLink: false };
}
function bareMockCompanyKey(key: string): string {
  const lower = key.trim().toLowerCase();
  return lower.startsWith("co_dom_") ? lower.slice("co_dom_".length) : lower;
}

function mockPersonRuleKey(p: { name?: string | null; email?: string | null }): string {
  const email = p.email?.trim().toLowerCase();
  if (email) return email;
  const name = p.name?.trim().toLowerCase();
  return name || "";
}

function mockCompanyRuleKeys(raw: string): Set<string> {
  const keys = new Set<string>();
  const norm = raw.trim().toLowerCase();
  if (!norm) return keys;
  keys.add(norm);
  const bare = bareMockCompanyKey(norm);
  if (bare && (norm.startsWith("co_dom_") || (bare.includes(".") && !norm.startsWith("co_")))) {
    keys.add(bare);
    keys.add(`co_dom_${bare}`);
  }
  const knownKey = findMockCompanyKey(norm);
  if (knownKey) {
    keys.add(knownKey.toLowerCase());
    for (const dom of mockOrg.companyLinks[knownKey]?.domains ?? []) {
      const dl = dom.trim().toLowerCase();
      if (!dl) continue;
      keys.add(dl);
      keys.add(`co_dom_${dl}`);
    }
  }
  return keys;
}

function mockRuleMatchesEntity(r: FilingRuleDTO, kind: FilingRuleDTO["kind"], normValue: string): boolean {
  if (r.kind !== kind) return false;
  if (r.value.toLowerCase() === normValue.toLowerCase()) return true;
  if (kind !== "company") return false;
  const rhs = mockCompanyRuleKeys(normValue);
  for (const key of mockCompanyRuleKeys(r.value)) {
    if (rhs.has(key)) return true;
  }
  return false;
}

function findMockCompanyKey(rawId: string): string | undefined {
  const key = rawId.trim().toLowerCase();
  if (!key) return undefined;
  const keys = Object.keys(mockOrg.companyLinks);
  const exact = keys.find((k) => k.toLowerCase() === key);
  if (exact) return exact;
  const directDom = keys.find((k) => mockOrg.companyLinks[k]!.domains.some((d) => d.toLowerCase() === key));
  if (directDom) return directDom;
  let extracted: string | null = null;
  if (key.startsWith("co_dom_")) {
    const bare = key.slice(7);
    extracted = bare || null;
  } else if (key.includes(".") && !key.startsWith("co_")) {
    extracted = key;
  }
  if (extracted) {
    return (
      keys.find((k) => !mockOrg.companyLinks[k]!.hidden && mockOrg.companyLinks[k]!.domains.includes(extracted!)) ??
      keys.find((k) => mockOrg.companyLinks[k]!.domains.includes(extracted!))
    );
  }
  return undefined;
}

function canonicalMockCompanyId(rawId: string): string {
  const existing = findMockCompanyKey(rawId);
  if (existing) return existing;
  const trimmed = rawId.trim();
  const lower = trimmed.toLowerCase();
  if (!lower) return "";
  if (lower.startsWith("co_dom_")) {
    const bare = lower.slice(7);
    return bare ? `co_dom_${bare}` : trimmed;
  }
  if (lower.includes(".") && !lower.startsWith("co_")) {
    return `co_dom_${lower}`;
  }
  return trimmed;
}

function migrateMockSidebarCompanyKey(oldId: string, removedDomain: string, nextId: string): void {
  if (!nextId || nextId === oldId) return;
  const targets = new Set<string>([oldId.toLowerCase(), removedDomain.toLowerCase()].filter(Boolean));
  if (oldId.toLowerCase().startsWith("co_dom_")) {
    const bare = oldId.slice(7).toLowerCase();
    if (bare) targets.add(bare);
  }
  const rewrite = (list: string[]): string[] => {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const raw of list) {
      const trimmed = raw.trim();
      if (!trimmed) continue;
      const candidate = targets.has(trimmed.toLowerCase()) ? nextId : trimmed;
      const norm = candidate.toLowerCase();
      if (!seen.has(norm)) {
        seen.add(norm);
        out.push(candidate);
      }
    }
    return out;
  };
  mockSidebarOrder = {
    ...mockSidebarOrder,
    customOrder: {
      ...mockSidebarOrder.customOrder,
      companies: rewrite(mockSidebarOrder.customOrder.companies),
    },
    hidden: {
      companies: rewrite(mockSidebarOrder.hidden?.companies ?? []),
      people: [...(mockSidebarOrder.hidden?.people ?? [])],
    },
  };
}

function matchesSidebarHiddenCompany(
  company: { id?: string; domain: string; domains?: string[] },
  hiddenKeys: ReadonlySet<string>,
): boolean {
  if (hiddenKeys.size === 0) return false;
  const candidates = new Set<string>();
  const addKey = (raw?: string) => {
    const trimmed = raw?.trim().toLowerCase();
    if (!trimmed) return;
    candidates.add(trimmed);
    const bare = bareMockCompanyKey(trimmed);
    if (bare) {
      candidates.add(bare);
      candidates.add(`co_dom_${bare}`);
    }
  };
  addKey(company.id);
  addKey(company.domain);
  for (const dom of company.domains ?? []) addKey(dom);
  for (const cand of candidates) {
    if (hiddenKeys.has(cand)) return true;
  }
  return false;
}

function mockOrganize(): HomeSnapshot {
  const own = new Set(mockOrg.selfEmails.map((e) => domainOf(e)).filter((d): d is string => !!d && !PERSONAL.has(d)));
  const sidebarHiddenPeople = new Set((mockSidebarOrder.hidden?.people ?? []).map((k) => k.trim().toLowerCase()).filter(Boolean));
  const sidebarHiddenCompanies = new Set((mockSidebarOrder.hidden?.companies ?? []).map((k) => k.trim().toLowerCase()).filter(Boolean));
  const items = MOCK_SNAPSHOT.items
    .filter((it) => !mockDeletedIds.has(it.id))
    .map((it) => {
      const folderIds = mockOrg.folders.filter((f) => f.itemIDs.includes(it.id)).map((f) => f.id);
      const companyIds = [...new Set((it.people ?? []).map((p) => resolveMockCompany(p.email, own)?.id).filter((id): id is string => !!id))];
      return {
        ...it,
        folderIds,
        companyIds,
        tags: mockOrg.tags[it.id] ?? [],
        suggestions: [] as Suggestion[],
        filedReason: folderIds.length ? (mockOrg.filedReason[it.id] ?? null) : null,
      };
    });
  const liveFolderIds = new Set(mockOrg.folders.map((x) => x.id));
  const liveRules = mockOrg.rules.filter((r) => liveFolderIds.has(r.folderId));
  const personRules = liveRules.filter((r) => r.kind === "person");
  const companyRules = liveRules.filter((r) => r.kind === "company");
  const titleRules = liveRules.filter((r) => r.kind === "titleContains");
  for (const it of items) {
    if (it.kind !== "meeting" || it.folderIds.length || mockAutoFiled.has(it.id)) continue;
    let rule = personRules.find((r) =>
      (it.people ?? []).some((p) => {
        const key = mockPersonRuleKey(p);
        return !!key && key === r.value.trim().toLowerCase();
      }),
    );
    if (!rule && companyRules.length > 0) {
      const identifiers = new Set<string>();
      for (const cid of it.companyIds ?? []) {
        for (const k of mockCompanyRuleKeys(cid)) identifiers.add(k);
      }
      rule = companyRules.find((r) => {
        for (const k of mockCompanyRuleKeys(r.value)) {
          if (identifiers.has(k)) return true;
        }
        return false;
      });
    }
    if (!rule && titleRules.length > 0) {
      rule = titleRules.find((r) => {
        const needle = r.value.trim().toLowerCase();
        return !!needle && it.title.toLowerCase().includes(needle);
      });
    }
    const f = rule ? mockOrg.folders.find((x) => x.id === rule.folderId) : undefined;
    if (f) {
      f.itemIDs.push(it.id);
      it.folderIds = [f.id];
      it.filedReason = "rule";
      mockOrg.filedReason[it.id] = "rule";
      mockAutoFiled.add(it.id);
    }
  }
  for (const it of items) {
    if (it.kind !== "meeting" || it.folderIds.length || mockOrg.dismissedFiling.has(it.id)) continue;
    const mine = new Set(it.companyIds ?? []);
    const hits = mockOrg.folders.filter((f) => !f.itemIDs.includes(it.id)).map((f) => {
      const shared = f.itemIDs.filter((id) => (items.find((x) => x.id === id)?.companyIds ?? []).some((cid) => mine.has(cid)));
      return { f, n: shared.length };
    }).filter((h) => h.n > 0).sort((a, b) => b.n - a.n);
    // Only existing projects, like Swift: Companies already groups a company with no project.
    if (hits.length) it.suggestions = hits.slice(0, 2).map((h) => ({ kind: "folder", folderID: h.f.id, name: h.f.name, reason: `${h.n === 1 ? "1 meeting" : h.n + " meetings"} match this project` }));
  }
  const people = new Map<string, PersonSummary>();
  for (const it of items) for (const p of it.people ?? []) {
    const norm = p.email?.toLowerCase();
    if (!norm || mockOrg.selfEmails.includes(norm) || mockOrg.hiddenPeople.includes(norm)) continue;
    const co = resolveMockCompany(norm, own);
    const e = people.get(norm);
    people.set(norm, e ? { ...e, count: e.count + 1, lastAt: it.date > e.lastAt ? it.date : e.lastAt } : {
      key: norm, name: p.name ?? norm, email: p.email, domain: domainOf(norm),
      companyId: co?.id ?? null, companyName: co?.name ?? null, viaLink: co?.viaLink ?? false,
      count: 1, lastAt: it.date,
    });
  }
  const companies = new Map<string, Omit<CompanySummary, "members"> & { membersByKey: Map<string, CompanyMemberSummary> }>();
  for (const it of items) {
    if (it.kind !== "meeting") continue;
    for (const cid of it.companyIds ?? []) {
      const co = (it.people ?? []).map((p) => resolveMockCompany(p.email, own)).find((c) => c?.id === cid);
      if (!co) continue;
      const rec = mockOrg.companyLinks[cid];
      const domains = rec?.domains.length ? rec.domains : (co.domain ? [co.domain] : []);
      const cur = companies.get(cid) ?? { id: cid, domain: co.domain, domains, name: co.name, count: 0, people: 0, lastAt: it.date, membersByKey: new Map<string, CompanyMemberSummary>() };
      cur.count += 1;
      const seenInMeeting = new Set<string>();
      for (const p of it.people ?? []) {
        const norm = p.email?.trim().toLowerCase();
        if (!norm || mockOrg.selfEmails.includes(norm) || mockOrg.hiddenPeople.includes(norm)) continue;
        const resolved = resolveMockCompany(norm, own);
        if (!resolved || resolved.id !== cid || seenInMeeting.has(norm)) continue;
        seenInMeeting.add(norm);
        const existing = cur.membersByKey.get(norm);
        const name = p.name?.trim() ? p.name : (norm.split("@")[0] ?? norm);
        if (existing) {
          existing.count += 1;
          if (!existing.name && name) existing.name = name;
        } else {
          cur.membersByKey.set(norm, {
            key: norm,
            name,
            email: p.email,
            domain: domainOf(norm),
            viaLink: resolved.viaLink,
            count: 1,
          });
        }
      }
      if (it.date > cur.lastAt) cur.lastAt = it.date;
      companies.set(cid, cur);
    }
  }
  for (const [cid, rec] of Object.entries(mockOrg.companyLinks)) {
    if (rec.hidden) continue;
    let cur = companies.get(cid);
    if (!cur) {
      if (!rec.explicit) continue;
      const primaryDomain = rec.domains[0] ?? "";
      cur = {
        id: cid,
        domain: primaryDomain,
        domains: [...rec.domains],
        name: companyNameForDomain(primaryDomain || cid.replace(/^co_dom_/, "")),
        count: 0,
        people: 0,
        lastAt: "",
        membersByKey: new Map<string, CompanyMemberSummary>(),
      };
      companies.set(cid, cur);
    }
    for (const rawMember of rec.members) {
      const norm = rawMember.trim().toLowerCase();
      if (!norm || mockOrg.selfEmails.includes(norm) || mockOrg.hiddenPeople.includes(norm) || cur.membersByKey.has(norm)) continue;
      const dom = domainOf(norm);
      cur.membersByKey.set(norm, {
        key: norm,
        name: norm.split("@")[0] ?? norm,
        email: norm,
        domain: dom,
        viaLink: dom ? !rec.domains.includes(dom) : true,
        count: 0,
      });
    }
  }
  const itemDateById = new Map(items.map((it) => [it.id, it.date]));
  const tagCounts = new Map<string, number>();
  const tagLastAt = new Map<string, string>();
  Object.entries(mockOrg.tags).forEach(([id, ts]) => {
    if (mockDeletedIds.has(id)) return;
    const d = itemDateById.get(id);
    ts.forEach((t) => {
      tagCounts.set(t, (tagCounts.get(t) ?? 0) + 1);
      if (d && (!tagLastAt.has(t) || d > tagLastAt.get(t)!)) tagLastAt.set(t, d);
    });
  });
  const rawCompanies: CompanySummary[] = [...companies.values()].map(({ membersByKey, ...c }) => {
    const members = [...membersByKey.values()].sort(
      (a, b) => b.count - a.count || a.name.localeCompare(b.name) || a.key.localeCompare(b.key)
    );
    return { ...c, people: members.length, members };
  });
  const selfEmailSet = new Set(mockOrg.selfEmails.map((e) => e.toLowerCase()));
  const rawFolders = mockOrg.folders.map((f) => {
    const agg = getProjectMeetings({
      folderId: f.id,
      items,
      rules: liveRules,
      companies: rawCompanies,
      selfEmails: selfEmailSet,
    });
    let lastAt: string | null = null;
    for (const it of agg) {
      if (!lastAt || it.date > lastAt) lastAt = it.date;
    }
    return { id: f.id, name: f.name, count: agg.length, builtIn: false, origin: f.origin, lastAt };
  });
  const rawTags = [...tagCounts].map(([name, count]) => ({ name, count, lastAt: tagLastAt.get(name) ?? null }));
  const companyCustomOrder = mockSidebarOrder.customOrder.companies.map((raw) => {
    const bare = raw.startsWith("co_dom_") ? raw.slice(7).toLowerCase() : raw.toLowerCase();
    const hit = rawCompanies.find((c) => c.id === raw || c.domain.toLowerCase() === bare || (c.domains ?? []).some((d) => d.toLowerCase() === bare));
    return hit ? (hit.id || hit.domain) : raw;
  });
  return {
    ...MOCK_SNAPSHOT, items,
    ...(welcomeDemo ? { counts: { dictation: 3, meeting: 1, memo: 0, command: 0 } } : {}),
    folders: sortSidebarItems(rawFolders, { mode: mockSidebarOrder.sort.folders, customOrder: mockSidebarOrder.customOrder.folders, key: (f) => f.id, name: (f) => f.name, count: (f) => f.count, lastAt: (f) => f.lastAt }),
    templates: PROJECT_TEMPLATES,
    rules: mockOrg.rules,
    selfEmails: mockOrg.selfEmails,
    ownDomains: [...own],
    sidebarCollapsedSections: mockOrg.sidebarCollapsedSections,
    sidebarHiddenShortcuts: mockOrg.sidebarHiddenShortcuts,
    people: sortSidebarItems([...people.values()].filter((x) => !sidebarHiddenPeople.has(x.key.toLowerCase())), { mode: mockSidebarOrder.sort.people, customOrder: mockSidebarOrder.customOrder.people, limit: 500, key: (p) => p.key, name: (p) => p.name, count: (p) => p.count, lastAt: (p) => p.lastAt }),
    hiddenPeople: [...people.values()].filter((x) => sidebarHiddenPeople.has(x.key.toLowerCase())),
    hiddenCompanies: rawCompanies.filter((c) => matchesSidebarHiddenCompany(c, sidebarHiddenCompanies)),
    companies: sortSidebarItems(rawCompanies.filter((c) => !matchesSidebarHiddenCompany(c, sidebarHiddenCompanies)), { mode: mockSidebarOrder.sort.companies, customOrder: companyCustomOrder, key: (c) => c.id || c.domain, name: (c) => c.name, count: (c) => c.count, lastAt: (c) => c.lastAt }),
    tags: sortSidebarItems(rawTags, { mode: mockSidebarOrder.sort.tags, customOrder: mockSidebarOrder.customOrder.tags, key: (t) => t.name, name: (t) => t.name, count: (t) => t.count, lastAt: (t) => t.lastAt }),
    sidebarOrder: normalizeSidebarOrder(mockSidebarOrder),
  };
}
function mockOrgApply(method: string, p: Record<string, unknown>): unknown {
  if ((method === "org.addToFolder" || method === "org.removeFromFolder" || method === "org.createFolder") && p.itemId) mockAutoFiled.add(String(p.itemId));
  const f = (id: unknown) => mockOrg.folders.find((x) => x.id === id);
  const isMeeting = (id: unknown) => MOCK_SNAPSHOT.items.some((i) => i.id === id && i.kind === "meeting");
  const file = (itemId: string, folderId: string | null) => {
    if (!isMeeting(itemId)) throw new Error("Só reuniões entram em projetos. Para memos e ditados, use etiquetas.");
    mockOrg.folders.forEach((x) => { x.itemIDs = x.itemIDs.filter((i) => i !== itemId); });
    delete mockOrg.filedReason[itemId];
    if (folderId) f(folderId)?.itemIDs.push(itemId);
  };
  switch (method) {
    case "org.createFolder": {
      const name = String(p.name ?? "").trim().replace(/\s+/g, " ");
      if (!name) throw new Error("Dê um nome ao projeto.");
      if (mockOrg.folders.some((x) => x.name.toLowerCase() === name.toLowerCase())) throw new Error(`A project called “${name}” already exists.`);
      const id = "f-" + Math.random().toString(36).slice(2, 8);
      const tmplId = typeof p.templateId === "string" && p.templateId ? p.templateId : null;
      const folder = { id, name, itemIDs: [] as string[], origin: tmplId ? `template:${tmplId}` : String(p.origin ?? "user") };
      mockOrg.folders.push(folder);
      if (p.itemId) file(String(p.itemId), folder.id);
      return { ok: true, folderId: folder.id };
    }
    case "org.renameFolder": { const x = f(p.folderId); if (x) x.name = String(p.name).trim(); return { ok: true }; }
    case "org.deleteFolder": {
      const target = f(p.folderId);
      if (target) {
        for (const itemId of target.itemIDs) delete mockOrg.filedReason[itemId];
      }
      mockOrg.folders = mockOrg.folders.filter((x) => x.id !== p.folderId);
      const nextRules = mockOrg.rules.filter((r) => r.folderId !== p.folderId);
      if (nextRules.length !== mockOrg.rules.length) {
        mockOrg.rules = nextRules;
        mockCompanyGraphRevision += 1;
      }
      mockSidebarOrder = { ...mockSidebarOrder, customOrder: { ...mockSidebarOrder.customOrder, folders: mockSidebarOrder.customOrder.folders.filter((id) => id !== p.folderId) } };
      return { ok: true };
    }
    case "org.addToFolder": file(String(p.itemId), String(p.folderId)); return { ok: true };
    case "org.removeFromFolder": file(String(p.itemId), null); return { ok: true };
    case "org.deleteTag": {
      const name = String(p.name ?? "").toLowerCase();
      let changed = false;
      for (const [id, list] of Object.entries(mockOrg.tags)) {
        const kept = list.filter((t) => t.toLowerCase() !== name);
        if (kept.length !== list.length) { mockOrg.tags[id] = kept; changed = true; }
      }
      if (!changed) throw new Error("That tag is no longer used.");
      mockSidebarOrder = {
        ...mockSidebarOrder,
        customOrder: {
          ...mockSidebarOrder.customOrder,
          tags: mockSidebarOrder.customOrder.tags.filter((t) => t.toLowerCase() !== name),
        },
      };
      return { ok: true };
    }
    case "org.setHidden": {
      const section = String(p.section) as "companies" | "people";
      if (section !== "companies" && section !== "people") throw new Error("Não foi possível mudar a ordem da barra lateral.");
      const order = normalizeSidebarOrder(mockSidebarOrder);
      const keys = ((p.keys as string[]) ?? []).map((k) => String(k).trim()).filter(Boolean);
      const current = order.hidden![section];
      if (section === "companies") {
        const effectiveKeys = [...keys];
        if (!p.hidden) {
          for (const raw of keys) {
            const rawLower = raw.toLowerCase();
            const rawBare = bareMockCompanyKey(rawLower);
            for (const [cid, rec] of Object.entries(mockOrg.companyLinks)) {
              const cidLower = cid.toLowerCase();
              if (
                cidLower === rawLower ||
                bareMockCompanyKey(cidLower) === rawBare ||
                rec.domains.some((d) => d.toLowerCase() === rawBare)
              ) {
                effectiveKeys.push(cid);
                for (const d of rec.domains) {
                  effectiveKeys.push(d, `co_dom_${d}`);
                }
              }
            }
          }
        }
        const matchKey = (entry: string, target: string) => {
          const eLow = entry.toLowerCase();
          const tLow = target.toLowerCase();
          return eLow === tLow || bareMockCompanyKey(eLow) === bareMockCompanyKey(tLow);
        };
        if (p.hidden) {
          const merged = [...current];
          for (const k of effectiveKeys) {
            if (!merged.some((e) => matchKey(e, k))) merged.push(k);
          }
          order.hidden!.companies = merged;
        } else {
          order.hidden!.companies = current.filter((e) => !effectiveKeys.some((k) => matchKey(e, k)));
        }
      } else {
        const targetSet = new Set(keys.map((k) => k.toLowerCase()));
        if (p.hidden) {
          const merged = [...current];
          for (const k of keys) {
            if (!merged.some((e) => e.toLowerCase() === k.toLowerCase())) merged.push(k);
          }
          order.hidden!.people = merged;
        } else {
          order.hidden!.people = current.filter((e) => !targetSet.has(e.toLowerCase()));
        }
      }
      mockSidebarOrder = order;
      return { ok: true, sidebarOrder: normalizeSidebarOrder(mockSidebarOrder) };
    }
    case "org.setTags": { mockOrg.tags[String(p.itemId)] = mergeTagLists([], p.tags as string[]); return { ok: true }; }
    case "org.autoTag": {
      // Swift's topic rules (OrganizationSuggester.topicAutoTagRules), up to 3, on the
      // title plus the stored notes for meetings, merged into the existing tags.
      const itemId = String(p.itemId ?? "");
      const it = MOCK_SNAPSHOT.items.find((x) => x.id === itemId);
      if (!it) return { ok: false, tags: mockOrg.tags[itemId] ?? [] };
      const existing = mockOrg.tags[itemId] ?? [];
      let text = it.text;
      if (it.kind === "meeting") {
        const d = mockMeetingDetail(itemId);
        text = [d.enhancedNotes, d.summary, d.userNotes, d.postMeetingNotes].filter(Boolean).join(" ");
      }
      const merged = mergeTagLists(existing, topicTags(it.title, text).slice(0, 3));
      mockOrg.tags[itemId] = merged;
      return { ok: true, tags: merged };
    }
    case "org.setPersonCompany": {
      const email = String(p.email ?? "").trim().toLowerCase();
      if (!email) return { ok: true, companyId: null, changed: false, undo: null };
      const { emailDom, isGeneric, priorExplicitId, wasExcluded, effectivePriorId } = resolveMockPersonState(email);

      const rawCid = typeof p.companyId === "string" && p.companyId.trim() ? p.companyId.trim() : null;
      const extracted = rawCid && rawCid.toLowerCase().startsWith("co_dom_") ? rawCid.slice(7).toLowerCase() : null;
      const existingTargetId = rawCid
        ? (Object.keys(mockOrg.companyLinks).find((k) => k.toLowerCase() === rawCid.toLowerCase())
          ?? (extracted ? Object.keys(mockOrg.companyLinks).find((k) => mockOrg.companyLinks[k]?.domains.includes(extracted)) : undefined))
        : undefined;

      if (rawCid) {
        if (existingTargetId) {
          const existingRec = mockOrg.companyLinks[existingTargetId]!;
          if (
            existingTargetId.toLowerCase() === effectivePriorId?.toLowerCase()
            && !existingRec.hidden
            && !wasExcluded
            && (!priorExplicitId || priorExplicitId === existingTargetId)
          ) {
            return { ok: true, companyId: existingTargetId, changed: false, undo: null };
          }
        } else if (extracted && `co_dom_${extracted}` === effectivePriorId?.toLowerCase() && !priorExplicitId && !wasExcluded) {
          return { ok: true, companyId: `co_dom_${extracted}`, changed: false, undo: null };
        }
      } else if (!priorExplicitId && (isGeneric || wasExcluded)) {
        return { ok: true, companyId: null, changed: false, undo: null };
      }

      const beforeJSON = JSON.stringify(mockOrg.companyLinks);
      for (const rec of Object.values(mockOrg.companyLinks)) {
        rec.members = rec.members.filter((m) => m !== email);
      }
      let assignedId: string | null = null;
      let targetCompanyId: string | null = null;
      let createdTargetCompany = false;
      let previousTargetHidden: boolean | null = null;
      let previousTargetExplicit: boolean | null = null;
      if (rawCid) {
        const resolvedId = existingTargetId ?? rawCid;
        const existingRec = mockOrg.companyLinks[resolvedId];
        createdTargetCompany = !existingRec;
        previousTargetHidden = existingRec ? Boolean(existingRec.hidden) : null;
        previousTargetExplicit = existingRec ? Boolean(existingRec.explicit) : null;
        mockOrg.companyLinks[resolvedId] ??= { domains: extracted ? [extracted] : [], members: [], excluded: [], explicit: false };
        const rec = mockOrg.companyLinks[resolvedId]!;
        rec.excluded = rec.excluded.filter((e) => e !== email);
        rec.hidden = false;
        rec.explicit = true;
        if (!emailDom || !rec.domains.includes(emailDom)) {
          if (!rec.members.includes(email)) rec.members.push(email);
        }
        assignedId = resolvedId;
        targetCompanyId = resolvedId;
      } else if (emailDom && !isGeneric) {
        const domId = `co_dom_${emailDom}`;
        const ownerId = Object.keys(mockOrg.companyLinks).find((k) => mockOrg.companyLinks[k]?.domains.includes(emailDom)) ?? domId;
        const existingDomRec = mockOrg.companyLinks[ownerId];
        createdTargetCompany = !existingDomRec;
        previousTargetHidden = existingDomRec ? Boolean(existingDomRec.hidden) : null;
        previousTargetExplicit = existingDomRec ? Boolean(existingDomRec.explicit) : null;
        mockOrg.companyLinks[ownerId] ??= { domains: [emailDom], members: [], excluded: [], explicit: false };
        if (!mockOrg.companyLinks[ownerId]!.excluded.includes(email)) {
          mockOrg.companyLinks[ownerId]!.excluded.push(email);
        }
        targetCompanyId = ownerId;
      }
      if (JSON.stringify(mockOrg.companyLinks) !== beforeJSON) {
        mockCompanyGraphRevision += 1;
      }
      const undo: CompanyLinkUndo = {
        targetCompanyId,
        email,
        previousExplicitCompanyId: priorExplicitId,
        wasExcluded,
        createdTargetCompany,
        previousTargetHidden,
        previousTargetExplicit,
        expectedCompanyId: assignedId,
        expectsUnlinked: assignedId === null,
        expectedRevision: mockCompanyGraphRevision,
      };
      return { ok: true, companyId: assignedId, changed: true, undo };
    }
    case "org.addCompanyDomain": {
      const cid = String(p.companyId ?? "").trim();
      const domain = String(p.domain ?? "").trim().toLowerCase();
      const email = typeof p.email === "string" ? p.email.trim().toLowerCase() : "";
      if (!cid || !domain) return { ok: false };
      const extracted = cid.toLowerCase().startsWith("co_dom_") ? cid.slice(7).toLowerCase() : null;
      const existingTargetId = Object.keys(mockOrg.companyLinks).find((k) => k.toLowerCase() === cid.toLowerCase())
        ?? (extracted ? Object.keys(mockOrg.companyLinks).find((k) => mockOrg.companyLinks[k]?.domains.includes(extracted)) : undefined);
      const targetId = existingTargetId ?? cid;
      const existingTargetRec = existingTargetId ? mockOrg.companyLinks[existingTargetId] : undefined;
      const createdTargetCompany = !existingTargetRec;
      const previousTargetHidden = existingTargetRec ? Boolean(existingTargetRec.hidden) : null;
      const previousTargetExplicit = existingTargetRec ? Boolean(existingTargetRec.explicit) : null;
      const domainAdded = existingTargetRec ? !existingTargetRec.domains.includes(domain) : extracted !== domain;
      const personState = email ? resolveMockPersonState(email) : null;
      const emailDom = personState?.emailDom ?? null;
      const priorExplicitId = personState?.priorExplicitId ?? null;
      const wasExcluded = personState?.wasExcluded ?? false;
      const effectivePriorId = personState?.effectivePriorId ?? null;
      const targetWasHidden = Boolean(previousTargetHidden);
      const personNeedsChange = Boolean(email) && (
        targetId.toLowerCase() !== effectivePriorId?.toLowerCase()
        || wasExcluded
        || (priorExplicitId !== null && priorExplicitId.toLowerCase() !== targetId.toLowerCase())
      );
      if (!domainAdded && !targetWasHidden && !personNeedsChange) {
        return { ok: true, changed: false, undo: null };
      }

      const beforeJSON = JSON.stringify(mockOrg.companyLinks);
      const previousDomainOwnerEntry = domainAdded
        ? Object.entries(mockOrg.companyLinks).find(([k, rec]) => k !== targetId && rec.domains.includes(domain))
        : undefined;
      const previousDomainOwnerId = previousDomainOwnerEntry?.[0] ?? null;
      const previousDomainOwnerIndex = previousDomainOwnerEntry
        ? previousDomainOwnerEntry[1].domains.indexOf(domain)
        : null;
      mockOrg.companyLinks[targetId] ??= { domains: extracted ? [extracted] : [], members: [], excluded: [], explicit: false };
      const target = mockOrg.companyLinks[targetId]!;
      const carriedExcludedEmails: string[] = [];
      if (domainAdded) {
        for (const [k, rec] of Object.entries(mockOrg.companyLinks)) {
          if (k === targetId || !rec.domains.includes(domain)) continue;
          rec.domains = rec.domains.filter((d) => d !== domain);
          if (!rec.hidden) {
            for (const ex of rec.excluded) {
              if (ex !== email && !target.excluded.includes(ex) && !carriedExcludedEmails.includes(ex)) {
                carriedExcludedEmails.push(ex);
              }
            }
          }
        }
        target.excluded.push(...carriedExcludedEmails);
        if (!target.domains.includes(domain)) target.domains.push(domain);
      }
      target.hidden = false;
      target.explicit = true;
      if (email) {
        for (const rec of Object.values(mockOrg.companyLinks)) {
          rec.members = rec.members.filter((m) => m !== email);
        }
        target.excluded = target.excluded.filter((e) => e !== email);
        if (!emailDom || !target.domains.includes(emailDom)) {
          if (!target.members.includes(email)) target.members.push(email);
        }
      }
      if (JSON.stringify(mockOrg.companyLinks) !== beforeJSON) {
        mockCompanyGraphRevision += 1;
      }
      const movedOrChangedPerson = personNeedsChange || (domainAdded && emailDom === domain && priorExplicitId?.toLowerCase() === targetId.toLowerCase());
      const undo: CompanyLinkUndo = {
        targetCompanyId: targetId,
        addedDomain: domainAdded ? domain : null,
        previousDomainOwnerId,
        previousDomainOwnerIndex,
        carriedExcludedEmails: carriedExcludedEmails.length ? carriedExcludedEmails : null,
        email: movedOrChangedPerson ? email : null,
        previousExplicitCompanyId: movedOrChangedPerson ? priorExplicitId : null,
        wasExcluded: movedOrChangedPerson ? wasExcluded : false,
        createdTargetCompany,
        previousTargetHidden,
        previousTargetExplicit,
        expectedCompanyId: movedOrChangedPerson ? targetId : null,
        expectsUnlinked: false,
        expectedRevision: mockCompanyGraphRevision,
      };
      return { ok: true, changed: true, undo };
    }
    case "org.removeCompanyDomain": {
      const cid = String(p.companyId ?? "");
      const domain = String(p.domain ?? "").trim().toLowerCase();
      let nextId = cid;
      const cur = mockOrg.companyLinks[cid] ?? {
        domains: cid.startsWith("co_dom_") ? [cid.slice(7).toLowerCase()] : [],
        members: [],
        excluded: [],
      };
      if (cur.domains.length > 1 || cur.members.length > 0 || !cid.toLowerCase().startsWith("co_dom_")) {
        const beforeJSON = JSON.stringify(mockOrg.companyLinks);
        const remaining = cur.domains.filter((d) => d !== domain);
        if (cid.toLowerCase() === `co_dom_${domain}`) {
          nextId = remaining[0] ? `co_dom_${remaining[0]}` : `co_${cid.slice(7)}`;
        }
        delete mockOrg.companyLinks[cid];
        mockOrg.companyLinks[nextId] = { ...cur, domains: remaining, explicit: true };
        if (JSON.stringify(mockOrg.companyLinks) !== beforeJSON) {
          mockCompanyGraphRevision += 1;
        }
        if (nextId !== cid) {
          migrateMockSidebarCompanyKey(cid, domain, nextId);
        }
      }
      return { ok: true, companyId: nextId };
    }
    case "org.undoCompanyLink": {
      const undo = p as CompanyLinkUndo;
      if (typeof undo.expectedRevision !== "number" || undo.expectedRevision !== mockCompanyGraphRevision) {
        return { ok: true, companyId: null, changed: false };
      }
      let targetKey = undo.targetCompanyId ?? null;
      if (undo.addedDomain) {
        const dom = undo.addedDomain.toLowerCase();
        const cur = targetKey ? mockOrg.companyLinks[targetKey] : undefined;
        if (!cur || !cur.domains.includes(dom) || !(cur.domains.length > 1 || cur.members.length > 0 || !targetKey!.toLowerCase().startsWith("co_dom_"))) {
          return { ok: true, companyId: null, changed: false };
        }
      }
      const rawUndoEmail = undo.email?.trim().toLowerCase() ?? "";
      if (rawUndoEmail) {
        const { isGeneric, priorExplicitId, wasExcluded: curExcluded, effectivePriorId: curEffectiveId } = resolveMockPersonState(rawUndoEmail);
        if (undo.expectedCompanyId) {
          if (curEffectiveId?.toLowerCase() !== undo.expectedCompanyId.toLowerCase()) {
            return { ok: true, companyId: null, changed: false };
          }
        } else if (undo.expectsUnlinked) {
          if (priorExplicitId || curEffectiveId !== null || (!isGeneric && !curExcluded)) {
            return { ok: true, companyId: null, changed: false };
          }
        } else if (targetKey && curEffectiveId?.toLowerCase() !== targetKey.toLowerCase()) {
          return { ok: true, companyId: null, changed: false };
        }
      } else if (!undo.addedDomain && undo.previousTargetHidden === true) {
        const cur = targetKey ? mockOrg.companyLinks[targetKey] : undefined;
        if (!cur || cur.hidden) return { ok: true, companyId: null, changed: false };
      }

      const beforeJSON = JSON.stringify(mockOrg.companyLinks);
      let removalId: string | null = null;
      if (undo.addedDomain && targetKey) {
        const dom = undo.addedDomain.toLowerCase();
        const cur = mockOrg.companyLinks[targetKey];
        if (cur && cur.domains.includes(dom) && (cur.domains.length > 1 || cur.members.length > 0 || !targetKey.toLowerCase().startsWith("co_dom_"))) {
          const remaining = cur.domains.filter((d) => d !== dom);
          const carried = new Set((undo.carriedExcludedEmails ?? []).map((e) => e.toLowerCase()));
          const filteredExcluded = cur.excluded.filter((e) => !carried.has(e.toLowerCase()));
          const prevTargetKey = targetKey;
          let nextId = targetKey;
          if (targetKey.toLowerCase() === `co_dom_${dom}`) {
            nextId = remaining[0] ? `co_dom_${remaining[0]}` : `co_${targetKey.slice(7)}`;
          }
          delete mockOrg.companyLinks[targetKey];
          mockOrg.companyLinks[nextId] = { ...cur, domains: remaining, excluded: filteredExcluded };
          targetKey = nextId;
          removalId = nextId;
          migrateMockSidebarCompanyKey(prevTargetKey, dom, nextId);
          if (undo.previousDomainOwnerId && undo.previousDomainOwnerId !== nextId) {
            const prevOwner = mockOrg.companyLinks[undo.previousDomainOwnerId];
            if (prevOwner && !prevOwner.domains.includes(dom)) {
              if (typeof undo.previousDomainOwnerIndex === "number") {
                const clamped = Math.min(Math.max(0, Math.trunc(undo.previousDomainOwnerIndex)), prevOwner.domains.length);
                prevOwner.domains.splice(clamped, 0, dom);
              } else {
                prevOwner.domains.push(dom);
              }
            }
          }
        }
      }
      if (rawUndoEmail) {
        const emailDom = domainOf(rawUndoEmail);
        for (const rec of Object.values(mockOrg.companyLinks)) {
          rec.members = rec.members.filter((m) => m !== rawUndoEmail);
        }
        if (undo.previousExplicitCompanyId && mockOrg.companyLinks[undo.previousExplicitCompanyId]) {
          const prevRec = mockOrg.companyLinks[undo.previousExplicitCompanyId]!;
          prevRec.excluded = prevRec.excluded.filter((e) => e !== rawUndoEmail);
          if (!prevRec.members.includes(rawUndoEmail)) prevRec.members.push(rawUndoEmail);
        }
        if (undo.wasExcluded && emailDom && !PERSONAL.has(emailDom)) {
          const ownerId = Object.keys(mockOrg.companyLinks).find((k) => mockOrg.companyLinks[k]?.domains.includes(emailDom)) ?? `co_dom_${emailDom}`;
          mockOrg.companyLinks[ownerId] ??= { domains: [emailDom], members: [], excluded: [], explicit: false };
          if (!mockOrg.companyLinks[ownerId]!.excluded.includes(rawUndoEmail)) {
            mockOrg.companyLinks[ownerId]!.excluded.push(rawUndoEmail);
          }
        } else if (emailDom && !PERSONAL.has(emailDom)) {
          for (const rec of Object.values(mockOrg.companyLinks)) {
            if (rec.domains.includes(emailDom)) rec.excluded = rec.excluded.filter((e) => e !== rawUndoEmail);
          }
        }
      }
      if (targetKey && mockOrg.companyLinks[targetKey]) {
        const rec = mockOrg.companyLinks[targetKey]!;
        if (undo.createdTargetCompany && rec.members.length === 0 && rec.excluded.length === 0 && !rec.hidden && rec.domains.length <= 1) {
          delete mockOrg.companyLinks[targetKey];
        } else {
          if (undo.previousTargetExplicit === false && rec.members.length === 0 && rec.domains.length <= 1) {
            rec.explicit = false;
          }
          if (undo.previousTargetHidden === true) rec.hidden = true;
        }
      }
      const changed = JSON.stringify(mockOrg.companyLinks) !== beforeJSON;
      if (changed) mockCompanyGraphRevision += 1;
      return { ok: true, companyId: removalId, changed };
    }
    case "org.mergeCompanies": {
      const fromId = String(p.fromId ?? "").trim();
      const intoId = String(p.intoId ?? "").trim();
      if (!fromId || !intoId || fromId === intoId) return { ok: true };
      const intoResolved = canonicalMockCompanyId(intoId);
      const fromResolved = canonicalMockCompanyId(fromId);
      if (!fromResolved || !intoResolved || fromResolved.toLowerCase() === intoResolved.toLowerCase()) {
        return { ok: true };
      }
      const beforeJSON = JSON.stringify(mockOrg.companyLinks);
      const defaultDomains = (cid: string) =>
        cid.toLowerCase().startsWith("co_dom_") ? [cid.slice(7).toLowerCase()] : [];
      const from = mockOrg.companyLinks[fromResolved] ?? { domains: defaultDomains(fromResolved), members: [], excluded: [] };
      const into = mockOrg.companyLinks[intoResolved] ?? { domains: defaultDomains(intoResolved), members: [], excluded: [] };
      const intoIdLower = intoResolved.toLowerCase();
      const intoExistingDomains = new Set(into.domains.map((d) => d.toLowerCase()));
      const fromDomains = from.domains.map((d) => d.toLowerCase());
      into.domains = [...new Set([...into.domains, ...from.domains])];
      into.members = [...new Set([...into.members, ...from.members])];
      mockOrg.companyLinks[intoResolved] = into;
      delete mockOrg.companyLinks[fromResolved];
      if (JSON.stringify(mockOrg.companyLinks) !== beforeJSON) {
        mockCompanyGraphRevision += 1;
      }
      const rawPruneCandidates = new Set<string>([fromResolved.toLowerCase()]);
      const addIfConsumed = (rawKey: string) => {
        const lower = rawKey.toLowerCase();
        if (!lower || lower === intoIdLower || intoExistingDomains.has(lower)) return;
        if (lower.startsWith("co_dom_")) {
          const bare = lower.slice(7);
          if (bare && !intoExistingDomains.has(bare) && bare !== intoIdLower) {
            rawPruneCandidates.add(lower);
            rawPruneCandidates.add(bare);
          }
        } else {
          rawPruneCandidates.add(lower);
        }
      };
      addIfConsumed(fromId);
      for (const dl of fromDomains) {
        if (!intoExistingDomains.has(dl) && dl !== intoIdLower && `co_dom_${dl}` !== intoIdLower) {
          rawPruneCandidates.add(dl);
          rawPruneCandidates.add(`co_dom_${dl}`);
        }
      }
      const shouldKeepCompanyKey = (id: string) => !rawPruneCandidates.has(id.trim().toLowerCase());
      mockSidebarOrder = {
        ...mockSidebarOrder,
        customOrder: {
          ...mockSidebarOrder.customOrder,
          companies: mockSidebarOrder.customOrder.companies.filter(shouldKeepCompanyKey),
        },
        hidden: {
          companies: (mockSidebarOrder.hidden?.companies ?? []).filter(shouldKeepCompanyKey),
          people: [...(mockSidebarOrder.hidden?.people ?? [])],
        },
      };
      return { ok: true };
    }
    case "org.setSelf": {
      const email = String(p.email ?? "").trim().toLowerCase();
      if (p.isSelf) {
        if (!mockOrg.selfEmails.includes(email)) mockOrg.selfEmails.push(email);
      } else {
        mockOrg.selfEmails = mockOrg.selfEmails.filter((e) => e !== email);
      }
      mockFullSettings = { ...mockFullSettings, selfEmails: [...mockOrg.selfEmails] };
      return { ok: true };
    }
    case "org.hideEntity": {
      const key = String(p.key ?? "").toLowerCase();
      if (p.kind === "person") {
        if (p.hidden) {
          if (!mockOrg.hiddenPeople.includes(key)) mockOrg.hiddenPeople.push(key);
        } else {
          mockOrg.hiddenPeople = mockOrg.hiddenPeople.filter((x) => x !== key);
        }
      } else if (p.kind === "company") {
        const beforeJSON = JSON.stringify(mockOrg.companyLinks);
        mockOrg.companyLinks[key] ??= { domains: key.startsWith("co_dom_") ? [key.slice(7)] : [], members: [], excluded: [] };
        mockOrg.companyLinks[key].hidden = Boolean(p.hidden);
        if (!p.hidden) {
          mockOrg.companyLinks[key].explicit = true;
        }
        if (JSON.stringify(mockOrg.companyLinks) !== beforeJSON) {
          mockCompanyGraphRevision += 1;
        }
      }
      return { ok: true };
    }
    case "org.addRule": {
      const kind = p.kind as FilingRuleDTO["kind"];
      const trimmedFolder = String(p.folderId ?? "").trim();
      const trimmedValue = String(p.value ?? "").trim();
      if (!trimmedFolder || !trimmedValue) return { ok: false };
      const value = kind === "titleContains" ? trimmedValue : trimmedValue.toLowerCase();
      const existingIdx = mockOrg.rules.findIndex((r) => mockRuleMatchesEntity(r, kind, value));
      if (existingIdx >= 0) {
        const existing = mockOrg.rules[existingIdx]!;
        if (existing.folderId !== trimmedFolder) {
          mockOrg.rules[existingIdx] = { ...existing, folderId: trimmedFolder };
          mockCompanyGraphRevision += 1;
        }
        return { ok: true, folderId: trimmedFolder, ruleId: existing.id };
      }
      const rule: FilingRuleDTO = { id: `r-${++mockRuleSeq}`, folderId: trimmedFolder, kind, value };
      mockOrg.rules = [...mockOrg.rules, rule];
      mockCompanyGraphRevision += 1;
      return { ok: true, folderId: rule.folderId, ruleId: rule.id };
    }
    case "org.removeRule": {
      const nextRules = mockOrg.rules.filter((r) => r.id !== p.ruleId);
      if (nextRules.length !== mockOrg.rules.length) {
        mockOrg.rules = nextRules;
        mockCompanyGraphRevision += 1;
      }
      return { ok: true };
    }
    case "org.setEntityRule": {
      const kind = p.kind as FilingRuleDTO["kind"];
      const rawValue = String(p.value ?? "").trim();
      const value = kind === "titleContains" ? rawValue : rawValue.toLowerCase();
      if (!value) return { ok: true, changed: false, filedCount: 0, ruleUndo: null };
      const rawFolderId = typeof p.folderId === "string" && p.folderId.trim() ? p.folderId.trim() : null;
      const applyToExisting = typeof p.applyToExisting === "boolean" ? p.applyToExisting : undefined;
      const maxAffectedCount = typeof p.maxAffectedCount === "number" ? p.maxAffectedCount : undefined;
      if (applyToExisting !== undefined && rawFolderId && !f(rawFolderId)) {
        throw new Error("That project no longer exists.");
      }
      const matchingIndices: number[] = [];
      mockOrg.rules.forEach((r, idx) => {
        if (mockRuleMatchesEntity(r, kind, value)) matchingIndices.push(idx);
      });
      const previousRules: PreviousRuleSnapshot[] = matchingIndices.map((index) => ({
        index,
        rule: { ...mockOrg.rules[index]! },
      }));
      const previousFolderId = matchingIndices.length > 0 ? mockOrg.rules[matchingIndices[0]!]!.folderId : null;
      let nextRules = mockOrg.rules;
      let rulesChanged = false;
      if (rawFolderId) {
        if (matchingIndices.length > 0) {
          const firstIdx = matchingIndices[0];
          const first = mockOrg.rules[firstIdx];
          if (matchingIndices.length !== 1 || first.folderId !== rawFolderId || first.value !== value) {
            const dupSet = new Set(matchingIndices.slice(1));
            nextRules = mockOrg.rules
              .map((r, idx) => (idx === firstIdx ? { ...r, folderId: rawFolderId, value } : r))
              .filter((_r, idx) => !dupSet.has(idx));
            rulesChanged = true;
          }
        } else {
          nextRules = [...mockOrg.rules, { id: `r-${++mockRuleSeq}`, folderId: rawFolderId, kind, value }];
          rulesChanged = true;
        }
      } else if (matchingIndices.length > 0) {
        const matchSet = new Set(matchingIndices);
        nextRules = mockOrg.rules.filter((_r, idx) => !matchSet.has(idx));
        rulesChanged = true;
      }

      if (applyToExisting === undefined || !rawFolderId || (kind !== "company" && kind !== "person")) {
        if (rulesChanged) {
          mockOrg.rules = nextRules;
          mockCompanyGraphRevision += 1;
          const undo: EntityRuleUndo = {
            kind,
            value,
            previousFolderId,
            targetFolderId: rawFolderId,
            movedMeetings: [],
            skippedHandledIds: [],
            previousRules,
            expectedRevision: mockCompanyGraphRevision,
          };
          return { ok: true, changed: true, filedCount: 0, ruleUndo: undo };
        }
        return { ok: true, changed: false, filedCount: 0, ruleUndo: null };
      }

      const own = new Set(
        mockOrg.selfEmails.map((e) => domainOf(e)).filter((d): d is string => !!d && !PERSONAL.has(d)),
      );
      const liveFolderIds = new Set(mockOrg.folders.map((x) => x.id));
      const conflictingPersonRules = mockOrg.rules.filter(
        (r) =>
          r.kind === "person" &&
          liveFolderIds.has(r.folderId) &&
          r.folderId !== rawFolderId &&
          !(kind === "person" && r.value.toLowerCase() === value.toLowerCase()),
      );
      const targetCompanyIds = mockCompanyRuleKeys(value);

      const currentFolderOf = (itemId: string) => mockOrg.folders.find((x) => x.itemIDs.includes(itemId))?.id ?? null;
      const matchingMeetings = MOCK_SNAPSHOT.items.filter((it) => {
        if (it.kind !== "meeting" || mockDeletedIds.has(it.id)) return false;
        const ppl = it.people ?? [];
        if (
          conflictingPersonRules.some((r) =>
            ppl.some((per) => {
              const pKey = mockPersonRuleKey(per);
              return !!pKey && pKey === r.value.trim().toLowerCase();
            }),
          )
        ) {
          return false;
        }
        if (kind === "person") {
          return ppl.some((per) => mockPersonRuleKey(per) === value);
        }
        return ppl.some((per) => {
          const co = resolveMockCompany(per.email, own);
          if (!co) return false;
          return (
            targetCompanyIds.has(co.id.toLowerCase()) ||
            (co.domain ? targetCompanyIds.has(co.domain.toLowerCase()) : false)
          );
        });
      });

      if (applyToExisting) {
        const eligible = matchingMeetings.filter((it) => {
          const cur = currentFolderOf(it.id);
          if (cur === rawFolderId) return false;
          if (cur === null) return true;
          return previousFolderId !== null && cur === previousFolderId && mockOrg.filedReason[it.id] === "rule";
        });
        if (maxAffectedCount !== undefined && eligible.length > maxAffectedCount) {
          return {
            ok: true,
            changed: false,
            filedCount: 0,
            ruleUndo: null,
            confirmationRequired: true,
            affectedCount: eligible.length,
          };
        }
        if (!rulesChanged && eligible.length === 0) {
          return { ok: true, changed: false, filedCount: 0, ruleUndo: null };
        }
        const movedMeetings: MovedMeetingUndo[] = eligible.map((it) => ({
          meetingId: it.id,
          previousFolderId: currentFolderOf(it.id),
          previousFiledReason: mockOrg.filedReason[it.id] ?? null,
          wasHandled: mockAutoFiled.has(it.id),
        }));
        mockOrg.rules = nextRules;
        for (const it of eligible) {
          file(it.id, rawFolderId);
          mockOrg.filedReason[it.id] = "rule";
          mockAutoFiled.add(it.id);
        }
        mockCompanyGraphRevision += 1;
        const undo: EntityRuleUndo = {
          kind,
          value,
          previousFolderId,
          targetFolderId: rawFolderId,
          movedMeetings,
          skippedHandledIds: [],
          previousRules,
          expectedRevision: mockCompanyGraphRevision,
        };
        return { ok: true, changed: true, filedCount: eligible.length, ruleUndo: undo };
      } else {
        const skippedHandledIds = matchingMeetings
          .filter((it) => currentFolderOf(it.id) === null && !mockAutoFiled.has(it.id))
          .map((it) => it.id);
        if (!rulesChanged && skippedHandledIds.length === 0) {
          return { ok: true, changed: false, filedCount: 0, ruleUndo: null };
        }
        mockOrg.rules = nextRules;
        for (const id of skippedHandledIds) mockAutoFiled.add(id);
        mockCompanyGraphRevision += 1;
        const undo: EntityRuleUndo = {
          kind,
          value,
          previousFolderId,
          targetFolderId: rawFolderId,
          movedMeetings: [],
          skippedHandledIds,
          previousRules,
          expectedRevision: mockCompanyGraphRevision,
        };
        return { ok: true, changed: true, filedCount: 0, ruleUndo: undo };
      }
    }
    case "org.undoEntityRule": {
      const undo = p as unknown as EntityRuleUndo;
      if (typeof undo.expectedRevision !== "number" || undo.expectedRevision !== mockCompanyGraphRevision) {
        return { ok: true, changed: false, restoredCount: 0 };
      }
      const kind = undo.kind;
      const value = kind === "titleContains" ? undo.value.trim() : undo.value.trim().toLowerCase();
      if (!value) return { ok: true, changed: false, restoredCount: 0 };
      const currentFolder = mockOrg.rules.find((r) => mockRuleMatchesEntity(r, kind, value))?.folderId ?? null;
      const targetNorm = undo.targetFolderId ?? null;
      if (currentFolder !== targetNorm) {
        return { ok: true, changed: false, restoredCount: 0 };
      }
      const prevRuleFolder = undo.previousFolderId && f(undo.previousFolderId) ? undo.previousFolderId : null;
      const matchingIndices: number[] = [];
      mockOrg.rules.forEach((r, idx) => {
        if (mockRuleMatchesEntity(r, kind, value)) matchingIndices.push(idx);
      });
      const matchSet = new Set(matchingIndices);
      if ((undo.previousRules?.length ?? 0) > 0) {
        const withoutMatches = mockOrg.rules.filter((_r, idx) => !matchSet.has(idx));
        const restored = [...(undo.previousRules ?? [])]
          .sort((a, b) => a.index - b.index)
          .filter((snap) => Boolean(f(snap.rule.folderId)));
        for (const snap of restored) {
          if (!withoutMatches.some((r) => r.id === snap.rule.id)) {
            const pos = Math.min(Math.max(0, snap.index), withoutMatches.length);
            withoutMatches.splice(pos, 0, { ...snap.rule });
          }
        }
        mockOrg.rules = withoutMatches;
      } else if (prevRuleFolder) {
        if (matchingIndices.length > 0) {
          const firstIdx = matchingIndices[0];
          const dupSet = new Set(matchingIndices.slice(1));
          mockOrg.rules = mockOrg.rules
            .map((r, idx) => (idx === firstIdx ? { ...r, folderId: prevRuleFolder, value } : r))
            .filter((_r, idx) => !dupSet.has(idx));
        } else {
          mockOrg.rules = [...mockOrg.rules, { id: `r-${++mockRuleSeq}`, folderId: prevRuleFolder, kind, value }];
        }
      } else if (matchingIndices.length > 0) {
        mockOrg.rules = mockOrg.rules.filter((_r, idx) => !matchSet.has(idx));
      }
      const currentFolderOf = (itemId: string) => mockOrg.folders.find((x) => x.itemIDs.includes(itemId))?.id ?? null;
      const safeReverts: MovedMeetingUndo[] = [];
      for (const moved of undo.movedMeetings ?? []) {
        const exists = MOCK_SNAPSHOT.items.some((it) => it.id === moved.meetingId && !mockDeletedIds.has(it.id));
        if (!exists) continue;
        if (currentFolderOf(moved.meetingId) === targetNorm && mockOrg.filedReason[moved.meetingId] === "rule") {
          safeReverts.push(moved);
        }
      }
      for (const moved of safeReverts) {
        const prevLive = moved.previousFolderId ? f(moved.previousFolderId) : undefined;
        file(moved.meetingId, prevLive ? prevLive.id : null);
        if (prevLive && moved.previousFiledReason) {
          mockOrg.filedReason[moved.meetingId] = moved.previousFiledReason;
        }
        if (!moved.wasHandled) {
          mockAutoFiled.delete(moved.meetingId);
        }
      }
      for (const sid of undo.skippedHandledIds ?? []) {
        if (currentFolderOf(sid) === null && mockOrg.filedReason[sid] !== "rule") {
          mockAutoFiled.delete(sid);
        }
      }
      mockCompanyGraphRevision += 1;
      return { ok: true, changed: true, restoredCount: safeReverts.length };
    }
    case "org.dismissFilingSuggestion":
      mockOrg.dismissedFiling.add(String(p.meetingId ?? ""));
      return { ok: true };
    case "org.dismissRuleOffer":
      mockOrg.dismissedRuleOffers.add(String(p.companyId ?? ""));
      return { ok: true };
    case "org.dismissPersonLink":
      mockOrg.dismissedPersonLinks.add(`${String(p.companyId ?? "")}|${String(p.email ?? "")}`);
      return { ok: true };
    case "org.setSidebarOrder": {
      const section = String(p.section ?? "") as SidebarSection;
      const sort = p.sort ? (String(p.sort) as SidebarSortMode) : undefined;
      const order = Array.isArray(p.order) ? p.order.map(String) : undefined;
      mockSidebarOrder = applySidebarOrderUpdate(
        mockSidebarOrder,
        { section, sort, order },
        section === "companies"
          ? { canonicalCompanyKey: (raw) => (findMockCompanyKey(raw) ?? bareMockCompanyKey(raw)).toLowerCase() }
          : undefined,
      );
      return { ok: true, sidebarOrder: normalizeSidebarOrder(mockSidebarOrder) };
    }
  }
  return { ok: false };
}

let mockSettings: QuickSettings = { showInDock: true, launchAtLogin: true, betaUpdates: true, dictationAtBottom: true };

const MOCK_DEEP_LINK_IDS = new Set([
  "claude-code", "claude-desktop", "openclaw", "grokbot", "cursor", "codex", "chatgpt", "zed", "perplexity",
]);

const MOCK_MCP_CLIENTS: MCPClientInfo[] = ([
  ["claude-code", "Claude Code", "", true], ["claude-desktop", "Claude Desktop", "com.anthropic.claudefordesktop", true],
  ["cursor", "Cursor", "com.todesktop.230313mzl4w4u92", true], ["vscode", "VS Code", "com.microsoft.VSCode", true],
  ["chatgpt", "ChatGPT", "com.openai.codex", true], ["codex", "Codex", "", true],
  ["openclaw", "OpenClaw", "ai.openclaw.desktop", true], ["grokbot", "GrokBot", "ai.x.Grok", true],
  ["gemini-cli", "Gemini CLI", "", true], ["copilot-cli", "GitHub Copilot CLI", "", false],
  ["windsurf", "Windsurf", "com.exafunction.windsurf", true], ["cline", "Cline", "", true],
  ["antigravity", "Antigravity", "com.google.antigravity", false], ["jetbrains", "JetBrains AI Assistant", "", false, false],
  ["zed", "Zed", "dev.zed.Zed", true, false], ["amp", "Amp", "", false], ["opencode", "OpenCode", "", true], ["qwen-code", "Qwen Code", "", false],
  ["factory", "Factory Droid", "", false], ["goose", "Goose", "", false, false], ["raycast", "Raycast", "com.raycast.macos", true, false],
  ["lm-studio", "LM Studio", "", false], ["warp", "Warp", "dev.warp.Warp-Stable", false], ["perplexity", "Perplexity", "", false, false],
  ["pi", "pi", "", false], ["mistral-vibe", "Mistral Vibe", "", false, false], ["rex", "Rex", "", false],
] as [string, string, string, boolean, boolean?][]).map(([id, name, bundle, installed, auto]) => ({
  id, name, bundleIds: bundle ? [bundle] : [], installed, auto: auto !== false, configPath: null,
  manualHint: auto === false ? `Abra ${name} › Configurações › MCP, adicione um servidor e cole o comando.` : null,
  supportsDeepLink: MOCK_DEEP_LINK_IDS.has(id),
}));

const MOCK_EXE = "C:\\Users\\rafael\\AppData\\Local\\Programs\\Entrelinhas\\entrelinhas.exe";
let mockMcp: MCPStatus = {
  enabled: true,
  active: true,
  scriptPath: MOCK_EXE,
  command: `"${MOCK_EXE}" --mcp`,
  registeredClients: ["Claude Code", "Cursor", "Codex", "Claude Desktop"],
  knownClients: MOCK_MCP_CLIENTS.map((c) => c.name),
  installedClients: MOCK_MCP_CLIENTS.filter((c) => c.installed).map((c) => c.name),
  clients: MOCK_MCP_CLIENTS,
  health: "warn",
  configJson: JSON.stringify({ mcpServers: { entrelinhas: { command: MOCK_EXE, args: ["--mcp"] } } }, null, 2),
  codexToml: `[mcp_servers.entrelinhas]\ncommand = ${JSON.stringify(MOCK_EXE)}\nargs = ["--mcp"]\n`,
  claudeCliCommand: `claude mcp add -s user entrelinhas -- "${MOCK_EXE}" --mcp`,
};

const welcomeDemo = new URLSearchParams(location.search).has("welcome");

/** settings.rs hotkey_shortcuts_legend, row for row. */
function mockShortcutsLegend(f: Pick<FullSettings, "hotkeyMode" | "hotkeyTriggerLabel" | "hotkeyHoldLockEnabled" | "hotkeyDoubleTapLockEnabled" | "aiCommandsEnabled" | "commandShortcutEnabled">) {
  const key = f.hotkeyTriggerLabel;
  const rows: { id: string; action: string; prefix: string | null; keys: string[] }[] = [];
  if (f.hotkeyMode === "toggle") {
    rows.push({ id: "dictate", action: "Iniciar / parar o ditado", prefix: "Aperte", keys: [key] });
  } else {
    rows.push({ id: "dictate", action: "Segure para ditar", prefix: "Segure", keys: [key] });
    if (f.hotkeyHoldLockEnabled) rows.push({ id: "lock-space", action: "Travar mãos livres", prefix: "Segure +", keys: [key, "Espaço"] });
    if (f.hotkeyDoubleTapLockEnabled) rows.push({ id: "lock-double-tap", action: "Ligar ou desligar mãos livres", prefix: "Toque duas vezes", keys: [key] });
  }
  if (f.aiCommandsEnabled !== false && f.commandShortcutEnabled) rows.push({ id: "command", action: "Comando de voz", prefix: "Segure", keys: [key, "Shift"] });
  return rows;
}

let mockFullSettings: FullSettings = {
  showInDock: true,
  launchAtLogin: true,
  betaUpdates: true,
  dictationAtBottom: true,
  hasHardwareNotch: !isWindowsPlatform(),
  // As settings.rs sends them (hotkey_trigger_options).
  hotkeyTrigger: "rightAlt",
  hotkeyTriggerLabel: "Alt direito",
  hotkeyTriggerOptions: [
    { id: "rightAlt", label: "Alt direito (Alt Gr)" },
    { id: "rightCtrl", label: "Ctrl direito" },
    { id: "ctrlShiftSpace", label: "Ctrl + Shift + Espaço" },
    { id: "custom:19", label: "Pause" },
    { id: "custom:145", label: "Scroll Lock" },
    { id: "custom:5", label: "Mouse 4 (botão lateral, voltar)" },
    { id: "custom:6", label: "Mouse 5 (botão lateral, avançar)" },
  ],
  hotkeyMode: "hold",
  hotkeyHoldLockEnabled: true,
  hotkeyDoubleTapLockEnabled: false,
  commandShortcutEnabled: false,
  liveTranscriptPreviewEnabled: true,
  liveFieldStreamingEnabled: false,
  transcriptionLanguage: "auto",
  primedLanguages: [],
  inputDeviceUID: null,
  followSystemMicrophone: false,
  availableMics: mockMics,
  memoLiveTranscriptPreviewEnabled: true,
  saveAudioEnabled: true,
  meetingJoinPromptEnabled: true,
  meetingAutoStartEnabled: false,
  meetingAutoStopEnabled: true,
  meetingUseCalendarHints: true,
  meetingUseSelectedMicrophone: false,
  meetingSaveAudio: true,
  meetingDefaultTemplateID: "auto",
  meetingIndicatorStyle: "screenEdge",
  templates: [
    { id: "topics", name: "Tópicos" },
    { id: "default", name: "Resumo geral" },
    { id: "weekly_team_sync", name: "Reunião de equipe" },
    { id: "project", name: "Reunião de projeto" },
    { id: "one_on_one", name: "Conversa 1:1" },
    { id: "customer_discovery", name: "Conversa com cliente" },
    { id: "interview", name: "Entrevista de candidato" },
    { id: "lecture", name: "Aula ou treinamento" },
    { id: "formal", name: "Ata formal" },
    { id: "standup", name: "Daily" },
    { id: "retrospective", name: "Retrospectiva" },
  ],
  calendarAuthorized: true,
  isLoggedIn: false,
  userEmail: "rafael@vela.com.br",
  userDisplayName: "Rafael Moura",
  notchHidden: false,
  notchIdleVisible: false,
  overlayMode: "notch",
  dictationIndicatorStyle: "bottomPill",
  bottomPillLayout: "glass",
  glassPillClearGlass: false,
  glassCircleEnabled: false,
  glassCircleHideWhenIdle: false,
  isGlassCircleAtHome: true,
  labsAllIndicatorsEnabled: false,
  labsMeetingTagsEnabled: false,
  labsSmartAutoStopEnabled: false,
  glassOnlyIndicators: true,
  pinnedDisplayId: null,
  availableDisplays: mockDisplays,
  glassOrbSize: "medium",
  glassOrbTint: "clear",
  glassOrbOpacity: 1,
  glassOrbPositionX: 0.5,
  glassOrbPositionY: 0,
  recoverableDictationIssueNoticesEnabled: true,
  dictationOrbHue: 0.6,
  defaultOrbHue: 0.6,
  soundsEnabled: true,
  soundsVolume: 0.5,
  currentLevelName: "Artesão da palavra",
  currentLevelNumber: 4,
  currentLevelIndex: 3,
  totalWords: 3420,
  levelProgress: 0.6,
  wordsToNextLevel: 1580,
  levelColors: [
    { index: 0, name: "Novato", abbreviation: "RK", minWords: 0, hue: 0.6, hex: "#6B7280", unlocked: true },
    { index: 1, name: "Falante", abbreviation: "TK", minWords: 100, hue: 0.6, hex: "#3B82F6", unlocked: true },
    { index: 2, name: "Tagarela", abbreviation: "CB", minWords: 500, hue: 0.52, hex: "#06B6D4", unlocked: true },
    { index: 3, name: "Artesão da palavra", abbreviation: "WS", minWords: 1000, hue: 0.44, hex: "#10B981", unlocked: true },
    { index: 4, name: "Narrador", abbreviation: "NR", minWords: 5000, hue: 0.24, hex: "#84CC16", unlocked: false },
  ],
  hotkeyAlternateTriggers: [],
  hotkeyShortcutsLegend: mockShortcutsLegend({ hotkeyMode: "hold", hotkeyTriggerLabel: "Alt direito", hotkeyHoldLockEnabled: true, hotkeyDoubleTapLockEnabled: false, aiCommandsEnabled: true, commandShortcutEnabled: false }),
  fnFallbackReason: null,
  copyToClipboardEnabled: true,
  autoSendEnabled: false,
  pasteDeliveryMode: "auto",
  appTheme: "system",
  checkUpdates: true,
  microphoneSelection: "systemDefault",
  microphonePriorityUIDs: ["BuiltInMicrophoneDevice", "usb-podmic"],
  microphoneDeviceNames: { BuiltInMicrophoneDevice: "Microfone (Realtek(R) Audio)", "usb-podmic": "Røde PodMic USB" },
  resolvedInputDeviceName: "Microfone (Realtek(R) Audio)",
  inputRoutingMessage: null,
  isLidClosed: false,
  pauseMediaWhileRecording: false,
  duckSystemAudioWhileRecording: true,
  lowLatencyMode: false,
  hotMicEnabled: false,
  hotWord: "Ei, Entrelinhas",
  autoPunctuationEnabled: true,
  removeFillersEnabled: true,
  removeFalseStartsEnabled: true,
  itnEnabled: true,
  bulletPointsEnabled: true,
  vocabularyBoostEnabled: true,
  polishLevelChat: "clean",
  polishLevelEmail: "polished",
  polishLevelOther: "clean",
  dictationFinishingMode: "balanced",
  selectionTransformEnabled: true,
  emailSignoffName: "Rafael",
  emailSignatureEnabled: false,
  cloudPersonalizationExamplesEnabled: false,
  meetingRecordingEnabled: true,
  meetingSummarizationEnabled: true,
  meetingSummaryStyle: "standard",
  meetingEnhancementMode: "automatic",
  meetingAutoOpenEnhancedNotes: false,
  meetingAutoOpenFloatingNotes: false,
  meetingVoiceprintLearningEnabled: true,
  meetingWebhookEnabled: false,
  meetingWebhookURL: "",
  meetingWebhookSecret: "",
  peopleGravatarLookupEnabled: true,
  selfEmails: ["rafael@vela.com.br"],
  detectedSelfEmails: ["rafael@vela.com.br"],
  sidebarHiddenShortcuts: [],
  historyRetentionDays: 90,
  contextMetadataEnabled: true,
  ambientContextEnabled: true,
  hipaaMode: false,
  localOnlyMode: mockStartsLocal,
  crashDiagnosticsEnabled: true,
  analyticsEnabled: true,
  extendedTelemetryEnabled: false,
  localAPIEnabled: false,
  localAPIPort: 19222,
  localAPIRunning: false,
  autoLearnVocabularyEnabled: true,
  aiCommandsEnabled: true,
  aiCommandDefaultBotId: "claude-code",
  aiCommandDefaultFolder: "~/Code/resonant",
  aiCommandFolderBindings: [
    { id: "bind-1", folderPath: "~/Code/resonant", botId: "claude-code" },
    { id: "bind-2", folderPath: "~/Code/ops-agent", botId: "openclaw" },
  ],
  aiCommandReplyMode: "adaptive",
  // ?welcome in dev: a young vault with every welcome card showing.
  welcomeCardsDismissed: welcomeDemo ? [] : ["home", "vault", "folders", "companies", "people", "tags"],
};

let mockSmartLinks: SmartLinkDTO[] = [
  { id: "sl-1", trigger: "booking link", url: "https://cal.com/rafael-moura", label: "Agenda", isEnabled: true },
];

const mockWebhookSecrets = new Map<string, string>();
const mockWebhookHeaders = new Map<string, Record<string, string>>();
let mockCommandWebhooks: CommandWebhookDTO[] = [];
let mockPairingSession: { sessionId: string; nonce: string; preset: CommandWebhookPreset; callbackUrl: string; deepLinkUrl: string } | null = null;
let mockPendingPairing: { payload: CommandPairingPayload; secret?: string } | null = null;
let mockClipboardText = "";

const maskMockSecret = (secret: string | undefined): string | null => {
  const t = (secret ?? "").trim();
  if (!t) return null;
  if (t.length <= 8) return "••••";
  return `${t.slice(0, 4)}…${t.slice(-4)}`;
};

const hydrateMockWebhooks = (): CommandWebhookDTO[] =>
  mockCommandWebhooks.map((w) => {
    const sec = mockWebhookSecrets.get(w.id);
    const headerNames = Object.keys(mockWebhookHeaders.get(w.id) ?? {}).sort();
    return {
      ...w,
      extraHeaderNames: headerNames,
      hasSecret: Boolean(sec?.trim()),
      secretHint: maskMockSecret(sec),
    };
  });

let mockPersonalization: PersonalizationStatus = {
  disclosureLocalMemory: "O que o Entrelinhas aprende fica neste computador. A limpeza na nuvem pode usar suas preferências de escrita sem enviar trechos das correções.",
  disclosureCloudExamples: "As correções ficam neste computador. Ligado, a limpeza na nuvem pode enviar até três trechos de correções anteriores, com remoção automática limitada de dados pessoais.",
  disclosureDeviceConsent: "Vale só para este computador e é desligado quando o Modo HIPAA é ativado.",
  disclosureHipaaDisabled: "Indisponível com o Modo HIPAA ligado.",
  debugDiagnosticsAvailable: true,
  hipaaMode: false,
  cloudExamplesEnabled: false,
  effectiveCloudExamplesEnabled: false,
  eligibleTermsCount: 4,
  eligibleHabitsCount: 2,
  eligibleFormattingCount: 1,
  correctionEventsCount: 18,
  outcomeStatusText: "18 entregas acompanhadas",
  outcomesCoverageText: "16 / 18 (89%)",
  outcomesNoEditText: "14 / 16 (88%)",
  entities: [
    { id: "ent-1", value: "Nordfrete", type: "customTerm", scope: "global", confidence: 0.94, positiveCount: 6, negativeCount: 0, isUserPinned: true, isSuppressed: false, eligibility: "recognition_eligible" },
  ],
  formatPreferences: [
    { id: "fp-1", category: "list_style", scope: "email", preferredValue: "Em tópicos", confidence: 0.85, positiveCount: 4, negativeCount: 0, isSuppressed: false, eligibility: "formatter_eligible" },
  ],
  styles: [
    { id: "st-1", scope: "chat", evidenceCount: 9, summary: "Saudações em minúsculas, sem ponto final" },
  ],
};

let mockTemplates: MeetingTemplateDTO[] = [
  { id: "topics", name: "Tópicos", summary: "Um título para cada assunto, as decisões e, no fim, os próximos passos. Serve para quase tudo.", iconName: "list.bullet.indent", isBuiltIn: true, sections: [{ id: "topics", title: "Discussão", guidance: "Um título por assunto, com o nome do assunto. Cada tópico começa com uma abertura em negrito; detalhes aninhados; cite [MM:SS].", kind: "topics" }, { id: "decisions", title: "Decisões", guidance: "O que ficou decidido ou combinado, numa frase por decisão.", kind: "decisions" }, { id: "next_steps", title: "Próximos passos", guidance: "Tarefas como - [ ] com responsável e prazo.", kind: "actionItems" }] },
  { id: "default", name: "Resumo geral", summary: "Curto e direto: pontos principais, decisões e próximos passos.", iconName: "doc.text.fill", isBuiltIn: true, sections: [{ id: "key_points", title: "Pontos principais", guidance: "Assuntos, prós e contras, números e contexto discutidos.", kind: "keyPoints" }, { id: "decisions", title: "Decisões", guidance: "Acordos, aprovações e escolhas finais.", kind: "decisions" }, { id: "next_steps", title: "Próximos passos", guidance: "Tarefas concretas com responsável e prazo.", kind: "actionItems" }] },
  { id: "weekly_team_sync", name: "Reunião de equipe", summary: "Destaques, decisões, o que ficou em aberto e quem faz o quê.", iconName: "rectangle.3.group.fill", isBuiltIn: true, sections: [{ id: "highlights", title: "Números e destaques", guidance: "Andamento das frentes, entregas e números apresentados.", kind: "keyPoints" }, { id: "decisions", title: "Decisões", guidance: "Prioridades, mudanças de escopo e escolhas resolvidas.", kind: "decisions" }, { id: "questions", title: "Em aberto", guidance: "Itens que precisam de resposta depois ou de acompanhamento.", kind: "questions" }, { id: "next_steps", title: "Tarefas", guidance: "Ações atribuídas, com responsáveis.", kind: "actionItems" }] },
  { id: "project", name: "Reunião de projeto", summary: "Andamento, decisões, riscos e prazos, com os responsáveis.", iconName: "calendar.badge.clock", isBuiltIn: true, sections: [{ id: "progress", title: "Andamento", guidance: "Por frente ou entrega: o que foi feito, o que está em curso e o que atrasou, com datas e números.", kind: "keyPoints" }, { id: "decisions", title: "Decisões", guidance: "Escolhas de escopo, prazo, custo ou solução, com o motivo quando dito.", kind: "decisions" }, { id: "risks", title: "Riscos e pendências", guidance: "O que pode atrasar, do que depende e o que falta definir.", kind: "blockers" }, { id: "next_steps", title: "Próximos passos", guidance: "Tarefas com responsável e prazo.", kind: "actionItems" }] },
  { id: "one_on_one", name: "Conversa 1:1", summary: "Entre duas pessoas: prioridades, andamento, bloqueios e combinados.", iconName: "person.2.fill", isBuiltIn: true, sections: [{ id: "top_of_mind", title: "Em primeiro lugar", guidance: "O que pareceu mais urgente ou importante para cada um.", kind: "overview" }, { id: "progress", title: "Andamento e conquistas", guidance: "Projetos que avançaram e conquistas recentes.", kind: "keyPoints" }, { id: "blockers", title: "Bloqueios e ajuda", guidance: "Obstáculos, falta de tempo ou ajuda pedida.", kind: "blockers" }, { id: "next_steps", title: "Combinados", guidance: "Compromissos e assuntos para a próxima conversa.", kind: "actionItems" }] },
  { id: "customer_discovery", name: "Conversa com cliente", summary: "O que o cliente precisa, o que pediu, as dúvidas dele e os próximos passos.", iconName: "bubble.left.and.text.bubble.right.fill", isBuiltIn: true, sections: [{ id: "context", title: "Contexto do cliente", guidance: "Como trabalha hoje, ferramentas, tamanho da equipe e objetivos.", kind: "overview" }, { id: "pain_points", title: "Necessidades e pedidos", guidance: "Problemas contados, o que pediu e a reação a preço e prazo, com as palavras do cliente quando ajudarem.", kind: "keyPoints" }, { id: "questions", title: "Dúvidas e preocupações", guidance: "Perguntas e ressalvas sobre preço, contrato, segurança ou parte técnica, e o que foi respondido.", kind: "questions" }, { id: "next_steps", title: "Próximos passos", guidance: "Materiais a enviar, testes ou a próxima conversa.", kind: "actionItems" }] },
  { id: "interview", name: "Entrevista de candidato", summary: "O que a pessoa contou e perguntou. A avaliação fica com você.", iconName: "person.text.rectangle.fill", isBuiltIn: true, sections: [{ id: "background", title: "Trajetória", guidance: "Experiência, formação e momento atual, como a pessoa contou.", kind: "overview" }, { id: "answers", title: "Respostas e exemplos", guidance: "O que foi perguntado e o que a pessoa respondeu, com os exemplos concretos. Não avalie a pessoa nem diga se ela serve para a vaga.", kind: "keyPoints" }, { id: "questions", title: "Perguntas da pessoa", guidance: "O que ela quis saber sobre a vaga e a empresa, e o que foi respondido.", kind: "questions" }, { id: "next_steps", title: "Combinados", guidance: "Próxima etapa, prazos e o que cada lado ficou de enviar.", kind: "actionItems" }] },
  { id: "lecture", name: "Aula ou treinamento", summary: "O conteúdo por assunto, as perguntas e o que ficou para estudar.", iconName: "book.fill", isBuiltIn: true, sections: [{ id: "content", title: "Conteúdo", guidance: "Um título por assunto, com o nome do assunto. Explique os conceitos com clareza, com as definições e os exemplos dados; cite [MM:SS].", kind: "topics" }, { id: "questions", title: "Perguntas e respostas", guidance: "O que foi perguntado e a resposta dada.", kind: "questions" }, { id: "study", title: "Para estudar depois", guidance: "Leituras, materiais, exercícios, provas e datas citados.", kind: "custom" }] },
  { id: "formal", name: "Ata formal", summary: "Para condomínio, conselho ou associação: pauta, deliberações e votações. Revise antes de assinar.", iconName: "building.columns.fill", isBuiltIn: true, sections: [{ id: "opening", title: "Abertura", guidance: "Data, local, quem presidiu e secretariou, presentes e quórum, só o que foi dito.", kind: "overview" }, { id: "agenda", title: "Pauta e discussão", guidance: "Cada item da pauta, na ordem, com o que foi apresentado e quem se manifestou. Linguagem formal e impessoal.", kind: "keyPoints" }, { id: "decisions", title: "Deliberações", guidance: "O que foi aprovado, rejeitado ou adiado, com o resultado da votação quando dito.", kind: "decisions" }, { id: "next_steps", title: "Encaminhamentos", guidance: "O que fazer a partir das deliberações, com responsável e prazo.", kind: "actionItems" }] },
  { id: "standup", name: "Daily", summary: "O dia de cada pessoa, o que travou e o que fazer hoje.", iconName: "bolt.fill", isBuiltIn: true, sections: [{ id: "updates", title: "Por pessoa", guidance: "Um tópico por pessoa, com o nome em negrito: o que concluiu e no que está trabalhando.", kind: "keyPoints" }, { id: "blockers", title: "Bloqueios e riscos", guidance: "Dependências, atrasos ou problemas que precisam de atenção.", kind: "blockers" }, { id: "next_steps", title: "Ações de hoje", guidance: "Tarefas para destravar o trabalho, com responsáveis, para hoje.", kind: "actionItems" }] },
  { id: "retrospective", name: "Retrospectiva", summary: "O que deu certo, o que atrapalhou e o que mudar no próximo ciclo.", iconName: "arrow.triangle.2.circlepath", isBuiltIn: true, sections: [{ id: "went_well", title: "O que deu certo", guidance: "Práticas, colaboração e entregas para repetir.", kind: "keyPoints" }, { id: "slowed_down", title: "O que atrapalhou", guidance: "Gargalos, surpresas e atritos que se repetem.", kind: "blockers" }, { id: "decisions", title: "Causas e acordos", guidance: "Conclusões em comum sobre o que precisa mudar.", kind: "decisions" }, { id: "experiments", title: "O que mudar", guidance: "Mudanças práticas para o próximo ciclo, com responsável.", kind: "actionItems" }] },
];

// Mirrors native semantics: clearing empties the index and bumps the workspace
// generation; resume/rebuild re-indexes the retained sources. Nil optionals are
// omitted (not null), as Swift's synthesized Encodable does.
const mockMemoryIndexed: Omit<MemoryStatus, "workspaceGeneration" | "lastReconciledAt"> = {
  state: "ready",
  schemaVersion: 1,
  extractorVersion: 1,
  countsBySourceType: { meeting: 12, dictation: 48, memo: 3, total: 63 },
  chunkCount: 410,
  mentionCount: 96,
  claimCounts: { total: 14, open: 6, drifting: 2, completed: 6 },
  coverageMode: "deterministic_only",
  dismissedCommitmentCount: 0,
};
let mockMemory: MemoryStatus = {
  ...mockMemoryIndexed,
  workspaceGeneration: 1,
  lastReconciledAt: new Date().toISOString(),
};

let mockExcluded: PrivacyExcludedApps = {
  excluded: [{ bundleId: "com.1password.1password", name: "1Password" }],
  runningApps: [{ bundleId: "com.tinyspeck.slackmacgap", name: "Slack" }],
};

let mockLocalSync: LocalSyncStatus = {
  enabled: true,
  isRunning: true,
  serviceName: "Entrelinhas Mac (mac-dev-)",
  listeningPort: 51234,
  pairedDevices: [],
  activePairing: null,
  lastSyncedAt: null,
  lastSummary: null,
  lastError: null,
  pendingTranscriptions: 0,
  isTranscribingMobileAudio: false,
};

let mockAppleNotes: AppleNotesStatus = {
  enabled: false,
  folderName: "Entrelinhas Meetings",
  accountName: "",
  includeTranscript: true,
  availableAccounts: ["iCloud", "On My Mac"],
  permissionStatus: "authorized",
  isSyncing: false,
  progressCompleted: 0,
  progressTotal: 0,
  syncedCount: 0,
  totalCount: MOCK_SNAPSHOT.counts.meeting,
  lastSyncedAt: null,
  lastSummary: null,
  lastError: null,
};
const mockAppleNotesSyncedIds = new Set<string>();

let mockVoiceStatus: VoiceProfileStatus = {
  hasVoiceProfile: false,
  isRecording: false,
  isSaving: false,
  level: 0,
  elapsed: 0,
  progress: 0,
  canStopAndSave: false,
  minimumDuration: 4,
  errorMessage: null,
  voiceprintCount: 0,
  isVaultCorrupt: false,
  learningEnabled: false,
  saveAudioEnabled: true,
  speakerModelReady: true,
  selectedInputDeviceAvailable: true,
};

// Onboarding scenarios for the browser preview (?view=onboarding&…):
//   onbStep=welcome|permissions|local|practice|done   onbPerms=missing|mic|granted
//   onbModel=ready|downloading|loading|error|missing
//   onbPractice=idle|recording|finishing|transcribed|delivered|already|failed|micfail|timeout|fn
// `platform=win` gives the Windows shape (mic only, Alt direito).
const onbQ = new URLSearchParams(location.search);
// The platform the page detects (Windows in the preview; Mac in jsdom tests, like the copy).
const onbWin = isWindowsPlatform();

function seedOnboarding(): OnboardingSnapshot {
  const step = (onbQ.get("onbStep") ?? "welcome");
  const permsMode = onbQ.get("onbPerms") ?? "granted";
  const modelMode = onbQ.get("onbModel") ?? "ready";
  const practice = onbQ.get("onbPractice") ?? "idle";
  const micOk = permsMode !== "missing";
  const axOk = onbWin || permsMode === "granted";
  const snap: OnboardingSnapshot = {
    step,
    stepIndex: ["welcome", "permissions", "local", "practice", "done"].indexOf(step),
    totalSteps: 5,
    triggerKey: onbWin ? "rightAlt" : "fn",
    triggerKeyLabel: onbWin ? "Alt direito" : "FN / Globe",
    triggerShortName: onbWin ? "Alt" : "fn",
    hotkeyMode: "hold",
    triggerOptions: onbWin
      ? [{ id: "rightAlt", label: "Alt direito (Alt Gr)" }, { id: "rightCtrl", label: "Ctrl direito" }, { id: "ctrlShiftSpace", label: "Ctrl + Shift + Espaço" }, { id: "custom:5", label: "Mouse 4 (botão lateral, voltar)" }]
      : [{ id: "fn", label: "FN / Globe" }, { id: "rightOption", label: "Right Option" }, { id: "custom:54", label: "Right Command" }],
    fnFallbackReason: practice === "fn" && !onbWin ? "FN is mapped to the emoji picker on this Mac, so presses may not reach Entrelinhas." : null,
    selectedMic: "automatic",
    availableMics: onbWin && !micOk ? [] : mockMics,
    permissions: {
      microphone: micOk, microphoneNotDetermined: !micOk && !onbWin,
      accessibility: axOk, accessibilityPromptFired: false,
      inputMonitoring: onbWin, inputMonitoringPromptFired: false,
      allGranted: micOk && axOk && onbWin,
    },
    model: {
      id: "cohere-transcribe-2-nano-q8", displayName: "Cohere Transcribe 2 Nano",
      ready: modelMode === "ready",
      isDownloading: modelMode === "downloading",
      progress: modelMode === "downloading" ? 0.42 : modelMode === "ready" ? 1 : 0,
      statusText: modelMode === "downloading" ? "Baixando o Cohere Transcribe 2 Nano…" : modelMode === "loading" ? "Carregando o modelo…" : null,
      error: modelMode === "error" ? "O download foi interrompido. Confira a sua conexão." : null,
    },
    isRecording: practice === "recording",
    isFinishingCapture: practice === "finishing",
    practiceOutcome: practice === "transcribed" || practice === "delivered" ? "transcribed" : practice === "already" ? "already_activated" : null,
    practicePreview: practice === "transcribed" || practice === "delivered" ? "Testando o Entrelinhas: é muito mais rápido do que digitar." : null,
    deliveredAppName: practice === "delivered" ? "Bloco de Notas" : null,
    failedAttempts: practice === "failed" || practice === "micfail" ? 2 : 0,
    lastFailureWasMicrophoneStart: practice === "micfail",
    skipReason: modelMode === "error" ? "model_error" : practice === "failed" || practice === "micfail" ? "attempt_failed" : practice === "timeout" ? "timeout" : null,
    canContinuePractice: false,
    showsMicrophonePicker: true,
    detectedAgentClients: ["Claude Code", "Cursor"],
    agentAccessEnabled: true,
    localOnly: mockStartsLocal,
  };
  return withOnboardingGate(snap);
}

/** The native gate (OnboardingPracticeGate / onboarding_gate): continue once resolved. */
function withOnboardingGate(snap: OnboardingSnapshot): OnboardingSnapshot {
  const resolved = snap.practiceOutcome !== null;
  return {
    ...snap,
    stepIndex: Math.max(0, ["welcome", "permissions", "local", "practice", "done"].indexOf(snap.step)),
    canContinuePractice: resolved,
    showsMicrophonePicker: !resolved,
    skipReason: resolved ? null : snap.skipReason,
    permissions: { ...snap.permissions, allGranted: snap.permissions.microphone && snap.permissions.accessibility && snap.permissions.inputMonitoring },
  };
}

let mockOnboarding: OnboardingSnapshot = seedOnboarding();

function setOnboarding(next: OnboardingSnapshot) {
  mockOnboarding = withOnboardingGate(next);
  window.__resonantPush?.("onboarding.changed", mockOnboarding);
  return mockOnboarding;
}

// ── local speech models ─────────────────────────────────────────────────
// Mirrors models/catalog.rs. `?modelError` seeds a failed download so
// the error state can be designed; downloads run on a timer and push
// models.changed like the app does.

const MB = 1_000_000;
const sizeLabel = (bytes: number) => (bytes <= 0 ? "Embutido" : bytes >= 1_000 * MB ? `~${(bytes / (1_000 * MB)).toFixed(1).replace(".", ",")} GB` : `~${Math.round(bytes / MB)} MB`);
const LANGS_COHERE_2_14 = ["ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh"];

const dictationModel = (
  id: string,
  displayName: string,
  description: string,
  bytes: number,
  languages: string[],
  downloaded: boolean,
  url: string,
  maker: string
) => ({
  id, displayName, description, sizeBytes: bytes, sizeLabel: sizeLabel(bytes),
  isActive: false, isDownloaded: downloaded, isLoaded: false, isDownloading: false,
  downloadProgress: downloaded ? 1 : 0, statusText: null, error: null as string | null,
  modelUrl: url, supportedLanguageCount: languages.length, supportsAutoLanguage: languages.length > 1,
  maker, supportedLanguages: languages,
});

const mockModelError = new URLSearchParams(location.search).has("modelError");
const mockModelDownloading = new URLSearchParams(location.search).get("modelDownloading");

// As models/catalog.rs ships it on Windows: two dictation models, one meeting backend.
let mockModels: ModelsSnapshot = {
  activeDictationModelId: "cohere-transcribe-2-nano-q8",
  isDictationBusy: false,
  dictation: [
    dictationModel("cohere-transcribe-2-nano-q8", "Cohere Transcribe 2 Nano", "O do ditado: o mais rápido e preciso no teste com falas curtas em português, espanhol e inglês. Detecta o idioma sozinho · ~530 MB", 528 * MB, LANGS_COHERE_2_14, true, "https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano", "cohere"),
    dictationModel("cohere-transcribe-2-q8", "Cohere Transcribe 2", "O das reuniões: o mais preciso dos locais, inclusive com idiomas misturados. Mais lento no ditado · ~2,4 GB", 2_352 * MB, LANGS_COHERE_2_14, true, "https://huggingface.co/CohereLabs/cohere-transcribe-2.0", "cohere"),
  ].map((m) => (m.id === "cohere-transcribe-2-nano-q8" ? { ...m, isActive: true, isLoaded: true } : m))
    // ?modelDownloading=<id> shows that model mid-download.
    .map((m) => (m.id === mockModelDownloading ? { ...m, isDownloaded: false, isDownloading: true, downloadProgress: 0.13, statusText: "Baixando o modelo…" } : m)),
  activeMeetingBackendId: mockGraphics === "none" ? "cohere2Nano" : "cohere2",
  isMeetingRecording: false,
  isMeetingDownloading: false,
  meeting: [
    { id: "cohere2", displayName: "Cohere Transcribe 2", description: "O mais preciso dos locais no teste em português, espanhol e inglês, inclusive misturados. Detecta o idioma sozinho.", sizeLabel: "~2,4 GB", isActive: mockGraphics !== "none", isDefault: mockGraphics !== "none", isDownloaded: true, isDownloading: false, downloadProgress: 1, sharesMemory: false, unavailableReason: null, note: null, error: null, maker: "cohere", supportedLanguages: LANGS_COHERE_2_14 },
    { id: "cohere2Nano", displayName: "Cohere Transcribe 2 Nano", description: "O mesmo modelo do ditado: bem mais leve, para computadores sem uma boa placa de vídeo. Erra um pouco mais.", sizeLabel: "~528 MB", isActive: mockGraphics === "none", isDefault: mockGraphics === "none", isDownloaded: true, isDownloading: false, downloadProgress: 1, sharesMemory: true, unavailableReason: null, note: null, error: null, maker: "cohere", supportedLanguages: LANGS_COHERE_2_14 },
  ],
  speakers: [
    { id: "room", displayName: "Modelo de participantes presenciais", description: "Separa quem fala, ao vivo, em reuniões presenciais (modo sala).", sizeLabel: "~400 MB", isDownloaded: true, isDownloading: false, downloadProgress: 1, error: null },
    { id: "recording", displayName: "Modelo de participantes para chamadas e gravações", description: "NVIDIA Nemotron 3. Separa até 8 participantes em chamadas e gravações importadas.", sizeLabel: "~400 MB", isDownloaded: false, isDownloading: false, downloadProgress: 0, error: mockModelError ? "O download parou (a conexão caiu)." : null },
    { id: "offline", displayName: "Reconhecimento avançado de participantes e vozes", description: "Sortformer v3 + impressões de voz. Separa bem quem fala no Zoom, Teams, Meet e em áudio importado.", sizeLabel: "~400 MB", isDownloaded: false, isDownloading: false, downloadProgress: 0, error: null },
  ],
};

// `?noModels` is a computer that has just installed Entrelinhas: nothing downloaded yet.
if (new URLSearchParams(location.search).has("noModels")) {
  const gone = { isDownloaded: false, isDownloading: false, downloadProgress: 0, error: null };
  mockModels = {
    ...mockModels,
    dictation: mockModels.dictation.map((m) => ({ ...m, ...gone, isLoaded: false })),
    meeting: mockModels.meeting.map((m) => ({ ...m, ...gone })),
    speakers: mockModels.speakers.map((m) => ({ ...m, ...gone })),
  };
}

function pushModels(next: ModelsSnapshot) {
  mockModels = next;
  window.__resonantPush?.("models.changed", mockModels);
}

/** Runs a fake download, pushing progress like the app does. */
async function simulateDownload(onStep: (progress: number, phase: "download" | "load") => void, onDone: () => void) {
  const steps = 16;
  for (let i = 1; i <= steps; i++) {
    await new Promise((r) => setTimeout(r, Number(new URLSearchParams(location.search).get("slow") ?? 260)));
    onStep(Math.min(1, i / steps), i >= steps - 2 ? "load" : "download");
  }
  onDone();
}

function mockModelsCall(method: string, id: string): ModelsSnapshot {
  const m = mockModels;
  switch (method) {
    case "models.selectDictation": {
      if (m.isDictationBusy) throw new Error("Espere o download do modelo terminar antes de trocar.");
      pushModels({
        ...m,
        activeDictationModelId: id,
        dictation: m.dictation.map((d) => ({ ...d, isActive: d.id === id, isLoaded: d.id === id && d.isDownloaded, error: null })),
      });
      return mockModels;
    }
    case "models.downloadDictation": {
      if (m.isDictationBusy) throw new Error("Another speech model is already downloading.");
      const patch = (fn: (d: ModelsSnapshot["dictation"][number]) => Partial<ModelsSnapshot["dictation"][number]>, busy: boolean) =>
        pushModels({ ...mockModels, isDictationBusy: busy, dictation: mockModels.dictation.map((d) => (d.id === id ? { ...d, ...fn(d) } : d)) });
      mockModels = {
        ...m,
        activeDictationModelId: id,
        isDictationBusy: true,
        dictation: m.dictation.map((d) => ({ ...d, isActive: d.id === id, isLoaded: false, error: null, ...(d.id === id ? { isDownloading: true, downloadProgress: 0, statusText: "Starting download…" } : {}) })),
      };
      void simulateDownload(
        (p, phase) => patch((d) => ({
          downloadProgress: p,
          statusText: phase === "load" ? "Carregando na memória…" : `Downloading · ${Math.round((d.sizeBytes * p) / MB).toLocaleString()} of ${Math.round(d.sizeBytes / MB).toLocaleString()} MB`,
        }), true),
        () => patch(() => ({ isDownloading: false, isDownloaded: true, isLoaded: true, downloadProgress: 1, statusText: null }), false),
      );
      return mockModels;
    }
    case "models.deleteDictation": {
      if (m.isDictationBusy) throw new Error("Espere o download do modelo terminar antes de apagar os arquivos.");
      pushModels({ ...m, dictation: m.dictation.map((d) => (d.id === id ? { ...d, isDownloaded: false, isLoaded: false, downloadProgress: 0 } : d)) });
      return mockModels;
    }
    case "models.selectMeeting": {
      if (m.isMeetingRecording) throw new Error("Pare a gravação da reunião antes de trocar o modelo de transcrição.");
      if (m.isMeetingDownloading) throw new Error("Espere o download do modelo de reunião terminar.");
      pushModels({ ...m, activeMeetingBackendId: id, meeting: m.meeting.map((x) => ({ ...x, isActive: x.id === id, error: null })) });
      return mockModels;
    }
    case "models.downloadMeeting": {
      if (m.isMeetingDownloading) throw new Error("Another meeting model is already downloading.");
      const patch = (fields: Partial<ModelsSnapshot["meeting"][number]>, busy: boolean) =>
        pushModels({ ...mockModels, isMeetingDownloading: busy, meeting: mockModels.meeting.map((x) => (x.id === id ? { ...x, ...fields } : x)) });
      mockModels = { ...m, isMeetingDownloading: true, meeting: m.meeting.map((x) => (x.id === id ? { ...x, isDownloading: true, downloadProgress: 0, error: null } : x)) };
      void simulateDownload((p) => patch({ downloadProgress: p }, true), () => patch({ isDownloading: false, isDownloaded: true, downloadProgress: 1 }, false));
      return mockModels;
    }
    case "models.downloadSpeaker": {
      const patch = (fields: Partial<ModelsSnapshot["speakers"][number]>) =>
        pushModels({ ...mockModels, speakers: mockModels.speakers.map((x) => (x.id === id ? { ...x, ...fields } : x)) });
      mockModels = { ...m, speakers: m.speakers.map((x) => (x.id === id ? { ...x, isDownloading: true, downloadProgress: 0, error: null } : x)) };
      void simulateDownload((p) => patch({ downloadProgress: p }), () => patch({ isDownloading: false, isDownloaded: true, downloadProgress: 1 }));
      return mockModels;
    }
    case "models.ensureSpeakers": {
      pushModels({
        ...m,
        speakers: m.speakers.map((x) => ({ ...x, isDownloading: false, isDownloaded: true, downloadProgress: 1, error: null })),
      });
      return mockModels;
    }
    default:
      return m;
  }
}

let mockDictionary: DictionaryEntry[] = [
  { id: "d1", spoken: "entrelinhas", written: "Entrelinhas", autoLearned: false },
  { id: "d2", spoken: "nord frete", written: "Nordfrete", autoLearned: false },
  { id: "d3", spoken: "tê eme esse", written: "TMS", autoLearned: true },
];

// ── AI & Processing ─────────────────────────────────────────────────────
// Mirrors AIEngineResolver.resolve and AIEngineService.testConfiguration so
// the Settings page and Ask behave like the app. Query flags for states:
//   ?aiApple=0   Apple Intelligence unavailable on this Mac
//   ?aiLocal=1   Ollama already running with models
//   ?aiCli=0     no Claude Code / Codex CLI on PATH (aiCli=claude|codex: only that one)
//   ?aiKey=1     a BYOK key is already saved
//   ?aiMode=byok etc. start in that mode; ?aiCliAuto=1 opts the CLI into Auto

const BYOK_META: Record<AIBYOKProvider, { name: string; model: string; base: string }> = {
  anthropic: { name: "Anthropic", model: "claude-sonnet-4-5", base: "https://api.anthropic.com/v1/messages" },
  openai: { name: "OpenAI", model: "gpt-4.1-mini", base: "https://api.openai.com/v1" },
  gemini: { name: "Google Gemini", model: "gemini-2.5-flash", base: "https://generativelanguage.googleapis.com/v1beta/openai" },
  openrouter: { name: "OpenRouter", model: "anthropic/claude-sonnet-4.5", base: "https://openrouter.ai/api/v1" },
  custom: { name: "Custom (OpenAI-compatible)", model: "", base: "" },
};
const LOCAL_META = {
  entrelinhas: { name: "Entrelinhas", url: "http://127.0.0.1:11434/v1", model: "", models: [] },
  ollama: { name: "Ollama", url: "http://127.0.0.1:11434/v1", model: "llama3.2", models: ["llama3.2", "qwen2.5:7b", "gemma3:4b", "mistral-nemo"] },
  lm_studio: { name: "LM Studio", url: "http://127.0.0.1:1234/v1", model: "local-model", models: ["qwen2.5-7b-instruct", "llama-3.2-3b-instruct"] },
  custom: { name: "Custom (OpenAI-compatible)", url: "http://127.0.0.1:8080/v1", model: "local-model", models: ["local-model"] },
} as const;
// The Entrelinhas' own AI. `?aiBuiltin=12b` starts with that model downloaded; `?aiMem=16` sets the memory.
const BUILTIN_MODELS = [
  { id: "12b", name: "Gemma 4 12B", description: "A melhor ata local: acerta quem é quem e não inventa tarefas. Para PCs com 24 GB de memória ou mais e uma boa placa de vídeo.", sizeBytes: 7_298_793_216 },
  { id: "e4b", name: "Gemma 4 E4B", description: "Mais leve, boa em português e inglês; erra mais os nomes em espanhol. Para PCs com 12 a 24 GB, ou sem uma boa placa de vídeo.", sizeBytes: 5_154_941_280 },
];
let mockBuiltinInstalling: { id: string; doneBytes: number; totalBytes: number } | null = null;
let mockBuiltinTimer: ReturnType<typeof setInterval> | undefined;
const paramId = (p: unknown): string => (typeof p === "object" && p !== null && "id" in p && typeof p.id === "string" ? p.id : "");
const ALL_CLIS = [
  { id: "claude", name: "Claude Code", path: "C:\\Users\\rafael\\.local\\bin\\claude.exe" },
  { id: "codex", name: "Codex CLI", path: "C:\\Users\\rafael\\AppData\\Roaming\\npm\\codex.cmd" },
  { id: "gemini", name: "Gemini CLI", path: "C:\\Users\\rafael\\AppData\\Roaming\\npm\\gemini.cmd" },
];
const aiQ = new URLSearchParams(location.search);
const aiCliFlag = aiQ.get("aiCli");
const mockAI = {
  mode: (aiQ.get("aiMode") ?? "auto") as AIStatus["mode"],
  dictationCleanupEnabled: true,
  useCLIInAuto: aiQ.get("aiCliAuto") !== "0",
  // Windows has no Apple Intelligence; `?aiApple=1` shows the Mac shape.
  appleAvailable: aiQ.get("aiApple") === "1",
  appleReason: "A Apple Intelligence só existe no Mac.",
  byokProvider: "anthropic" as AIBYOKProvider,
  byokModel: "",
  byokBaseUrl: "",
  byokKeys: {
    anthropic: aiQ.get("aiKey") === "1" ? "sk-ant-api03-demo-7Fq2" : "",
    openai: "",
    gemini: "",
    openrouter: "",
    custom: "",
  } as Record<AIBYOKProvider, string>,
  localPreset: "ollama" as keyof typeof LOCAL_META,
  localUrl: LOCAL_META.ollama.url as string,
  localModel: "",
  localKey: "",
  // Ollama "starts" the first time you test or refresh, so the resolution visibly moves.
  localRunning: aiQ.get("aiLocal") === "1",
  builtinModel: "",
  builtinInstalled: new Set<string>((aiQ.get("aiBuiltin") ?? "").split(",").filter(Boolean)),
  memoryGb: Number(aiQ.get("aiMem") ?? 32),
  preferredCLI: "auto" as AIStatus["cli"]["preferred"],
  clis: aiCliFlag === "0"
    ? []
    : aiCliFlag && ["claude", "codex", "gemini"].includes(aiCliFlag)
      ? ALL_CLIS.filter((c) => c.id === aiCliFlag)
      : ALL_CLIS,
};
const maskKey = (k: string) => { const t = k.trim(); return !t ? null : t.length <= 8 ? "••••" : `${t.slice(0, 4)}…${t.slice(-4)}`; };
function isAllowedMockEndpointURL(raw: string): boolean {
  const t = raw.trim();
  if (!t) return false;
  try {
    const u = new URL(t);
    if (u.username || u.password || u.search || u.hash) return false;
    const host = u.hostname.toLowerCase();
    if (host === "localhost" || host === "127.0.0.1" || host === "::1" || host === "[::1]") {
      return u.protocol === "http:" || u.protocol === "https:";
    }
    return u.protocol === "https:";
  } catch {
    return false;
  }
}
function endpointOrigin(raw: string): string | null {
  if (!isAllowedMockEndpointURL(raw)) return null;
  const u = new URL(raw.trim());
  const port = u.port || (u.protocol === "https:" ? "443" : "80");
  return `${u.protocol}//${u.hostname.toLowerCase()}:${port}`;
}

function mockSelectedCLI() {
  const d = mockAI.clis;
  if (mockAI.preferredCLI === "auto") {
    for (const id of ["claude", "codex", "gemini"]) {
      const hit = d.find((c) => c.id === id);
      if (hit) return hit;
    }
    return d[0] ?? null;
  }
  return d.find((c) => c.id === mockAI.preferredCLI) ?? null;
}
const mockBuiltinRecommended = () => (mockAI.memoryGb >= 24 && mockGraphics === "strong" ? "12b" : "e4b");
const mockBuiltinSelected = () => (BUILTIN_MODELS.some((m) => m.id === mockAI.builtinModel) ? mockAI.builtinModel : mockBuiltinRecommended());
const mockBuiltinName = () => BUILTIN_MODELS.find((m) => m.id === mockBuiltinSelected())?.name ?? "";
const mockLocalModels = () => (mockAI.localRunning ? [...LOCAL_META[mockAI.localPreset].models] : []);

const mockCloudBlocked = () => Boolean(mockFullSettings.localOnlyMode);
/** In the 100% local mode, a key or a CLI has no part: Automático answers with what is here. */
const mockMode = () => (mockCloudBlocked() && (mockAI.mode === "byok" || mockAI.mode === "cli") ? "auto" : mockAI.mode);

function mockResolve(task: "dictation" | "meetings"): AIEngineResolution {
  const byok = (): AIEngineResolution => {
    const meta = BYOK_META[mockAI.byokProvider];
    const model = mockAI.byokModel.trim() || meta.model;
    return { engineId: "byok", label: `${meta.name}${model ? ` (${model})` : ""}`, detail: "Requisição direta à API com a chave que você salvou." };
  };
  const builtinReady = mockAI.localPreset === "entrelinhas" && mockAI.builtinInstalled.has(mockBuiltinSelected());
  const builtin = (): AIEngineResolution => (task === "dictation"
    ? { engineId: "offline", label: "Regras locais, sem IA", detail: "A IA do Entrelinhas fica para reuniões e perguntas, para o ditado continuar instantâneo." }
    : { engineId: "local_ai", label: `IA do Entrelinhas (${mockBuiltinName()})`, detail: builtinReady ? "Roda neste computador; liga quando uma reunião precisa e desliga depois." : `Baixe o ${mockBuiltinName()} em Configurações › IA.` });
  const local = (): AIEngineResolution => {
    const meta = LOCAL_META[mockAI.localPreset];
    const model = mockAI.localModel.trim() || mockLocalModels()[0] || meta.model;
    return { engineId: "local_ai", label: `IA local (${model})`, detail: `Conectado em ${mockAI.localUrl}` };
  };
  const cli = (c: { name: string; path: string }): AIEngineResolution => ({ engineId: "cli", label: `${c.name} (assinatura)`, detail: c.path });
  const apple = (detail = "Roda no Mac com a Apple Intelligence."): AIEngineResolution => ({ engineId: "apple", label: "Apple Intelligence (no aparelho)", detail });
  const offline = (detail: string): AIEngineResolution => ({ engineId: "offline", label: "Regras locais, sem IA", detail });
  const fallback = (detail: string) => (mockAI.appleAvailable ? apple(detail) : offline(detail));
  const byokKey = mockAI.byokKeys[mockAI.byokProvider];
  const byokConfigured = !mockCloudBlocked() && !!byokKey.trim() && (mockAI.byokProvider !== "custom" || isAllowedMockEndpointURL(mockAI.byokBaseUrl));

  switch (mockMode()) {
    case "offline": return offline("Resumos e respostas determinísticos, 100% offline.");
    case "auto": {
      if (byokConfigured) return byok();
      if (mockAI.localRunning && mockAI.localPreset !== "entrelinhas") return local();
      const c = mockSelectedCLI();
      if (task !== "dictation" && mockAI.useCLIInAuto && c && !mockCloudBlocked()) return cli(c);
      if (mockAI.builtinInstalled.has(mockBuiltinSelected()) && task !== "dictation") return builtin();
      if (mockAI.appleAvailable) return apple();
      return offline("Resumos e respostas determinísticos, 100% offline.");
    }
    case "byok": return byokConfigured ? byok() : fallback(`Adicione uma chave de API da ${BYOK_META[mockAI.byokProvider].name} para usar; por enquanto, as regras locais.`);
    case "local_ai": if (mockAI.localPreset === "entrelinhas") return builtin();
      return mockAI.localRunning ? local() : fallback(`Sem resposta em ${mockAI.localUrl}. Confira o Ollama ou o LM Studio.`);
    case "cli": {
      if (task === "dictation") return fallback("As CLIs de assinatura ficam reservadas para reuniões e perguntas, para o ditado continuar instantâneo.");
      const c = mockSelectedCLI();
      return c ? cli(c) : fallback("Instale o Claude Code, o Codex CLI ou o Gemini CLI.");
    }
    case "apple": return mockAI.appleAvailable ? apple() : offline(mockAI.appleReason);
  }
}

function mockAIStatus(): AIStatus {
  const meta = BYOK_META[mockAI.byokProvider];
  const byokKey = mockAI.byokKeys[mockAI.byokProvider];
  return {
    mode: mockMode(),
    dictationCleanupEnabled: mockAI.dictationCleanupEnabled,
    useCLIInAuto: mockAI.useCLIInAuto,
    resolvedDictation: mockResolve("dictation"),
    resolvedMeetings: mockResolve("meetings"),
    appleIntelligence: mockAI.appleAvailable ? { available: true } : { available: false, reason: mockAI.appleReason },
    byok: { provider: mockAI.byokProvider, model: mockAI.byokModel, defaultModel: meta.model, baseUrl: mockAI.byokBaseUrl, hasKey: !!byokKey.trim(), keyHint: maskKey(byokKey) },
    localAI: { preset: mockAI.localPreset, endpointUrl: mockAI.localUrl, model: mockAI.localModel, hasKey: !!mockAI.localKey.trim(), keyHint: maskKey(mockAI.localKey), reachable: mockAI.localPreset === "entrelinhas" ? mockAI.builtinInstalled.has(mockBuiltinSelected()) : mockAI.localRunning, detectedModels: mockAI.localPreset === "entrelinhas" ? [] : mockLocalModels(),
      builtin: {
        models: BUILTIN_MODELS.map((m) => ({ ...m, installed: mockAI.builtinInstalled.has(m.id) })),
        memoryGb: mockAI.memoryGb,
        lowMemory: mockAI.memoryGb < 12,
        graphics: mockGraphics,
        recommended: mockBuiltinRecommended(),
        selected: mockBuiltinSelected(),
        serverFound: true,
        running: false,
        installing: mockBuiltinInstalling ? { ...mockBuiltinInstalling } : null,
        error: null,
      } },
    cli: { preferred: mockAI.preferredCLI, detected: mockAI.clis.map((c) => ({ ...c })) },
    cloudBlocked: mockCloudBlocked(),
  };
}

async function mockAICall(method: string, params: unknown): Promise<unknown> {
  await new Promise((r) => setTimeout(r, 80));
  switch (method) {
    case "ai.status": return mockAIStatus();
    case "ai.update": {
      const p = (params ?? {}) as AIUpdate;
      if (p.mode) mockAI.mode = p.mode;
      if (p.dictationCleanupEnabled != null) mockAI.dictationCleanupEnabled = p.dictationCleanupEnabled;
      if (p.useCLIInAuto != null) mockAI.useCLIInAuto = p.useCLIInAuto;
      if (p.byokProvider) mockAI.byokProvider = p.byokProvider;
      if (p.byokModel != null) mockAI.byokModel = p.byokModel.trim();
      if (p.byokBaseUrl != null) {
        const t = p.byokBaseUrl.trim();
        if (t && !isAllowedMockEndpointURL(t)) throw new Error("Enter an HTTPS URL (or localhost http:// for a local endpoint).");
        const prevOrigin = endpointOrigin(mockAI.byokBaseUrl);
        const nextOrigin = t ? endpointOrigin(t) : null;
        mockAI.byokBaseUrl = t;
        if (prevOrigin !== nextOrigin && !p.byokApiKey) mockAI.byokKeys.custom = "";
      }
      if (p.byokApiKey?.trim()) mockAI.byokKeys[mockAI.byokProvider] = p.byokApiKey.trim();
      const prevLocalOrigin = endpointOrigin(mockAI.localUrl);
      if (p.localAIPreset) {
        mockAI.localPreset = p.localAIPreset;
        if (p.localAIEndpointUrl == null && p.localAIPreset !== "entrelinhas") mockAI.localUrl = LOCAL_META[p.localAIPreset].url;
      }
      if (p.localAIEndpointUrl != null) {
        const t = p.localAIEndpointUrl.trim();
        if (!isAllowedMockEndpointURL(t)) throw new Error("Local AI requires http://localhost (127.0.0.1) or an https:// URL.");
        mockAI.localUrl = t;
      }
      if (prevLocalOrigin !== endpointOrigin(mockAI.localUrl) && !p.localAIApiKey) {
        mockAI.localKey = "";
      }
      if (p.localAIModel != null) mockAI.localModel = p.localAIModel.trim();
      if (p.localAIBuiltinModel != null) mockAI.builtinModel = p.localAIBuiltinModel;
      if (p.localAIApiKey?.trim()) mockAI.localKey = p.localAIApiKey.trim();
      if (p.preferredCLI) mockAI.preferredCLI = p.preferredCLI;
      return mockAIStatus();
    }
    case "ai.clearKey": {
      const t = (params as { target: string }).target;
      if (t === "byok") mockAI.byokKeys[mockAI.byokProvider] = "";
      else if (t === "local_ai") mockAI.localKey = "";
      else throw new Error(`Unknown key target ${t}`);
      return mockAIStatus();
    }
    case "ai.installLocalModel": {
      const id = paramId(params);
      const m = BUILTIN_MODELS.find((x) => x.id === id);
      if (!m) throw new Error("Modelo desconhecido.");
      if (mockBuiltinInstalling) throw new Error("Já há um download em andamento.");
      mockBuiltinInstalling = { id, doneBytes: 0, totalBytes: m.sizeBytes };
      mockBuiltinTimer = setInterval(() => {
        const st = mockBuiltinInstalling;
        if (!st) return;
        st.doneBytes = Math.min(st.totalBytes, st.doneBytes + st.totalBytes / 40);
        if (st.doneBytes >= st.totalBytes) {
          mockAI.builtinInstalled.add(st.id);
          mockBuiltinInstalling = null;
          clearInterval(mockBuiltinTimer);
        }
        window.__resonantPush?.("models.changed", mockModels);
      }, 250);
      return mockAIStatus();
    }
    case "ai.cancelLocalModel": {
      clearInterval(mockBuiltinTimer);
      mockBuiltinInstalling = null;
      return mockAIStatus();
    }
    case "ai.removeLocalModel": {
      mockAI.builtinInstalled.delete(paramId(params));
      return mockAIStatus();
    }
    case "ai.test": {
      const started = performance.now();
      const fail = (message: string): AITestResult => ({ ok: false, engine: "", latencyMs: 0, models: [], message });
      const done = (engine: string, message: string, wait: number): Promise<AITestResult> =>
        new Promise((r) => setTimeout(() => r({ ok: true, engine, latencyMs: Math.round(performance.now() - started), models: mockLocalModels(), message }), wait));
      const target = mockAI.mode === "auto" ? mockResolve("meetings").engineId : mockAI.mode;
      // Testing Local AI "finds" Ollama running, like starting the app.
      if (target === "local_ai" || mockAI.mode === "local_ai") {
        mockAI.localRunning = true;
        const n = mockLocalModels().length;
        return done(LOCAL_META[mockAI.localPreset].name, `Connected — ${n} local model(s) ready.`, 140);
      }
      if (target === "byok") {
        const byokKey = mockAI.byokKeys[mockAI.byokProvider];
        if (!byokKey.trim()) return fail(`Add a ${BYOK_META[mockAI.byokProvider].name} API key first.`);
        const meta = BYOK_META[mockAI.byokProvider];
        const model = mockAI.byokModel.trim() || meta.model || "model";
        return done(`${meta.name} · ${model}`, `${meta.name} key verified (${model}).`, 420);
      }
      if (target === "cli") {
        const c = mockSelectedCLI();
        if (!c) return fail("Instale o Claude Code, o Codex CLI ou o Gemini CLI.");
        return done(`${c.name} (Subscription)`, `${c.name} responded cleanly in isolated single-turn mode.`, 900);
      }
      if (target === "apple") {
        if (!mockAI.appleAvailable) return fail(mockAI.appleReason);
        return done("Apple Intelligence (no aparelho)", "A Apple Intelligence está pronta neste Mac.", 180);
      }
      return done("Regras locais, sem IA", "Resumos e respostas determinísticos, 100% offline.", 20);
    }
    default:
      throw new Error(`Unknown AI method ${method}`);
  }
}

let mockAskRecipes: AskRecipe[] = [
  { id: "whatDidIMiss", title: "Resumo rápido", prompt: "Resuma em poucas linhas o que acabou de ser tratado no trecho mais recente desta reunião, destacando fatos concretos e os horários.", isBuiltIn: true },
  { id: "summarizeKeyDecisions", title: "Decisões", prompt: "Liste as decisões, aprovações e acordos fechados nesta reunião, com os horários que os comprovam.", isBuiltIn: true },
  { id: "extractActionItems", title: "Tarefas", prompt: "Liste cada tarefa concreta, compromisso, responsável e prazo combinados.", isBuiltIn: true },
  { id: "objectionsAndRisks", title: "Riscos e impedimentos", prompt: "Destaque as objeções, preocupações, impedimentos, perguntas em aberto e riscos levantados na reunião.", isBuiltIn: true },
];
const mockEnhancedEngineByMeeting: Record<string, string> = {};

/** Saved-meeting Ask: grounded answers with citations from mockMeetingDetail's transcript. */
function mockAsk(p: { question?: string; recipe?: string; meetingId?: string }): AskAnswer {
  const customTpl = p.recipe ? mockAskRecipes.find((r) => r.id === p.recipe) : undefined;
  const engine = mockAI.mode === "offline" ? "Neste computador" : (() => {
    const r = mockResolve("meetings");
    return r.engineId === "offline" ? "Neste computador" : r.label;
  })();
  const ql = (p.question ?? "").toLowerCase();
  const kind = p.recipe ?? (/(tarefa|respons|prazo|action|todo|owner)/.test(ql) ? (/(e-?mail)/.test(ql) ? "draftFollowUpEmail" : "extractActionItems")
    : /(risco|bloque|impedi|preocupa|risk|block)/.test(ql) ? "objectionsAndRisks"
    : /(decid|decis|acordo|aprova)/.test(ql) ? "summarizeKeyDecisions" : "freeform");
  // Excerpts quote the call as it was spoken (English); answers are in Portuguese.
  const C = {
    sandbox: { seconds: 30, speaker: "Nik", excerpt: "I can open the sandbox by Thursday, so you can test without the real trucks." },
    tms: { seconds: 12, speaker: "Você", excerpt: "Most of the delay is the integration with your TMS." },
    plan: { seconds: 95, speaker: "Você", excerpt: "I'll send Lena the revised test plan by Friday." },
    risk: { seconds: 140, speaker: "Lena", excerpt: "The risk is going live before the integration is tested." },
  };
  switch (kind) {
    case "summarizeKeyDecisions":
      return { question: "Decisões", answer: "• Testar a integração no sandbox antes de ligar os caminhões de verdade [0:30]\n• Só entrar em produção depois que a integração passar nos testes [2:20]", citations: [C.sandbox, C.risk], engine };
    case "extractActionItems":
      return { question: "Tarefas", answer: "• Você: mandar o plano de testes revisado para a Lena até sexta [1:35]\n• Nik: liberar o acesso ao sandbox até quinta [0:30]", citations: [C.plan, C.sandbox], engine };
    case "draftFollowUpEmail":
      return { question: "E-mail de acompanhamento", answer: "Subject: Tracking pilot — next steps\n\nHi Lena, Nik,\n\nThanks for today. Most of the delay is the TMS integration [0:12]. Nik will open the sandbox by Thursday [0:30], and I'll send the revised test plan by Friday [1:35].\n\nBest,\nRafael", citations: [C.tms, C.sandbox, C.plan], engine };
    case "objectionsAndRisks":
      return { question: "Riscos e impedimentos", answer: "O risco principal é entrar em produção antes de testar a integração [2:20]. O impedimento hoje é o TMS da Nordfrete [0:12].", citations: [C.risk, C.tms], engine };
    case "whatDidIMiss":
      return { question: "Resumo rápido", answer: "O Nik e a Lena concordaram que o piloto está parado no TMS. A Lena apontou como risco entrar em produção sem testar a integração.", citations: [C.risk], engine };
    default:
      return { question: p.question || customTpl?.title || "Pergunta", answer: "O atraso do piloto vem da integração com o TMS [0:12]. A saída é testar no sandbox, que o Nik libera até quinta [0:30].", citations: [C.tms, C.sandbox], engine };
  }
}

export async function mock(method: string, params: unknown): Promise<unknown> {
  if (method.startsWith("ai.")) return mockAICall(method, params);
  if (method.startsWith("org.")) {
    const r = mockOrgApply(method, params as Record<string, unknown>);
    queueMicrotask(() => window.__resonantPush?.("feed.changed", null));
    return r;
  }
  if (method.startsWith("models.")) {
    await new Promise((r) => setTimeout(r, 60));
    return method === "models.list" ? mockModels : mockModelsCall(method, String((params as { id?: string } | undefined)?.id ?? ""));
  }
  switch (method) {
    case "home.snapshot":
      return mockOrganize();
    case "search.content": {
      // The mock's "transcripts": the notes preview of each meeting, searched the same way.
      const words = (params as { query: string }).query.toLowerCase().normalize("NFKD").replace(/[\u0300-\u036f]/g, "").split(/\s+/).filter(Boolean);
      const hits = mockOrganize().items
        .filter((it) => { const h = `${it.title} ${it.text} ${it.notesPreview ?? ""}`.toLowerCase().normalize("NFKD").replace(/[\u0300-\u036f]/g, ""); return words.length > 0 && words.every((w) => h.includes(w)); })
        .map((it) => ({ id: it.id, kind: it.kind, snippet: (it.notesPreview ?? it.text).slice(0, 140) }));
      return { hits };
    }
    case "meetings.export":
    case "meetings.cancelNotes":
    case "home.loadMoreDictations":
      return { ok: true };
    case "item.delete": {
      const p = params as { id: string };
      mockDeletedIds.add(p.id);
      queueMicrotask(() => window.__resonantPush?.("feed.changed", null));
      return { ok: true };
    }
    case "clipboard.write": {
      const p = params as { text: string };
      mockClipboardText = p.text;
      navigator.clipboard?.writeText?.(p.text).catch(() => undefined);
      return { ok: true };
    }
    case "clipboard.read": {
      return { text: mockClipboardText || null };
    }
    case "meetings.today":
    case "meetings.record":
    case "meetings.stop":
    case "meetings.dismiss":
      if (method === "meetings.stop") {
        mockLive.recordingOverride = false;
        mockLive.continuingId = null;
      }
      return mockMeetings();
    case "meetings.joinAndRecord":
      mockLive.recordingOverride = true;
      return mockMeetings();
    case "meetings.continue":
      mockLive.recordingOverride = true;
      mockLive.continuingId = (params as { meetingId?: string })?.meetingId ?? null;
      queueMicrotask(() => window.__resonantPush?.("meeting.changed", null));
      return mockMeetings();
    case "ui.setSidebarPrefs": {
      const p = (params ?? {}) as { collapsedSections?: string[]; hiddenShortcuts?: string[] };
      if (p.collapsedSections) mockOrg.sidebarCollapsedSections = p.collapsedSections;
      if (p.hiddenShortcuts) {
        mockOrg.sidebarHiddenShortcuts = p.hiddenShortcuts.filter((k) => k !== "home");
        mockFullSettings = { ...mockFullSettings, sidebarHiddenShortcuts: mockOrg.sidebarHiddenShortcuts };
      }
      return { ok: true };
    }
    case "meetings.fileSaved": {
      const p = (params ?? {}) as { meetingId?: string; folderId?: string | null; newFolderName?: string; dismiss?: boolean; createRuleCompanyId?: string };
      const id = p.meetingId ?? "2";
      if (p.dismiss) mockOrg.dismissedFiling.add(id);
      else if (p.newFolderName) {
        const res = mockOrgApply("org.createFolder", { name: p.newFolderName, itemId: id }) as { folderId?: string };
        mockOrg.dismissedFiling.add(id);
        if (p.createRuleCompanyId && res.folderId) mockOrgApply("org.setEntityRule", { kind: "company", value: p.createRuleCompanyId, folderId: res.folderId });
      } else if (p.folderId) {
        mockOrgApply("org.addToFolder", { folderId: p.folderId, itemId: id });
        mockOrg.dismissedFiling.add(id);
        if (p.createRuleCompanyId) mockOrgApply("org.setEntityRule", { kind: "company", value: p.createRuleCompanyId, folderId: p.folderId });
      } else if (p.createRuleCompanyId) {
        const existing = mockOrg.folders.find((f) => f.itemIDs.includes(id));
        if (existing) mockOrgApply("org.setEntityRule", { kind: "company", value: p.createRuleCompanyId, folderId: existing.id });
      }
      queueMicrotask(() => {
        window.__resonantPush?.("feed.changed", null);
        window.__resonantPush?.("meeting.changed", null);
      });
      return mockMeetings();
    }
    case "meetings.notes": {
      // Like the app: keep them, and tell every window.
      const p: { text?: unknown; session?: unknown } = typeof params === "object" && params !== null ? params : {};
      const text = typeof p.text === "string" ? p.text : "";
      const session = typeof p.session === "string" ? p.session : null;
      mockLiveNotes = text;
      queueMicrotask(() => window.__resonantPush?.("meeting.notes", { session, text }));
      return { ok: true };
    }
    case "meetings.bookmark":
    case "meetings.audioSettings":
      return { ok: true };
    case "mcp.status":
      return mockMcp;
    case "mcp.refresh":
      await new Promise((r) => setTimeout(r, 500));
      if (mockMcp.enabled) mockMcp = { ...mockMcp, registeredClients: [...new Set([...mockMcp.registeredClients, ...(mockMcp.installedClients ?? [])])] };
      return mockMcp;
    case "mcp.register": {
      const { id } = params as { id: string };
      const name = mockMcp.clients?.find((c) => c.id === id)?.name;
      if (name) mockMcp = { ...mockMcp, registeredClients: [...new Set([...mockMcp.registeredClients, name])] };
      return mock("mcp.check", undefined);
    }
    case "mcp.check": {
      await new Promise((r) => setTimeout(r, 900));
      if (mockMcp.enabled) mockMcp = { ...mockMcp, registeredClients: [...new Set([...mockMcp.registeredClients, ...(mockMcp.installedClients ?? [])])] };
      const ok = mockMcp.enabled;
      const detail = ok ? "O servidor respondeu com 14 ferramentas." : "O conector não está instalado. Ligue o MCP.";
      const result: MCPCheck = {
        serverOK: ok, toolCount: ok ? 14 : 0, serverDetail: detail, checkedAt: new Date().toISOString(),
        clients: (mockMcp.clients ?? []).map(({ name, installed, auto, manualHint }) => {
          const registered = mockMcp.registeredClients.includes(name);
          if (installed && !auto) return { name, state: "manual" as const, detail: manualHint ?? "" };
          const state = !installed && !registered ? "notInstalled" : !registered ? "notRegistered" : ok ? "ok" : "serverFailed";
          return { name, state, detail: state === "notInstalled" ? "Não está instalado neste computador." : state === "notRegistered" ? "Instalado, mas o Entrelinhas não está na configuração dele. Atualize para incluir." : detail };
        }),
      };
      mockMcp = { ...mockMcp, lastCheck: result, health: ok ? "ok" : "off" };
      queueMicrotask(() => window.__resonantPush?.("mcp.changed", mockMcp));
      return result;
    }
    case "mcp.setEnabled": {
      const p = params as { enabled: boolean };
      mockMcp = { ...mockMcp, enabled: p.enabled, active: p.enabled };
      queueMicrotask(() => window.__resonantPush?.("mcp.changed", mockMcp));
      return mockMcp;
    }
    case "mcp.openClient": {
      const p = params as { id: string; prompt?: string };
      const client = mockMcp.clients?.find((c) => c.id === p.id);
      const clientName = client?.name ?? p.id;
      return {
        opened: true,
        clientId: p.id,
        clientName,
        method: MOCK_DEEP_LINK_IDS.has(p.id) ? "deeplink" : "app",
        copiedToClipboard: !MOCK_DEEP_LINK_IDS.has(p.id),
        message: MOCK_DEEP_LINK_IDS.has(p.id)
          ? `Opened ${clientName}.`
          : `Opened ${clientName}. Prompt copied to clipboard.`,
      } satisfies ClientLaunchResult;
    }
    case "memo.record": {
      const startedAt = new Date().toISOString();
      MOCK_SNAPSHOT.isRecording = true;
      MOCK_SNAPSHOT.recordingStartedAt = startedAt;
      MOCK_SNAPSHOT.activeAudioSource = "memo";
      MOCK_SNAPSHOT.activeMicName = "Microfone (Realtek(R) Audio)";
      queueMicrotask(() => window.__resonantPush?.("recording.changed", {
        isRecording: true,
        startedAt,
        source: "memo",
        micName: "Microfone (Realtek(R) Audio)",
      }));
      return { isRecording: true, startedAt, source: "memo" as AudioSource, micName: "Microfone (Realtek(R) Audio)" };
    }
    case "memo.stop": {
      MOCK_SNAPSHOT.isRecording = false;
      MOCK_SNAPSHOT.recordingStartedAt = null;
      MOCK_SNAPSHOT.activeAudioSource = null;
      MOCK_SNAPSHOT.activeMicName = null;
      queueMicrotask(() => window.__resonantPush?.("recording.changed", {
        isRecording: false,
        startedAt: null,
        source: null,
        micName: null,
      }));
      return { isRecording: false, startedAt: null, source: null, micName: null };
    }
    case "commands.targets": {
      const webhookTargets: CommandTarget[] = hydrateMockWebhooks().map((w) => ({
        id: w.id,
        name: w.name,
        installed: w.enabled,
        supportsDeepLink: true,
        kind: "webhook",
        preset: w.preset,
        host: w.host ?? null,
        hasSecret: w.hasSecret,
        enabled: w.enabled,
        triggerPrefix: w.triggerPrefix ?? null,
      }));
      const localTargets: CommandTarget[] = [
        "claude-code", "claude-desktop", "openclaw", "grokbot", "cursor", "codex", "chatgpt", "zed", "perplexity", "raycast", "warp", "vscode", "rex",
      ].map((id) => {
        const client = MOCK_MCP_CLIENTS.find((c) => c.id === id);
        return {
          id,
          name: client?.name ?? id,
          installed: client?.installed ?? false,
          supportsDeepLink: MOCK_DEEP_LINK_IDS.has(id),
          kind: "local",
        } satisfies CommandTarget;
      });
      return [...webhookTargets, ...localTargets];
    }
    case "commands.webhooks.list":
      return hydrateMockWebhooks();
    case "commands.webhooks.save": {
      const p = params as SaveCommandWebhookParams;
      const name = p.name?.trim();
      if (!name) throw new Error("Enter a connection name.");
      const checked = validateWebhookUrl(p.url ?? "");
      if (!checked.ok) throw new Error(checked.error ?? "Invalid webhook URL.");
      const rawId = p.id?.trim();
      let id: string;
      let existing: CommandWebhookDTO | undefined;
      if (rawId) {
        if (!rawId.startsWith("webhook-") || rawId === "webhook-") {
          throw new Error("Invalid webhook identifier.");
        }
        existing = mockCommandWebhooks.find((w) => w.id === rawId);
        if (!existing) {
          throw new Error("Webhook destination not found.");
        }
        id = rawId;
      } else {
        id = `webhook-${crypto.randomUUID()}`;
      }

      const authMode = p.authMode ?? "bearer";
      const originChanged = Boolean(
        existing && webhookEndpointOrigin(p.url ?? "") !== webhookEndpointOrigin(existing.url),
      );
      if (originChanged) {
        if (authMode !== "none" && (p.clearSecret || !p.secret?.trim())) {
          throw new Error("Endpoint changed. Enter a new webhook key before saving.");
        }
        if (authMode === "none") {
          mockWebhookSecrets.delete(id);
        }
      }

      if (p.clearSecret) {
        mockWebhookSecrets.delete(id);
      } else if (p.secret !== undefined && p.secret.trim()) {
        mockWebhookSecrets.set(id, p.secret.trim());
      } else if (p.pairingSessionId?.trim() && mockPendingPairing?.payload.sessionId === p.pairingSessionId.trim()) {
        const pendingOrigin = webhookEndpointOrigin(mockPendingPairing.payload.url);
        const saveOrigin = webhookEndpointOrigin(p.url ?? "");
        if (pendingOrigin && saveOrigin && pendingOrigin === saveOrigin && mockPendingPairing.secret?.trim()) {
          mockWebhookSecrets.set(id, mockPendingPairing.secret.trim());
        }
      }
      if (p.pairingSessionId?.trim() && mockPairingSession?.sessionId === p.pairingSessionId.trim()) {
        mockPairingSession = null;
        mockPendingPairing = null;
      }

      const prevHeaders = !originChanged && existing ? (mockWebhookHeaders.get(id) ?? {}) : {};
      const nextHeaders: Record<string, string> = {};
      for (const keepKey of p.keepExtraHeaderNames ?? []) {
        const trimmedKey = keepKey.trim();
        if (trimmedKey && prevHeaders[trimmedKey]) {
          nextHeaders[trimmedKey] = prevHeaders[trimmedKey];
        }
      }
      for (const [rawKey, rawVal] of Object.entries(p.extraHeaders ?? {})) {
        const k = rawKey.trim();
        const v = rawVal.trim();
        if (k && v) nextHeaders[k] = v;
      }
      if (Object.keys(nextHeaders).length > 0) {
        mockWebhookHeaders.set(id, nextHeaders);
      } else {
        mockWebhookHeaders.delete(id);
      }

      const nextItem: CommandWebhookDTO = {
        id,
        name,
        preset: p.preset ?? "custom",
        url: p.url.trim(),
        host: checked.host ?? null,
        authMode,
        authHeaderName: p.authHeaderName?.trim() || null,
        signaturePrefix: p.signaturePrefix ?? null,
        payloadFormat: p.payloadFormat ?? "text",
        triggerPrefix: p.triggerPrefix?.trim() || null,
        includeContext: Boolean(p.includeContext),
        extraHeaderNames: Object.keys(nextHeaders).sort(),
        enabled: p.enabled !== false,
        hasSecret: Boolean(mockWebhookSecrets.get(id)?.trim()),
        secretHint: maskMockSecret(mockWebhookSecrets.get(id)),
      };
      const idx = mockCommandWebhooks.findIndex((w) => w.id === id);
      if (idx >= 0) mockCommandWebhooks[idx] = nextItem;
      else mockCommandWebhooks.push(nextItem);
      if (p.setAsDefault) mockFullSettings.aiCommandDefaultBotId = id;
      return hydrateMockWebhooks();
    }
    case "commands.webhooks.delete": {
      const p = params as { id: string };
      mockCommandWebhooks = mockCommandWebhooks.filter((w) => w.id !== p.id);
      mockWebhookSecrets.delete(p.id);
      mockWebhookHeaders.delete(p.id);
      if (mockFullSettings.aiCommandDefaultBotId === p.id) {
        mockFullSettings.aiCommandDefaultBotId = "claude-code";
      }
      if (mockFullSettings.aiCommandFolderBindings) {
        mockFullSettings.aiCommandFolderBindings = mockFullSettings.aiCommandFolderBindings.filter((b) => b.botId !== p.id);
      }
      return hydrateMockWebhooks();
    }
    case "commands.webhooks.test": {
      const p = (params ?? {}) as { id?: string; draft?: SaveCommandWebhookParams; prompt?: string };
      if (p.draft) {
        const checked = validateWebhookUrl(p.draft.url ?? "");
        if (!checked.ok) {
          return { ok: false, statusCode: null, latencyMs: 12, message: checked.error ?? "Invalid webhook URL.", responsePreview: null } satisfies CommandWebhookTestResult;
        }
        const draftId = p.draft.id?.trim();
        const existing = draftId && draftId.startsWith("webhook-")
          ? mockCommandWebhooks.find((w) => w.id === draftId)
          : undefined;
        const originChanged = Boolean(
          existing && webhookEndpointOrigin(p.draft.url ?? "") !== webhookEndpointOrigin(existing.url),
        );
        const authMode = p.draft.authMode ?? "bearer";
        if (originChanged && authMode !== "none" && (p.draft.clearSecret || !p.draft.secret?.trim())) {
          return { ok: false, statusCode: null, latencyMs: 12, message: "Endpoint changed. Enter a new webhook key before testing.", responsePreview: null } satisfies CommandWebhookTestResult;
        }
        const hasSecret = p.draft.clearSecret
          ? false
          : Boolean(p.draft.secret?.trim())
            || Boolean(
              p.draft.pairingSessionId?.trim()
              && mockPendingPairing?.payload.sessionId === p.draft.pairingSessionId.trim()
              && webhookEndpointOrigin(mockPendingPairing.payload.url) === webhookEndpointOrigin(p.draft.url ?? "")
              && mockPendingPairing.secret?.trim(),
            )
            || (!originChanged && Boolean(existing && mockWebhookSecrets.get(existing.id)?.trim()));
        if (authMode !== "none" && !hasSecret) {
          return { ok: false, statusCode: null, latencyMs: 14, message: "Falta a chave do webhook ou o segredo de assinatura.", responsePreview: null } satisfies CommandWebhookTestResult;
        }
        const hasHeaders =
          Object.keys(p.draft.extraHeaders ?? {}).length > 0 ||
          (!originChanged && (p.draft.keepExtraHeaderNames?.length ?? 0) > 0);
        const isAuthenticated = authMode !== "none" || hasHeaders;
        return {
          ok: true,
          statusCode: 200,
          latencyMs: 84,
          message: `HTTP 200 · ${checked.host}`,
          responsePreview: isAuthenticated ? null : '{"ok":true}',
        } satisfies CommandWebhookTestResult;
      }

      const targetId = p.id?.trim();
      const existing = targetId ? mockCommandWebhooks.find((w) => w.id === targetId) : undefined;
      if (!existing) {
        return { ok: false, statusCode: null, latencyMs: 12, message: "Destino do webhook não encontrado.", responsePreview: null } satisfies CommandWebhookTestResult;
      }
      const checked = validateWebhookUrl(existing.url);
      if (!checked.ok) {
        return { ok: false, statusCode: null, latencyMs: 12, message: checked.error ?? "Invalid webhook URL.", responsePreview: null } satisfies CommandWebhookTestResult;
      }
      const hasSecret = Boolean(mockWebhookSecrets.get(existing.id)?.trim());
      if (existing.authMode !== "none" && !hasSecret) {
        return { ok: false, statusCode: null, latencyMs: 14, message: "Falta a chave do webhook ou o segredo de assinatura.", responsePreview: null } satisfies CommandWebhookTestResult;
      }
      const hasHeaders = Object.keys(mockWebhookHeaders.get(existing.id) ?? {}).length > 0;
      const isAuthenticated = existing.authMode !== "none" || hasHeaders;
      return {
        ok: true,
        statusCode: 200,
        latencyMs: 84,
        message: `HTTP 200 · ${checked.host}`,
        responsePreview: isAuthenticated ? null : '{"ok":true}',
      } satisfies CommandWebhookTestResult;
    }
    case "commands.pairing.start": {
      const p = (params ?? {}) as { preset?: CommandWebhookPreset; launchApp?: boolean };
      const preset: CommandWebhookPreset = p.preset ?? "grokbot";
      const sessionId = `pair-${crypto.randomUUID()}`;
      const nonce = crypto.randomUUID().replace(/-/g, "");
      const callbackUrl = `http://127.0.0.1:49222/pairing/${nonce}`;
      const deepLinkUrl = `entrelinhas://commands/connect?state=${nonce}&preset=${preset}`;
      mockPairingSession = { sessionId, nonce, preset, callbackUrl, deepLinkUrl };
      mockPendingPairing = null;
      const instructions = buildAgentSetupInstructions({
        preset,
        callbackUrl,
        deepLinkUrl,
        compact: preset === "grokbot" && Boolean(p.launchApp),
      });
      const canLaunch = preset === "grokbot" || preset === "openclaw";
      const launchedApp = Boolean(p.launchApp && canLaunch);
      return {
        sessionId,
        nonce,
        preset,
        callbackUrl,
        deepLinkUrl,
        instructions,
        expiresAt: new Date(Date.now() + 10 * 60_000).toISOString(),
        launchedApp,
        launchMethod: launchedApp ? "deeplink" : null,
        copiedToClipboard: true,
        launchMessage: launchedApp
          ? `Opened ${preset === "grokbot" ? "GrokBot" : "OpenClaw"} — setup instructions copied too.`
          : "Setup instructions copied to clipboard.",
      } satisfies CommandPairingStartResult;
    }
    case "commands.pairing.pending":
      return { pending: mockPendingPairing?.payload ?? null, error: null };
    case "commands.pairing.cancel": {
      const p = (params ?? {}) as { sessionId?: string };
      if (!p.sessionId || mockPairingSession?.sessionId === p.sessionId) {
        mockPairingSession = null;
        mockPendingPairing = null;
      }
      return { ok: true };
    }
    case "commands.pickFolder":
      return { path: "/Users/example/Code/parakeet-swift" };
    case "commands.run": {
      const p = params as { prompt: string; botId?: string; folderPath?: string };
      const folder = (p.folderPath ?? mockFullSettings.aiCommandDefaultFolder ?? "").trim() || null;
      const resolved = resolveCommandTarget({
        folder,
        bindings: mockFullSettings.aiCommandFolderBindings,
        defaultBotId: mockFullSettings.aiCommandDefaultBotId,
        explicitBotId: p.botId,
        prompt: p.prompt,
        webhooks: mockCommandWebhooks,
      });
      const botId = resolved.botId;
      const webhook = botId.startsWith("webhook-")
        ? mockCommandWebhooks.find((w) => w.id === botId)
        : undefined;
      const clientName = webhook?.name ?? MOCK_MCP_CLIENTS.find((c) => c.id === botId)?.name ?? botId;
      const text = (resolved.strippedPrompt ?? p.prompt).trim();
      const entryId = `cmd-${Date.now()}`;
      const mockReply = webhook ? `${clientName} finished: “${text}”` : null;
      const mockSteps = webhook ? [`Sending to ${clientName}…`, "Parsing response…"] : null;
      MOCK_SNAPSHOT.items.unshift({
        id: entryId,
        kind: "command",
        title: "",
        text,
        date: new Date().toISOString(),
        appName: clientName,
        bundleId: botId,
        url: null,
        folderPath: folder,
        durationSeconds: 0,
        wordCount: text ? text.split(/\s+/).length : 0,
        ...(mockReply ? { replyText: mockReply } : {}),
        ...(mockSteps ? { commandSteps: mockSteps } : {}),
      });
      MOCK_SNAPSHOT.counts.command = (MOCK_SNAPSHOT.counts.command ?? 0) + 1;
      queueMicrotask(() => window.__resonantPush?.("feed.changed", null));
      if (webhook) {
        return {
          opened: true,
          clientId: botId,
          clientName,
          method: "webhook",
          copiedToClipboard: false,
          message: `Sent to ${clientName}.`,
          replyText: mockReply,
          steps: mockSteps,
          itemId: entryId,
        } satisfies ClientLaunchResult;
      }
      return {
        opened: true,
        clientId: botId,
        clientName,
        method: MOCK_DEEP_LINK_IDS.has(botId) ? "deeplink" : "clipboard",
        copiedToClipboard: !MOCK_DEEP_LINK_IDS.has(botId),
        message: `Dispatched to ${clientName}.`,
        itemId: entryId,
      } satisfies ClientLaunchResult;
    }
    case "appleNotes.status":
      return mockAppleNotes;
    case "appleNotes.configure": {
      const p = (params ?? {}) as { enabled?: boolean; folderName?: string; accountName?: string; includeTranscript?: boolean };
      const wasEnabled = mockAppleNotes.enabled;
      mockAppleNotes = {
        ...mockAppleNotes,
        enabled: p.enabled ?? mockAppleNotes.enabled,
        folderName: p.folderName?.trim() || mockAppleNotes.folderName,
        accountName: p.accountName ?? mockAppleNotes.accountName,
        includeTranscript: p.includeTranscript ?? mockAppleNotes.includeTranscript,
      };
      if (mockAppleNotes.enabled && !wasEnabled) {
        mockAppleNotes = {
          ...mockAppleNotes,
          syncedCount: mockAppleNotes.totalCount,
          lastSyncedAt: new Date().toISOString(),
          lastSummary: `Synced ${mockAppleNotes.totalCount} meetings`,
          lastError: null,
        };
      }
      queueMicrotask(() => window.__resonantPush?.("appleNotes.changed", mockAppleNotes));
      return mockAppleNotes;
    }
    case "appleNotes.syncAll": {
      mockAppleNotes = { ...mockAppleNotes, isSyncing: true, progressCompleted: 0, progressTotal: mockAppleNotes.totalCount, lastError: null };
      window.__resonantPush?.("appleNotes.changed", mockAppleNotes);
      await new Promise((r) => setTimeout(r, 250));
      mockAppleNotes = {
        ...mockAppleNotes,
        isSyncing: false,
        progressCompleted: mockAppleNotes.totalCount,
        syncedCount: mockAppleNotes.totalCount,
        lastSyncedAt: new Date().toISOString(),
        lastSummary: `All ${mockAppleNotes.totalCount} meetings up to date`,
      };
      queueMicrotask(() => window.__resonantPush?.("appleNotes.changed", mockAppleNotes));
      return mockAppleNotes;
    }
    case "appleNotes.syncMeeting": {
      const p = params as { id: string };
      const already = mockAppleNotesSyncedIds.has(p.id);
      mockAppleNotesSyncedIds.add(p.id);
      return { ok: true, synced: true, skipped: already, action: already ? null : "created", error: null } satisfies AppleNotesMeetingSyncResult;
    }
    case "appleNotes.openNote":
    case "appleNotes.openFolder":
    case "appleNotes.openPrivacy":
      return { ok: true };
    case "localSync.status":
      return mockLocalSync;
    case "localSync.setEnabled": {
      const p = params as { enabled: boolean };
      mockLocalSync = {
        ...mockLocalSync,
        enabled: Boolean(p?.enabled),
        isRunning: Boolean(p?.enabled),
        activePairing: p?.enabled ? mockLocalSync.activePairing : null,
      };
      queueMicrotask(() => window.__resonantPush?.("localSync.changed", mockLocalSync));
      return mockLocalSync;
    }
    case "localSync.startPairing": {
      const expiresAt = new Date(Date.now() + 5 * 60 * 1000).toISOString();
      mockLocalSync = {
        ...mockLocalSync,
        enabled: true,
        isRunning: true,
        activePairing: {
          payloadUri: `resonant-sync://pair?v=1&id=mac-dev-01&name=Entrelinhas+Mac&pk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA%3D&tok=demo-token&exp=${Math.floor(Date.now() / 1000) + 300}&svc=Entrelinhas+Mac&host=127.0.0.1&port=51234`,
          qrDataUrl: null,
          expiresAt,
          serviceName: "Entrelinhas Mac (mac-dev-)",
          directHost: "127.0.0.1",
          directPort: 51234,
        },
      };
      queueMicrotask(() => window.__resonantPush?.("localSync.changed", mockLocalSync));
      return mockLocalSync;
    }
    case "localSync.cancelPairing": {
      mockLocalSync = { ...mockLocalSync, activePairing: null };
      queueMicrotask(() => window.__resonantPush?.("localSync.changed", mockLocalSync));
      return mockLocalSync;
    }
    case "localSync.unpairDevice": {
      const p = params as { deviceId: string };
      mockLocalSync = {
        ...mockLocalSync,
        pairedDevices: mockLocalSync.pairedDevices.filter((d) => d.deviceId !== p?.deviceId),
      };
      queueMicrotask(() => window.__resonantPush?.("localSync.changed", mockLocalSync));
      return mockLocalSync;
    }
    case "settings.full":
      return mockFullSettings;
    case "settings.update": {
      const p = params as { patch: Partial<FullSettings> & Record<string, unknown> };
      const prevLabs = {
        allIndicators: Boolean(mockFullSettings.labsAllIndicatorsEnabled),
        clearGlassPill: Boolean(mockFullSettings.glassPillClearGlass),
        glassCircle: Boolean(mockFullSettings.glassCircleEnabled),
        liveFieldStreaming: Boolean(mockFullSettings.liveFieldStreamingEnabled),
        meetingTags: Boolean(mockFullSettings.labsMeetingTagsEnabled),
        smartAutoStop: Boolean(mockFullSettings.labsSmartAutoStopEnabled),
      };
      if (typeof p.patch.localOnlyMode === "boolean") setMockLocalOnly(p.patch.localOnlyMode);
      const next = { ...mockFullSettings, ...p.patch } as FullSettings & Record<string, unknown>;
      if (typeof p.patch.labsAllIndicatorsEnabled === "boolean") {
        next.labsAllIndicatorsEnabled = p.patch.labsAllIndicatorsEnabled;
        next.glassOnlyIndicators = !p.patch.labsAllIndicatorsEnabled;
        if (!p.patch.labsAllIndicatorsEnabled) {
          next.dictationIndicatorStyle = "bottomPill";
          next.dictationAtBottom = true;
          next.bottomPillLayout = "glass";
          next.meetingIndicatorStyle = "screenEdge";
        }
      } else if (typeof p.patch.glassOnlyIndicators === "boolean") {
        next.glassOnlyIndicators = p.patch.glassOnlyIndicators;
        next.labsAllIndicatorsEnabled = !p.patch.glassOnlyIndicators;
      }
      if (typeof p.patch.dictationIndicatorStyle === "string") {
        next.dictationAtBottom = p.patch.dictationIndicatorStyle === "bottomPill";
      } else if (typeof p.patch.dictationAtBottom === "boolean") {
        next.dictationIndicatorStyle = p.patch.dictationAtBottom ? "bottomPill" : "notch";
      }
      if (next.hipaaMode || next.analyticsEnabled === false) {
        next.extendedTelemetryEnabled = false;
      } else if (typeof p.patch.extendedTelemetryEnabled === "boolean") {
        next.extendedTelemetryEnabled = p.patch.extendedTelemetryEnabled;
      } else if (!next.extendedTelemetryEnabled) {
        const turnedOnLabs =
          (!prevLabs.allIndicators && Boolean(next.labsAllIndicatorsEnabled))
          || (!prevLabs.clearGlassPill && Boolean(next.glassPillClearGlass))
          || (!prevLabs.glassCircle && Boolean(next.glassCircleEnabled))
          || (!prevLabs.liveFieldStreaming && Boolean(next.liveFieldStreamingEnabled))
          || (!prevLabs.meetingTags && Boolean(next.labsMeetingTagsEnabled))
          || (!prevLabs.smartAutoStop && Boolean(next.labsSmartAutoStopEnabled));
        if (turnedOnLabs) next.extendedTelemetryEnabled = true;
      }
      if (p.patch.resetGlassCirclePosition === true) {
        next.isGlassCircleAtHome = true;
      }
      // Same clamps as WebUIBridge.applyIndicatorCustomizationPatch.
      const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
      if (typeof p.patch.glassOrbOpacity === "number") next.glassOrbOpacity = clamp(p.patch.glassOrbOpacity, 0.35, 1);
      if (typeof p.patch.glassOrbPositionX === "number") next.glassOrbPositionX = clamp(p.patch.glassOrbPositionX, 0, 1);
      if (typeof p.patch.glassOrbPositionY === "number") next.glassOrbPositionY = clamp(p.patch.glassOrbPositionY, 0, 1);
      if ("pinnedDisplayId" in p.patch) {
        const rawPinned = p.patch.pinnedDisplayId;
        if (rawPinned === null) {
          next.pinnedDisplayId = null;
        } else if (typeof rawPinned === "number" && Number.isSafeInteger(rawPinned) && rawPinned > 0) {
          next.pinnedDisplayId = rawPinned;
        } else {
          next.pinnedDisplayId = mockFullSettings.pinnedDisplayId;
        }
      }
      if (typeof p.patch.microphoneSelection === "string") {
        if (p.patch.microphoneSelection === "automatic") {
          next.inputDeviceUID = null;
          next.followSystemMicrophone = false;
        } else if (p.patch.microphoneSelection === "systemDefault") {
          next.inputDeviceUID = null;
          next.followSystemMicrophone = true;
        } else {
          next.inputDeviceUID = p.patch.microphoneSelection;
        }
      }
      if (typeof p.patch.hotkeyTrigger === "string") {
        const picked = next.hotkeyTriggerOptions?.find((o) => o.id === p.patch.hotkeyTrigger)?.label ?? p.patch.hotkeyTrigger;
        next.hotkeyTriggerLabel = picked.replace(/\s*\(.*\)$/, "");
      }
      if (p.patch.hotkeyTrigger !== undefined || p.patch.aiCommandsEnabled !== undefined || p.patch.hotkeyMode !== undefined || p.patch.hotkeyHoldLockEnabled !== undefined || p.patch.hotkeyDoubleTapLockEnabled !== undefined || p.patch.commandShortcutEnabled !== undefined) {
        next.hotkeyShortcutsLegend = mockShortcutsLegend(next);
      }
      if (p.patch.transcriptionLanguage !== undefined) {
        const trimmed = String(p.patch.transcriptionLanguage).trim().toLowerCase();
        next.transcriptionLanguage = trimmed || "auto";
      }
      if (Array.isArray(p.patch.primedLanguages)) {
        const seen = new Set<string>();
        const normalized: string[] = [];
        for (const raw of p.patch.primedLanguages) {
          const code = String(raw).trim().toLowerCase();
          if (!code || code === "auto" || seen.has(code)) continue;
          seen.add(code);
          normalized.push(code);
          if (normalized.length === 2) break;
        }
        next.primedLanguages = normalized;
      }
      if (Array.isArray(p.patch.selfEmails)) {
        mockOrg.selfEmails = p.patch.selfEmails.map((s) => String(s).trim().toLowerCase()).filter(Boolean);
        next.selfEmails = [...mockOrg.selfEmails];
      }
      if (Array.isArray(p.patch.sidebarHiddenShortcuts)) {
        mockOrg.sidebarHiddenShortcuts = p.patch.sidebarHiddenShortcuts.map(String).filter((k) => k !== "home");
        next.sidebarHiddenShortcuts = [...mockOrg.sidebarHiddenShortcuts];
        queueMicrotask(() => window.__resonantPush?.("feed.changed", null));
      }
      if (p.patch.aiCommandReplyMode !== undefined) {
        if (p.patch.aiCommandReplyMode === "adaptive" || p.patch.aiCommandReplyMode === "pill" || p.patch.aiCommandReplyMode === "openApp") {
          next.aiCommandReplyMode = p.patch.aiCommandReplyMode;
        } else {
          next.aiCommandReplyMode = mockFullSettings.aiCommandReplyMode;
        }
      }
      mockFullSettings = next;
      mockSettings = {
        showInDock: mockFullSettings.showInDock,
        launchAtLogin: mockFullSettings.launchAtLogin,
        betaUpdates: mockFullSettings.betaUpdates,
        dictationAtBottom: mockFullSettings.dictationAtBottom,
      };
      return mockFullSettings;
    }
    case "dictionary.list":
      return mockDictionary;
    case "dictionary.add": {
      const p = params as { spoken?: string; written: string };
      const written = p.written.trim();
      if (!written) throw new Error("Enter a word or phrase.");
      const spoken = p.spoken?.trim() || written.toLowerCase();
      if (spoken === written) {
        throw new Error("Escreva um “Quando eu disser” diferente: a forma escrita já está em minúsculas.");
      }
      mockDictionary = [
        { id: "d-" + Math.random().toString(36).slice(2, 8), spoken, written, autoLearned: false },
        ...mockDictionary,
      ];
      return mockDictionary;
    }
    case "dictionary.delete": {
      const p = params as { id: string };
      mockDictionary = mockDictionary.filter((d) => d.id !== p.id);
      return mockDictionary;
    }
    case "vault.info":
      return {
        workspacePath: "C:\\Users\\rafael\\Documents\\Entrelinhas",
        dictationCount: MOCK_SNAPSHOT.counts.dictation,
        meetingCount: MOCK_SNAPSHOT.counts.meeting,
        memoCount: MOCK_SNAPSHOT.counts.memo,
        historyRetentionDays: 365,
        mcpEnabled: mockMcp.enabled,
        mcpActive: mockMcp.active,
      } satisfies VaultInfo;
    case "vault.reveal":
    case "vault.revealArchive":
    case "app.openCommunity":
      return { ok: true };
    case "recordings.loose":
      return looseCleared ? { dictations: 0, meetings: 0, bytes: 0 } : { dictations: 12, meetings: 1, bytes: 86_400_000 };
    case "recordings.clearLoose":
      looseCleared = true;
      return { ok: true };
    case "workspace.clear":
      looseCleared = true;
      return { ok: true };
    case "app.updateState": {
      // `?update` previews the new-version notice.
      const newer = new URLSearchParams(location.search).has("update");
      return {
        available: newer, version: newer ? "2.2.0" : null, displayVersion: "2.1.4", phase: newer ? "available" : null,
        title: newer ? "Versão 2.2.0 disponível" : null, subtitle: null, canRelaunch: false,
        url: null, checkedAt: new Date().toISOString(), checking: false, error: null, enabled: true,
      };
    }
    case "app.checkForUpdates":
    case "app.relaunchForUpdate":
    case "onboarding.reopen":
      return { ok: true };
    case "mic.refresh":
      return mockFullSettings;
    case "mic.reorder": {
      const { uids } = params as { uids: string[] };
      mockFullSettings = { ...mockFullSettings, microphonePriorityUIDs: uids };
      return mockFullSettings;
    }
    case "mic.forget": {
      const { uid } = params as { uid: string };
      mockFullSettings = {
        ...mockFullSettings,
        microphonePriorityUIDs: (mockFullSettings.microphonePriorityUIDs ?? []).filter((x) => x !== uid),
      };
      return mockFullSettings;
    }
    case "mic.testStart":
    case "mic.testStop":
      return { ok: true };
    case "hotkeys.capture":
      // As if F9 had been pressed a moment later.
      await new Promise((r) => setTimeout(r, 1500));
      if (!mockFullSettings.hotkeyTriggerOptions?.some((o) => o.id === "custom:120")) {
        mockFullSettings = { ...mockFullSettings, hotkeyTriggerOptions: [...(mockFullSettings.hotkeyTriggerOptions ?? []), { id: "custom:120", label: "F9" }] };
      }
      return { status: "key", id: "custom:120", label: "F9", message: null };
    case "hotkeys.cancelCapture":
      return { ok: true };
    case "diagnostics.pasteTest":
      return {
        deliveryMode: mockFullSettings.pasteDeliveryMode ?? "auto",
        targetApplicationName: "Entrelinhas",
        targetBundleId: "com.resonance.resonant",
        accessibilityTrusted: true,
        secureInputActive: false,
        blockingModifierFlags: 0,
        deliverySucceeded: true,
        failureType: null,
      };
    case "voice.status":
      return mockVoiceStatus;
    case "voice.enrollStart":
      mockVoiceStatus = { ...mockVoiceStatus, isRecording: true, elapsed: 4.5, progress: 0.375, canStopAndSave: true, level: 0.52 };
      return mockVoiceStatus;
    case "voice.enrollSave":
      mockVoiceStatus = { ...mockVoiceStatus, isRecording: false, hasVoiceProfile: true, elapsed: 0, progress: 1, canStopAndSave: false };
      return mockVoiceStatus;
    case "voice.enrollCancel":
      mockVoiceStatus = { ...mockVoiceStatus, isRecording: false, elapsed: 0, progress: 0, canStopAndSave: false };
      return mockVoiceStatus;
    case "voice.deleteProfile":
      mockVoiceStatus = { ...mockVoiceStatus, hasVoiceProfile: false };
      return mockVoiceStatus;
    case "voice.resetVoiceprints":
      mockVoiceStatus = { ...mockVoiceStatus, voiceprintCount: 0, isVaultCorrupt: false };
      return mockVoiceStatus;
    case "smartLinks.list":
      return mockSmartLinks;
    case "smartLinks.add": {
      const p = params as { trigger: string; url: string; label?: string; isEnabled?: boolean };
      mockSmartLinks = [...mockSmartLinks, { id: `sl-${Date.now()}`, trigger: p.trigger, url: p.url, label: p.label || p.trigger, isEnabled: p.isEnabled ?? true }];
      return mockSmartLinks;
    }
    case "smartLinks.update": {
      const p = params as Partial<SmartLinkDTO> & { id: string };
      mockSmartLinks = mockSmartLinks.map((x) => (x.id === p.id ? { ...x, ...p } : x));
      return mockSmartLinks;
    }
    case "smartLinks.delete": {
      const { id } = params as { id: string };
      mockSmartLinks = mockSmartLinks.filter((x) => x.id !== id);
      return mockSmartLinks;
    }
    case "personalization.status":
      return mockPersonalization;
    case "personalization.setCloudExamples": {
      const { enabled } = params as { enabled: boolean };
      mockPersonalization = { ...mockPersonalization, cloudExamplesEnabled: enabled, effectiveCloudExamplesEnabled: enabled };
      return mockPersonalization;
    }
    case "personalization.toggleEntity": {
      const p = params as { id: string; action: "pin" | "suppress"; isSuppressed?: boolean };
      mockPersonalization = {
        ...mockPersonalization,
        entities: mockPersonalization.entities.map((e) => {
          if (e.id !== p.id) return e;
          if (p.action === "pin") {
            return { ...e, isUserPinned: !e.isUserPinned };
          }
          const nextSuppressed = p.isSuppressed ?? !e.isSuppressed;
          return {
            ...e,
            isSuppressed: nextSuppressed,
            eligibility: nextSuppressed ? "suppressed" : "recognition_eligible",
          };
        }),
      };
      return mockPersonalization;
    }
    case "personalization.togglePreference": {
      const p = params as { id: string; isSuppressed: boolean };
      mockPersonalization = {
        ...mockPersonalization,
        formatPreferences: mockPersonalization.formatPreferences.map((fp) =>
          fp.id === p.id
            ? { ...fp, isSuppressed: p.isSuppressed, eligibility: p.isSuppressed ? "suppressed" : "formatter_eligible" }
            : fp
        ),
      };
      return mockPersonalization;
    }
    case "personalization.reset":
      mockPersonalization = { ...mockPersonalization, entities: [], formatPreferences: [], styles: [], eligibleTermsCount: 0, eligibleHabitsCount: 0, eligibleFormattingCount: 0, correctionEventsCount: 0 };
      return mockPersonalization;
    case "meetings.update":
    case "meetings.toggleActionItem":
    case "meetings.renameSpeaker":
    case "meetings.restoreNotes": {
      const p = params as { id: string; enhancedNotes?: string };
      // Like the app: an ata edited by hand is marked so ("Refazer" then asks first).
      if (method === "meetings.update" && p.enhancedNotes !== undefined) mockEnhancedEngineByMeeting[p.id] = "Editada por você";
      return mockMeetingDetail(p.id);
    }
    case "meetings.regenerateNotes": {
      const id = (params as { id: string }).id;
      mockEnhancedEngineByMeeting[id] = mockResolve("meetings").label;
      queueMicrotask(() => window.__resonantPush?.("meeting.changed", null));
      return mockMeetingDetail(id);
    }
    case "meetings.importAudio":
      return { ok: true };
    case "templates.list":
      return mockTemplates;
    case "templates.save": {
      const p = params as { id?: string; name: string; summary?: string; iconName?: string; sections: MeetingTemplateDTO["sections"] };
      if (p.id) {
        mockTemplates = mockTemplates.map((t) => (t.id === p.id ? { ...t, name: p.name, summary: p.summary ?? t.summary, sections: p.sections } : t));
      } else {
        mockTemplates = [...mockTemplates, { id: `custom_${Date.now()}`, name: p.name, summary: p.summary ?? "", iconName: p.iconName ?? "doc.text", isBuiltIn: false, sections: p.sections }];
      }
      return mockTemplates;
    }
    case "templates.delete": {
      const { id } = params as { id: string };
      mockTemplates = mockTemplates.filter((t) => t.id !== id || t.isBuiltIn);
      return mockTemplates;
    }
    case "webhooks.deliveries":
    case "webhooks.retry":
      return [] satisfies WebhookDeliveryDTO[];
    case "insights.snapshot": {
      const p = (params ?? {}) as { range?: string };
      return {
        range: p.range ?? "All",
        totalDictations: 214,
        totalDictationWords: 12450,
        totalDictationSeconds: 3100,
        totalMemos: 12,
        totalMemoWords: 940,
        totalMemoSeconds: 290,
        totalTalkingSeconds: 3390,
        totalCapturedWords: 22140,
        totalMeetings: 31,
        totalMeetingWords: 8750,
        totalMeetingSeconds: 18400,
        averageWordsPerMinute: 148,
        estimatedMinutesSaved: 278,
        streakDays: 6,
        longestStreakDays: 14,
        currentLevelName: "Artesão da palavra",
        currentLevelNumber: 4,
        levelProgress: 0.6,
        wordsToNextLevel: 1580,
        nextLevelName: "Narrador",
        topApps: [
          { id: "com.tinyspeck.slackmacgap", appName: "Slack", bundleId: "com.tinyspeck.slackmacgap", dictationCount: 94, wordCount: 5400, durationSeconds: 1320, shareOfSpeakingTime: 0.43 },
          { id: "company.thebrowser.dia", appName: "Dia", bundleId: "company.thebrowser.dia", dictationCount: 62, wordCount: 4100, durationSeconds: 980, shareOfSpeakingTime: 0.32 },
        ],
        meetingApps: [{ id: "google-meet", appName: "Google Meet", meetingCount: 24, durationSeconds: 14200 }],
        // A week, oldest first, ending today (Swift sends seven days).
        dailyActivity: [380, 0, 520, 910, 240, 420, 610].map((speakingSeconds, i, week) => {
          const d = new Date();
          d.setHours(0, 0, 0, 0);
          d.setDate(d.getDate() - (week.length - 1 - i));
          return {
            day: d.toISOString(),
            label: d.toLocaleDateString("pt-BR", { weekday: "short" }).replace(".", ""),
            speakingSeconds,
            words: Math.round(speakingSeconds * 2.8),
            dictations: Math.round(speakingSeconds / 25),
            meetings: i % 3 === 0 ? 1 : 0,
          };
        }),
      } satisfies InsightsSnapshot;
    }
    case "privacy.excludedApps":
      return mockExcluded;
    case "privacy.addExcludedApp": {
      const { bundleId } = params as { bundleId: string };
      mockExcluded = {
        excluded: [...mockExcluded.excluded, { bundleId, name: bundleId }],
        runningApps: mockExcluded.runningApps.filter((a) => a.bundleId !== bundleId),
      };
      return mockExcluded;
    }
    case "privacy.removeExcludedApp": {
      const { bundleId } = params as { bundleId: string };
      mockExcluded = { ...mockExcluded, excluded: mockExcluded.excluded.filter((a) => a.bundleId !== bundleId) };
      return mockExcluded;
    }
    case "memory.status":
      return mockMemory;
    case "memory.rebuild":
    case "memory.resume":
      mockMemory = {
        ...mockMemoryIndexed,
        workspaceGeneration: mockMemory.workspaceGeneration,
        lastReconciledAt: new Date().toISOString(),
      };
      return mockMemory;
    case "memory.clearAndPause":
      mockMemory = {
        ...mockMemoryIndexed,
        state: "paused",
        workspaceGeneration: mockMemory.workspaceGeneration + 1,
        countsBySourceType: { meeting: 0, dictation: 0, memo: 0, total: 0 },
        chunkCount: 0,
        mentionCount: 0,
        claimCounts: { total: 0, open: 0, drifting: 0, completed: 0 },
      };
      return mockMemory;
    case "onboarding.state":
      return mockOnboarding;
    case "onboarding.setStep": {
      const { step } = params as { step: string };
      if (!["welcome", "permissions", "local", "practice", "done"].includes(step)) throw new Error(`Unknown onboarding step ${step}`);
      return setOnboarding({ ...mockOnboarding, step });
    }
    case "onboarding.setLocalOnly": {
      const enabled = typeof params === "object" && params !== null && "enabled" in params && params.enabled === true;
      setMockLocalOnly(enabled);
      return setOnboarding({ ...mockOnboarding, localOnly: enabled });
    }
    case "onboarding.requestPermission": {
      // The preview grants at once, as if the user flipped the switch.
      const { kind } = params as { kind: "microphone" | "accessibility" | "inputMonitoring" };
      const p = mockOnboarding.permissions;
      return setOnboarding({
        ...mockOnboarding,
        availableMics: kind === "microphone" && mockOnboarding.availableMics.length === 0 ? mockMics : mockOnboarding.availableMics,
        permissions: {
          ...p,
          microphone: kind === "microphone" ? true : p.microphone,
          microphoneNotDetermined: kind === "microphone" ? false : p.microphoneNotDetermined,
          accessibility: kind === "accessibility" ? true : p.accessibility,
          accessibilityPromptFired: kind === "accessibility" ? true : p.accessibilityPromptFired,
          inputMonitoring: kind === "inputMonitoring" ? true : p.inputMonitoring,
          inputMonitoringPromptFired: kind === "inputMonitoring" ? true : p.inputMonitoringPromptFired,
        },
      });
    }
    case "onboarding.selectTrigger": {
      const { trigger } = params as { trigger: string };
      const opt = mockOnboarding.triggerOptions.find((o) => o.id === trigger);
      if (!opt) throw new Error(`Invalid hotkey trigger ${trigger}`);
      return setOnboarding({ ...mockOnboarding, triggerKey: trigger, triggerKeyLabel: opt.label, fnFallbackReason: trigger === "fn" ? mockOnboarding.fnFallbackReason : null });
    }
    case "onboarding.selectMic": {
      const { selection } = params as { selection: string };
      return setOnboarding({ ...mockOnboarding, selectedMic: selection, lastFailureWasMicrophoneStart: false });
    }
    case "onboarding.skipPractice":
      return setOnboarding({ ...mockOnboarding, practiceOutcome: mockOnboarding.practiceOutcome ?? "skipped" });
    case "onboarding.downloadModel": {
      const started = setOnboarding({ ...mockOnboarding, skipReason: null, model: { ...mockOnboarding.model, isDownloading: true, progress: 0, error: null, statusText: "Baixando o Cohere Transcribe 2 Nano…" } });
      void simulateDownload(
        (progress, phase) => setOnboarding({ ...mockOnboarding, model: { ...mockOnboarding.model, isDownloading: phase === "download", progress, statusText: phase === "download" ? "Baixando o Cohere Transcribe 2 Nano…" : "Loading model…" } }),
        () => setOnboarding({ ...mockOnboarding, model: { ...mockOnboarding.model, ready: true, isDownloading: false, progress: 1, statusText: null, error: null } }),
      );
      return started;
    }
    case "onboarding.finish":
      return { ok: true };
    case "import.sources":
      return [
        { id: "zoomLocal", name: "Gravações do Zoom", kind: "meetings", available: true, detail: "6 neste computador, transcritas aqui", needsKey: false, bundleId: "us.zoom.xos" },
        { id: "wisprFlow", name: "Wispr Flow", kind: "dictations", available: true, detail: "4.676 ditados neste computador", needsKey: false, bundleId: "com.electron.wispr-flow" },
        { id: "aquaVoice", name: "Aqua Voice", kind: "dictations", available: true, detail: "Histórico de ditados", needsKey: true, bundleId: null },
        { id: "fireflies", name: "Fireflies", kind: "meetings", available: true, detail: "Reuniões e transcrições", needsKey: true, bundleId: null },
        { id: "granola", name: "Granola", kind: "meetings", available: true, detail: "Notas, resumos e transcrições", needsKey: true, bundleId: "com.granola.app" },
      ];
    case "import.run": {
      const p = params as { source: string; apiKey?: string };
      const total = p.source === "granola" ? 48 : p.source === "fireflies" ? 12 : p.source === "zoomLocal" ? 6 : 4676;
      const id = p.source as ImportSource["id"];
      if (p.source === "wisprFlow" || p.source === "zoomLocal" || p.apiKey === "good") {
        if (p.source !== "wisprFlow" && p.source !== "zoomLocal") for (let i = 0; i < 3; i++) { window.__resonantPush?.("import.progress", { source: id, phase: "listing", done: (i + 1) * 16, total: null }); await new Promise((r) => setTimeout(r, 120)); }
        for (let i = 0; i <= 4; i++) { window.__resonantPush?.("import.progress", { source: id, phase: p.source === "wisprFlow" ? "saving" : p.source === "zoomLocal" ? "transcribing" : "fetching", done: Math.round((total * i) / 4), total }); await new Promise((r) => setTimeout(r, Number(new URLSearchParams(location.search).get("slow") ?? 150))); }
      } else await new Promise((r) => setTimeout(r, 300));
      const names: Record<string, string> = { fireflies: "Fireflies", granola: "Granola", aquaVoice: "Aqua Voice" };
      if (names[p.source] && p.apiKey !== "good") throw new Error(`${names[p.source]} didn’t accept that key. Check it and try again.`);
      return p.source === "fireflies" ? { imported: 12, skipped: 0 } : p.source === "granola" ? { imported: 48, skipped: 0 } : p.source === "zoomLocal" ? { imported: 6, skipped: 0 } : { imported: 4676, skipped: 0 };
    }
    case "meetings.startRoom":
      return mockMeetings();
    case "meetings.keepRecording":
      return mockMeetings();
    case "calendar.state":
    case "calendar.connect":
      return { status: "authorized", eventsToday: 3, accounts: [{ title: "rafael.moura@gmail.com", kind: "google", calendars: 4 }, { title: "iCloud", kind: "icloud", calendars: 2 }] } satisfies CalendarState;
    case "calendar.openAccounts":
      return { ok: true };
    case "meetings.detail":
      return mockMeetingDetail((params as { id: string }).id);
    case "meetings.openInCalendar":
    case "meetings.revealFile":
    case "meetings.openAudio":
      return { ok: true };
    case "icons.domains":
      return {};
    case "meetings.pause":
      mockLive.paused = !mockLive.paused;
      return mockMeetings();
    case "meetings.selectMic":
      mockLive.micUid = (params as { uid: string | null }).uid;
      return mockMeetings();
    case "meetings.recipes":
      return [...mockAskRecipes];
    case "meetings.saveRecipe": {
      const p = (params ?? {}) as { id?: string; title: string; prompt: string };
      const title = p.title.trim();
      const prompt = p.prompt.trim();
      if (!title || !prompt) throw new Error("Preencha o título e o pedido do modelo.");
      const idx = p.id ? mockAskRecipes.findIndex((r) => r.id === p.id && !r.isBuiltIn) : -1;
      if (idx >= 0) {
        mockAskRecipes[idx] = { ...mockAskRecipes[idx], title, prompt };
      } else {
        mockAskRecipes = [...mockAskRecipes, { id: `ask_${Date.now()}`, title, prompt, isBuiltIn: false }];
      }
      queueMicrotask(() => window.__resonantPush?.("meeting.changed", null));
      return [...mockAskRecipes];
    }
    case "meetings.deleteRecipe": {
      const p = (params ?? {}) as { id: string };
      mockAskRecipes = mockAskRecipes.filter((r) => r.id !== p.id || r.isBuiltIn);
      queueMicrotask(() => window.__resonantPush?.("meeting.changed", null));
      return [...mockAskRecipes];
    }
    case "meetings.ask": {
      const p = (params ?? {}) as { question?: string; recipe?: string; meetingId?: string };
      await new Promise((r) => setTimeout(r, p.meetingId ? 650 : 250));
      return mockAsk(p);
    }
    case "settings.get":
      return mockSettings;
    case "settings.set": {
      const p = params as { key: keyof QuickSettings; value: boolean };
      mockSettings = { ...mockSettings, [p.key]: p.value };
      mockFullSettings = {
        ...mockFullSettings,
        [p.key]: p.value,
        ...(p.key === "dictationAtBottom"
          ? { dictationIndicatorStyle: p.value ? "bottomPill" : "notch" }
          : {}),
      };
      return mockSettings;
    }
    case "backup.exportLocal":
      return {
        ok: true,
        cancelled: false,
        path: "/Users/example/Desktop/Entrelinhas-Backup.entrelinhasbackup",
        entryCount: 4,
        byteSize: 1024,
        message: "Exported 4 dictionary entries to Entrelinhas-Backup.entrelinhasbackup.",
      };
    case "backup.importLocal":
      return {
        ok: true,
        cancelled: false,
        path: "/Users/example/Desktop/Entrelinhas-Backup.entrelinhasbackup",
        entryCount: 4,
        message: "Configurações e 4 palavras do vocabulário restauradas de Entrelinhas-Backup.entrelinhasbackup.",
      };
    case "captions.status":
      return captionsSnapshot();
    case "captions.start":
      if (captionsSnapshot().engine === "local" && !mockCaptions.draftModels.installed) {
        throw new Error("Faltam os modelos das legendas (1,5 GB). Baixe em Configurações › Ao vivo.");
      }
      Object.assign(mockCaptions, { running: true, error: null, device: "Alto-falantes (Realtek)" });
      return pushCaptions();
    case "captions.stop":
      Object.assign(mockCaptions, { running: false });
      return pushCaptions();
    case "captions.setKey":
      Object.assign(mockCaptions, { hasKey: true, keyHint: "abcd…wxyz" });
      return pushCaptions();
    case "captions.clearKey":
      Object.assign(mockCaptions, { hasKey: false, keyHint: null, running: false });
      return pushCaptions();
    case "captions.setTextSize":
      mockCaptions.textSize = Math.min(40, Math.max(12, Number((params as { size?: number } | undefined)?.size ?? 18)));
      return captionsSnapshot();
    case "captions.setMeetingsLive":
      mockCaptions.meetingsLive = Boolean((params as { on?: boolean } | undefined)?.on);
      return captionsSnapshot();
    case "captions.setDraft":
      mockCaptions.draft = Boolean((params as { on?: boolean } | undefined)?.on);
      return captionsSnapshot();
    case "captions.setEngine":
      mockCaptions.preferLocal = JSON.stringify(params) === '{"engine":"local"}';
      return pushCaptions();
    case "captions.installDraft":
      mockCaptions.draftModels = { ...mockCaptions.draftModels, installed: true, progress: null };
      return pushCaptions();
    case "captions.removeDraft":
      mockCaptions.draftModels = { ...mockCaptions.draftModels, installed: false };
      mockCaptions.preferLocal = false;
      return pushCaptions();
    case "interpret.status":
      return structuredClone(mockInterpret);
    case "interpret.set": {
      const p = (params ?? {}) as { enabled?: boolean; talkKey?: string; from?: string; to?: string };
      if (p.enabled !== undefined) mockInterpret.enabled = p.enabled;
      if (p.talkKey) {
        const k = mockInterpret.talkKeys.find((t) => t.name === p.talkKey) ?? mockInterpret.talkKeys[0];
        Object.assign(mockInterpret, { talkKey: k.name, talkKeyLabel: k.label, talkKeyNote: k.name.endsWith("control") ? mockInterpret.talkKeyNote : null });
      }
      if (p.from) mockInterpret.from = p.from;
      if (p.to) {
        mockInterpret.to = p.to;
        mockInterpret.target = p.to === "room" ? "en" : p.to;
        mockInterpret.targetName = MOCK_LANG_NAMES[mockInterpret.target] ?? mockInterpret.target;
      }
      return structuredClone(mockInterpret);
    }
    case "interpret.setVoice": {
      const p = params as { lang: string; voice: string };
      const row = mockInterpret.voices.find((v) => v.lang === p.lang);
      if (row) row.chosen = p.voice;
      return structuredClone(mockInterpret);
    }
    case "interpret.preview":
      return structuredClone(mockInterpret);
    case "interpret.setElevenKey":
      mockInterpret.eleven = { hasKey: true, keyHint: "sk_1…9f2a", voices: MOCK_ELEVEN_VOICES, loaded: true, error: null };
      mockInterpret.voices = mockInterpret.voices.map((v) => ({ ...v, chosen: "eleven:mock1" }));
      return structuredClone(mockInterpret);
    case "interpret.clearElevenKey":
      mockInterpret.eleven = { hasKey: false, keyHint: null, voices: [], loaded: false, error: null };
      mockInterpret.voices = mockInterpret.voices.map((v) => ({ ...v, chosen: "system" }));
      return structuredClone(mockInterpret);
    case "interpret.restoreSpeaker":
      mockInterpret.cable = { ...mockInterpret.cable, isDefaultSpeaker: false };
      return structuredClone(mockInterpret);
    case "interpret.installCable":
      mockInterpret.cable = { ready: true, output: true, isDefaultSpeaker: false, installing: null, error: null };
      return structuredClone(mockInterpret);
    case "support.submit":
      return {
        ok: true,
        ticketId: "sup_mock_001",
        state: "webhook_dispatched",
        t3Dispatched: true,
      };
    case "icons.native": {
      // Outside the Mac app there are no installed-app icons, so brand glyphs show.
      // Screenshot tooling may preload real icons on window.__mockNativeIcons.
      const all = (window as unknown as { __mockNativeIcons?: Record<string, string> }).__mockNativeIcons ?? {};
      const ids = (params as { bundleIds: string[] }).bundleIds;
      return Object.fromEntries(ids.filter((id) => all[id]).map((id) => [id, all[id]]));
    }
    default:
      return { ok: true };
  }
}

function mockMeetingDetail(id: string): MeetingDetail {
  const item = MOCK_SNAPSHOT.items.find((i) => i.id === id);
  const start = item?.date ?? new Date().toISOString();
  const dur = item?.durationSeconds ?? 1800;
  const end = new Date(new Date(start).getTime() + dur * 1000).toISOString();
  return {
    id, title: item?.title || "Alinhamento semanal", startedAt: start, endedAt: end,
    scheduledStart: start, scheduledEnd: end, durationSeconds: dur, wordCount: item?.wordCount ?? 4210,
    appName: item?.appName ?? "Google Meet", conferencingURL: "https://meet.google.com/abc-defg-hij",
    organizer: "Lena Ortiz", people: item?.people ?? [{ name: "Lena Ortiz", email: "lena@nordfrete.de" }, { name: "Nik Weber", email: "nik@nordfrete.de" }],
    calendarName: "Trabalho", location: "Sala Copan, 4º andar", calendarAccount: "Google", isRecurring: true,
    canOpenInCalendar: true, canOpenInGoogle: true,
    // The call was in English, with subtitles; the ata is written in Portuguese.
    summary: "O piloto está parado na integração com o TMS da Nordfrete. O Nik libera o acesso ao sandbox até quinta, e o Rafael manda o plano de testes revisado para a Lena até sexta.",
    enhancedNotes: "## Decisões\n- Testar a integração no sandbox antes de ligar os caminhões de verdade\n- Manter o piloto com 40 veículos\n\n## Em aberto\n- Quem da Nordfrete aprova a entrada em produção?",
    userNotes: "TMS = gargalo\nperguntar à Lena sobre a produção", postMeetingNotes: null,
    actionItems: [
      { text: "Mandar o plano de testes revisado para a Lena", owner: "Você", due: "sexta", done: false, seconds: 95 },
      { text: "Liberar o acesso ao sandbox do TMS", owner: "Nik", due: null, done: true, seconds: 30 },
    ],
    bookmarks: [{ label: "Prazo do sandbox", seconds: 140 }],
    transcript: "**Lena** (0:00) <!-- speaker:remote-1 -->\nOkay, let's start with where the pilot is stuck.\n\n**Você** (0:12) <!-- speaker:me -->\nMost of the delay is the integration with your TMS.\n\n**Nik** (0:30) <!-- speaker:remote-2 -->\nI can open the sandbox by Thursday, so you can test without the real trucks.\n\n**Você** (1:35) <!-- speaker:me -->\nGreat. I'll send Lena the revised test plan by Friday.\n\n**Lena** (2:20) <!-- speaker:remote-1 -->\nThe risk is going live before the integration is tested.",
    hasRefinedTranscript: false, hasAudio: true, folderId: null, pinned: false, templateId: "default", speakerAliases: {},
    speakerStatuses: [
      { speakerKey: "remote-1", state: "confirmed", displayName: "Lena", email: "lena@nordfrete.de", confidence: 0.91, voiceKnown: true, reason: "Voz conhecida" },
      { speakerKey: "remote-2", state: "suggested", displayName: "Nik", email: "nik@nordfrete.de", confidence: 0.68, voiceKnown: true, reason: "Voz parecida" },
    ],
    voiceIdEnabled: mockFullSettings.meetingVoiceprintLearningEnabled !== false,
    meetingTagsEnabled: Boolean(mockFullSettings.labsMeetingTagsEnabled),
    appleNotesSynced: mockAppleNotesSyncedIds.has(id) || mockAppleNotes.enabled,
    enhancedNotesEngine: mockEnhancedEngineByMeeting[id] ?? mockResolve("meetings").label,
    isEnhancingNotes: false,
    canContinue: true,
  };
}
