import type { DictationIndicatorStyle, MeetingIndicatorStyle } from "./bridge";
import { isWindowsPlatform } from "./platform";

// Settings › Indicators: every way Entrelinhas shows it's listening, as a museum
// you step through one exhibit at a time. Two wings (Dictation, Meetings), each
// with its own exhibit in use. This file is the pure model: exhibit order,
// placards, navigation and deep links. The screen is screens/IndicatorMuseum.tsx.

export type Wing = "dictation" | "meetings";
export const WINGS: readonly Wing[] = ["dictation", "meetings"];

export const DICTATION_EXHIBITS: readonly DictationIndicatorStyle[] = [
  "notch",
  "bottomPill",
  "glassOrb",
  "caretDot",
  "bezelSlit",
  "menuBarGlyph",
  "leftMarginSliver",
  "cornerChamfer",
  "windowCornerPip",
];
export const MEETING_EXHIBITS: readonly MeetingIndicatorStyle[] = ["screenEdge", "notch"];

/** On Windows a meeting shows one way: the bar at the bottom of the screen (id "notch"). The
 *  screen-edge pill had other buttons than the bar and the host moves everyone to the bar. */
export const WINDOWS_MEETING_EXHIBITS: readonly MeetingIndicatorStyle[] = ["notch"];


/** On Windows the choice is four: the pill (the default, first), the orb, the top bar and the caret
 *  dot. The edge slit, tray glyph, margin sliver, corner chamfer and window pip were five takes on
 *  "a small dot somewhere" and are no longer offered; the host moves anyone using one to the pill. */
export const WINDOWS_DICTATION_EXHIBITS: readonly DictationIndicatorStyle[] = ["bottomPill", "glassOrb", "notch", "caretDot"];

export function exhibitsIn(wing: Wing): readonly string[] {
  if (wing === "meetings") return isWindowsPlatform() ? WINDOWS_MEETING_EXHIBITS : MEETING_EXHIBITS;
  return isWindowsPlatform() ? WINDOWS_DICTATION_EXHIBITS : DICTATION_EXHIBITS;
}

/* ── navigation ─────────────────────────────────────────────────────────── */

/** Where you stand in the museum: the wing, and the exhibit you last looked at in each. */
export interface MuseumState {
  wing: Wing;
  index: Record<Wing, number>;
}

/** `i` folded into 0…count-1, so stepping past either end comes round to the other. */
export function wrapIndex(i: number, count: number): number {
  if (count <= 0 || !Number.isFinite(i)) return 0;
  return ((Math.trunc(i) % count) + count) % count;
}

/** One step through the current wing: -1 back, +1 on, wrapping at the ends. */
export function stepExhibit(state: MuseumState, delta: number): MuseumState {
  const count = exhibitsIn(state.wing).length;
  return { ...state, index: { ...state.index, [state.wing]: wrapIndex(state.index[state.wing] + delta, count) } };
}

/** Jump to an exhibit of the current wing (thumbnail rail, Home/End). */
export function goToExhibit(state: MuseumState, index: number): MuseumState {
  const count = exhibitsIn(state.wing).length;
  return { ...state, index: { ...state.index, [state.wing]: wrapIndex(index, count) } };
}

/** Into the other wing; each wing remembers the exhibit you left it on. */
export function switchWing(state: MuseumState, wing: Wing): MuseumState {
  return state.wing === wing ? state : { ...state, wing };
}

/** The exhibit you're standing at. */
export function currentExhibit(state: MuseumState): string {
  const list = exhibitsIn(state.wing);
  return list[wrapIndex(state.index[state.wing], list.length)];
}

/** Whether an exhibit is the one in use in its wing. */
export function isInUse(state: MuseumState, inUse: Record<Wing, string>): boolean {
  return currentExhibit(state) === inUse[state.wing];
}

export type MuseumKeyAction = { type: "step"; delta: -1 | 1 } | { type: "goto"; index: "first" | "last" };

/** Keys that walk the museum. Arrow keys inside a control that uses them
 *  itself (a slider, a radio group, a text field) are left to that control. */
export function museumKeyAction(
  key: string,
  target?: { tagName?: string; role?: string | null; type?: string | null; isContentEditable?: boolean } | null,
): MuseumKeyAction | null {
  if (target) {
    const tag = target.tagName?.toUpperCase();
    if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable) return null;
    if (target.role === "radio" || target.role === "slider" || target.role === "tab" || target.role === "option") return null;
  }
  switch (key) {
    case "ArrowLeft":
      return { type: "step", delta: -1 };
    case "ArrowRight":
      return { type: "step", delta: 1 };
    case "Home":
      return { type: "goto", index: "first" };
    case "End":
      return { type: "goto", index: "last" };
    default:
      return null;
  }
}

export function applyKeyAction(state: MuseumState, action: MuseumKeyAction): MuseumState {
  if (action.type === "step") return stepExhibit(state, action.delta);
  return goToExhibit(state, action.index === "first" ? 0 : exhibitsIn(state.wing).length - 1);
}

/* ── deep links ─────────────────────────────────────────────────────────── */

/** Anchors that land in a wing: the wing itself, the old picker names, or an exhibit. */
const WING_ANCHORS: Record<string, Wing> = {
  dictation: "dictation",
  "dictation-indicator": "dictation",
  "microphone-indicator": "dictation",
  "mic-indicator": "dictation",
  meetings: "meetings",
  meeting: "meetings",
  "meeting-indicator": "meetings",
  "recording-indicator": "meetings",
};

/** `#glassOrb`, `#meeting-notch`, `#dictation-notch`, `#screenEdge`… → the exhibit. */
export function resolveMuseumAnchor(anchor: string | null | undefined): { wing: Wing; exhibit: string | null } | null {
  const a = anchor?.trim();
  if (!a) return null;
  if (WING_ANCHORS[a]) return { wing: WING_ANCHORS[a], exhibit: null };
  const prefixed = /^(dictation|meeting|meetings)-(.+)$/.exec(a);
  if (prefixed) {
    const wing: Wing = prefixed[1] === "dictation" ? "dictation" : "meetings";
    return exhibitsIn(wing).includes(prefixed[2]) ? { wing, exhibit: prefixed[2] } : null;
  }
  // A bare id: "notch" is in both wings and means dictation, the larger one.
  if ((DICTATION_EXHIBITS as readonly string[]).includes(a)) return { wing: "dictation", exhibit: a };
  if ((MEETING_EXHIBITS as readonly string[]).includes(a)) return { wing: "meetings", exhibit: a };
  return null;
}

/** Where you start: each wing on the exhibit in use, and the wing (and exhibit) a deep link names. */
export function initialMuseumState(inUse: Partial<Record<Wing, string>>, anchor?: string | null): MuseumState {
  const indexOf = (wing: Wing, id: string | null | undefined) => {
    const i = id ? exhibitsIn(wing).indexOf(id) : -1;
    return i >= 0 ? i : 0;
  };
  const state: MuseumState = {
    wing: "dictation",
    index: { dictation: indexOf("dictation", inUse.dictation), meetings: indexOf("meetings", inUse.meetings) },
  };
  const target = resolveMuseumAnchor(anchor);
  if (!target) return state;
  return {
    wing: target.wing,
    index: target.exhibit ? { ...state.index, [target.wing]: indexOf(target.wing, target.exhibit) } : state.index,
  };
}

/** The indicator pickers used to live in Dictation and Meetings. A link to one
 *  of them (or to an indicator anchor on any page) now opens the museum. */
export function indicatorsRedirect(page: string, anchor: string | null | undefined): { page: "indicators"; anchor: string } | null {
  const target = resolveMuseumAnchor(anchor);
  if (!target) return null;
  // Only anchors that name an indicator move; "#dictation" on its own page stays put.
  const named = anchor!.trim();
  if (page === "dictation" && named === "dictation") return null;
  if (page === "meetings" && (named === "meetings" || named === "meeting")) return null;
  if (page === "indicators") return null;
  return { page: "indicators", anchor: named };
}

/* ── placards ───────────────────────────────────────────────────────────── */

export interface Placard {
  name: string;
  /** One line: what it is and what it does. */
  line: string;
  size: string;
  where: string;
  bestFor: string;
  /** How it says which microphone is listening. */
  mic: string;
  /** Anything else worth knowing, shown small under the placard. */
  note?: string;
}

const MIC_ON_HOVER = "Passe o mouse por cima para ver o microfone. Ele só aparece dentro do indicador quando há algum problema.";

export function dictationPlacard(id: DictationIndicatorStyle, hasNotch: boolean): Placard {
  switch (id) {
    case "notch":
      return hasNotch
        ? {
            name: "Notch superior",
            line: "Cresce a partir do notch da câmera enquanto você fala, com suas palavras logo abaixo.",
            size: "Largura do notch",
            where: "No alto, ao centro, em volta do notch",
            bestFor: "Ler suas palavras enquanto fala",
            mic: MIC_ON_HOVER,
          }
        : {
            name: "Barra superior",
            line: "Desce da barra de menus enquanto você fala, com suas palavras logo abaixo.",
            size: "Altura da barra de menus",
            where: "No alto, ao centro, abaixo da barra de menus",
            bestFor: "Ler suas palavras enquanto fala",
            mic: MIC_ON_HOVER,
          };
    case "bottomPill":
      return {
        name: "Pílula inferior",
        line: "Uma pílula escura acima da barra de tarefas com suas palavras, como parar e o microfone em uso.",
        size: "300 px de largura (Clássico)",
        where: "Embaixo, ao centro, acima da barra de tarefas",
        bestFor: "Ditados longos que você quer reler",
        mic: "Sempre aparece pelo nome na pílula.",
      };
    case "glassOrb":
      return {
        name: "Orbe de vidro",
        line: "Uma pequena orbe de vidro que pulsa com a sua voz. Arraste para onde quiser; clique para ditar com as mãos livres ou parar.",
        size: "24–44 px",
        where: "Flutuando, onde você deixar",
        bestFor: "Uma presença discreta que você pode mover",
        mic: MIC_ON_HOVER,
      };
    case "caretDot":
      return {
        name: "Ponto no cursor",
        line: "Um pontinho que acompanha o cursor de texto.",
        size: "16×16 px",
        where: "Ao lado do cursor de texto",
        bestFor: "Manter os olhos nas palavras",
        mic: MIC_ON_HOVER,
        note: "Em apps que não informam onde está o cursor, ele fica no canto do campo em foco e, se não der, perto do ponteiro do mouse.",
      };
    case "bezelSlit":
      return {
        name: "Fresta na borda",
        line: "Um fio de luz na borda de baixo da tela.",
        size: "68×2,5 px",
        where: "Borda de baixo, ao centro",
        bestFor: "A menor distração possível",
        mic: MIC_ON_HOVER,
      };
    case "menuBarGlyph":
      return {
        name: "Ícone da barra de menus",
        line: "O ícone do Entrelinhas na barra de menus ganha vida enquanto você fala.",
        size: "38×22 px",
        where: "Barra de menus, à direita",
        bestFor: "Apps em tela cheia e uma área de trabalho limpa",
        mic: MIC_ON_HOVER,
      };
    case "leftMarginSliver":
      return {
        name: "Filete na margem esquerda",
        line: "Um filete fino na borda esquerda. Aponte o mouse para ele se alargar e para parar.",
        size: "4→22×36 px",
        where: "Borda esquerda, na metade da altura",
        bestFor: "Telas largas e parar com o mouse",
        mic: MIC_ON_HOVER,
      };
    case "cornerChamfer":
      return {
        name: "Canto chanfrado",
        line: "Um quarto de círculo que brilha no canto inferior esquerdo.",
        size: "22×22 px",
        where: "Canto inferior esquerdo",
        bestFor: "Perceber com o canto do olho",
        mic: MIC_ON_HOVER,
      };
    case "windowCornerPip":
      return {
        name: "Ponto no canto da janela",
        line: "Um ponto no canto da janela em que você está ditando.",
        size: "16×16 px",
        where: "Canto superior direito da janela ativa",
        bestFor: "Várias janelas lado a lado",
        mic: MIC_ON_HOVER,
      };
  }
}

/** The meeting bar as Windows draws it: at the bottom, in the middle, above the taskbar. */
const WINDOWS_MEETING_BAR: Placard = {
  name: "Barra inferior",
  line: "Uma barra embaixo da tela com o tempo, o microfone, Pausar e Parar. Quando a chamada termina, ela conta até parar e oferece Manter.",
  size: "36 px de altura",
  where: "Embaixo, ao centro, acima da barra de tarefas",
  bestFor: "Ver de relance que está gravando, sem sair da chamada",
  mic: "O botão do microfone silencia só a gravação. Ele aparece riscado quando a reunião não está ouvindo você.",
  note: "Não aparece no compartilhamento de tela.",
};

export function meetingPlacard(id: MeetingIndicatorStyle, hasNotch: boolean): Placard {
  if (isWindowsPlatform()) return WINDOWS_MEETING_BAR;
  switch (id) {
    case "screenEdge":
      return {
        name: "Borda da tela",
        line: "Uma pequena aba na borda direita. Aponte o mouse para ver o tempo, o microfone e o botão Parar.",
        size: "Aba na borda",
        where: "Borda direita da tela",
        bestFor: "Não atrapalhar durante as chamadas",
        mic: "No cartão que abre quando você aponta para a aba.",
        note: "Não aparece no compartilhamento de tela.",
      };
    case "notch":
      return {
        name: hasNotch ? "Notch superior" : "Barra superior",
        line: hasNotch ? "O tempo de um lado do notch e o microfone do outro." : "O tempo e o microfone na barra de menus.",
        size: "Altura da barra de menus",
        where: hasNotch ? "Dos dois lados do notch" : "No alto, ao centro da barra de menus",
        bestFor: "Ver de relance há quanto tempo está gravando",
        mic: "Aparece pelo nome ao lado do notch, abreviado para não ficar comprido.",
        note: "Não aparece no compartilhamento de tela.",
      };
  }
}

/** While only the Glass pill is offered, each wing has one exhibit and these describe it. */
export function glassOnlyPlacard(wing: Wing): Placard {
  return wing === "dictation"
    ? {
        name: "Pílula de vidro",
        line: "Uma pequena pílula de vidro acima da barra de tarefas: quem fez o modelo, sua voz e o microfone. Aponte para uma parte para mudá-la.",
        size: "144×34 px",
        where: "Embaixo, ao centro, acima da barra de tarefas",
        bestFor: "Ver que ele está ouvindo, sem precisar ler nada",
        mic: "Aponte para o microfone para vê-lo ou escolher outro.",
      }
    : {
        name: "Pílula de vidro",
        line: "A pílula de ditado se transforma durante uma chamada: as duas vozes, o tempo decorrido, o microfone e Parar, acima da barra de tarefas.",
        size: "34 pt de altura",
        where: "Embaixo, ao centro, acima da barra de tarefas",
        bestFor: "Um só indicador para chamadas e ditado",
        mic: "Aponte para o microfone para trocar, ou para o ponto vermelho para Pausar, Marcador e Ata.",
        note: "Não aparece no compartilhamento de tela.",
      };
}

export function placardFor(wing: Wing, id: string, hasNotch: boolean): Placard {
  return wing === "dictation"
    ? dictationPlacard(id as DictationIndicatorStyle, hasNotch)
    : meetingPlacard(id as MeetingIndicatorStyle, hasNotch);
}

export const WING_LABEL: Record<Wing, string> = { dictation: "Ditado", meetings: "Reuniões" };

/** What a screen reader hears when you arrive at an exhibit. */
export function exhibitAnnouncement(state: MuseumState, inUse: Record<Wing, string>, hasNotch: boolean): string {
  const list = exhibitsIn(state.wing);
  const i = wrapIndex(state.index[state.wing], list.length);
  const name = placardFor(state.wing, list[i], hasNotch).name;
  const status = list[i] === inUse[state.wing] ? "Em uso." : "Fora de uso.";
  return isWindowsPlatform()
    ? `${name}, ${i + 1} de ${list.length}. ${status}`
    : `${name}, ${i + 1} de ${list.length}, ala ${WING_LABEL[state.wing]}. ${status}`;
}

/* ── where the mic tooltip goes (mirrors MicroMicDisplayPolicy in Swift) ── */

export type TipEdge = "above" | "below" | "left" | "right";

/** The side of a dictation indicator its mic tooltip sits on: away from the
 *  edge it hugs. The orb follows its resting spot (x, y run 0–1 from the
 *  bottom-left, like `glassOrbPositionX/Y`). */
export function micTipEdge(id: DictationIndicatorStyle, orb?: { x: number; y: number }): TipEdge {
  switch (id) {
    case "leftMarginSliver":
      return "right";
    case "windowCornerPip":
    case "menuBarGlyph":
    case "notch":
      return "below";
    case "caretDot":
    case "bezelSlit":
    case "cornerChamfer":
    case "bottomPill":
      return "above";
    case "glassOrb": {
      const x = orb?.x ?? 0.5;
      const y = orb?.y ?? 0;
      if (Math.abs(y - 0.5) <= 0.25) {
        if (x <= 0.15) return "right";
        if (x >= 0.85) return "left";
      }
      return y > 0.5 ? "below" : "above";
    }
  }
}
