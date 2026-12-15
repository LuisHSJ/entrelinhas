import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { useHotkeyInfo } from "../hotkeys";
import { useWelcome, type WelcomeCardId } from "../welcome";
import { Icons } from "./Icons";
import { Keys } from "./Keys";
import { Mark } from "./Mark";
import "./welcome.css";
import { isWindowsPlatform, revealLabel } from "../platform";

// First-visit cards: one per section, inline above the content, never a modal.
// Closing one is remembered (welcome.ts), so each shows until you close it.

const EXIT_MS = 160;
const FOCUSABLE = "button:not(:disabled), [href], input, select, textarea, [tabindex]:not([tabindex='-1'])";

function prefersReducedMotion(): boolean {
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** The card shell: eyebrow, title, body, and a close button that remembers. */
function WelcomeCard({ id, label, eyebrow, title, compact, className, children }: {
  id: WelcomeCardId; label: string; eyebrow: ReactNode; title: string; compact?: boolean; className?: string; children: ReactNode;
}) {
  const { open, dismiss } = useWelcome(id);
  const [leaving, setLeaving] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const titleId = useId();
  const ref = useRef<HTMLElement>(null);
  const dismissRef = useRef(dismiss);
  dismissRef.current = dismiss;
  // Unmounted mid-exit (e.g. navigating away): still remember the close.
  useEffect(() => () => {
    if (timer.current) { clearTimeout(timer.current); timer.current = null; dismissRef.current(); }
  }, []);
  if (!open) return null;
  // Keyboard focus would fall to <body> with the card gone: hand it to the next control.
  const done = () => {
    const card = ref.current;
    if (card?.contains(document.activeElement)) {
      let next = card.nextElementSibling;
      while (next && !next.matches(FOCUSABLE) && !next.querySelector(FOCUSABLE)) next = next.nextElementSibling;
      const target = next?.matches(FOCUSABLE) ? next : next?.querySelector(FOCUSABLE);
      if (target instanceof HTMLElement) target.focus();
    }
    timer.current = null;
    dismiss();
  };
  const close = () => {
    if (leaving) return;
    if (prefersReducedMotion()) { done(); return; }
    setLeaving(true);
    timer.current = setTimeout(done, EXIT_MS);
  };
  return (
    <section ref={ref} className={"welcome" + (compact ? " compact" : "") + (className ? ` ${className}` : "") + (leaving ? " leaving" : "")} aria-labelledby={titleId} data-welcome={id}>
      <div className="welcome-h">
        <span className="eyebrow welcome-eyebrow">{eyebrow}</span>
        <button type="button" className="welcome-x" aria-label={`Fechar ${label}`} data-tip="Fechar" onClick={close}>
          <Icons.x />
        </button>
      </div>
      <h2 className="welcome-t" id={titleId}>{title}</h2>
      {children}
    </section>
  );
}

/** Home, on a new vault: what Entrelinhas is, the keys, the sidebar, and where to get help. */
export function HomeWelcome({ onOpenVault }: { onOpenVault: () => void }) {
  const hk = useHotkeyInfo();
  // fn, Control and Shift sit together at the bottom-left of a Mac keyboard;
  // a custom trigger may not, so only then do we name the corner.
  // PC keyboards put fn elsewhere (or nowhere), so Windows never names the corner.
  const corner = hk.isFn && !isWindowsPlatform();
  // hk.verb stays an internal "Hold" | "Tap" value; these are the words shown.
  const press = hk.verb === "Tap" ? "Aperte" : "Segure";
  const lede = corner
    ? "Seus ditados, memos e reuniões ficam todos aqui. Comece qualquer um deles pelo canto inferior esquerdo do teclado."
    : "Seus ditados, memos e reuniões ficam todos aqui. Comece qualquer um deles com poucas teclas.";
  return (
    <WelcomeCard id="home" label="boas-vindas" eyebrow={<><Mark size={14} />Boas-vindas ao Entrelinhas</>} title="Tudo o que você diz, num só lugar">
      <p className="welcome-p">{lede}</p>
      <ul className="welcome-shortcuts" aria-label="Atalhos">
        <li><Keys keys={[hk.triggerKey]} /><span>{press} para ditar em qualquer app</span></li>
        {hk.memoAvailable && <li><Keys keys={hk.memoKeys} /><span>{press} para gravar um memo de voz</span></li>}
        <li><span className="welcome-pill"><span className="welcome-rec" aria-hidden="true" /><span className="welcome-rec-l">Gravar</span></span><span>Reuniões: sugerimos gravar quando uma chamada começa, ou aperte Gravar no topo</span></li>
      </ul>
      <div className="welcome-sub eyebrow">Na barra lateral</div>
      <dl className="welcome-map">
        <div><dt><Icons.folder />Projetos</dt><dd>Onde você agrupa as reuniões por assunto</dd></div>
        <div><dt><Icons.company />Empresas</dt><dd>Com quem você se reuniu, por organização</dd></div>
        <div><dt><Icons.account />Pessoas</dt><dd>Todos com quem você já se reuniu</dd></div>
        <div><dt><Icons.tag />Etiquetas</dt><dd>Rótulos para achar tudo depois</dd></div>
      </dl>
      <div className="welcome-acts">
        <button type="button" className="btn s sm" onClick={onOpenVault}><Icons.vault />Abrir seu acervo</button>
      </div>
    </WelcomeCard>
  );
}

/** Vault: what it holds, that it's yours, and where it lives on disk. */
export function VaultWelcome({ onReveal }: { onReveal: () => void }) {
  return (
    <WelcomeCard id="vault" label="dica do acervo" className="at-top" eyebrow={<><Icons.vault />Seu acervo</>} title={`Seu backup, aqui no computador`}>
      <p className="welcome-p">
        Este é o seu acervo. Guardamos aqui cada ditado, memo e reunião como seu backup. Nós não temos acesso a nada disso.
      </p>
      <div className="welcome-acts">
        <button type="button" className="btn s sm" onClick={onReveal}><Icons.folder />{revealLabel()}</button>
      </div>
    </WelcomeCard>
  );
}

const SECTION_COPY: Record<"folders" | "companies" | "people" | "tags", { eyebrow: string; icon: () => ReactNode; title: string; body: string }> = {
  folders: {
    eyebrow: "Projetos", icon: Icons.folder,
    title: "Agrupe reuniões em projetos",
    body: "Arraste uma reunião até um projeto na barra lateral ou escolha um no menu ⋯ da reunião.",
  },
  companies: {
    eyebrow: "Empresas", icon: Icons.company,
    title: "Com quem você falou, por organização",
    body: "O Entrelinhas agrupa as pessoas das suas reuniões pelo e-mail de trabalho, então toda reunião com uma empresa aparece aqui.",
  },
  people: {
    eyebrow: "Pessoas", icon: Icons.account,
    title: "Uma página para cada pessoa",
    body: "Tudo o que você gravou com alguém se reúne aqui sozinho. Abra uma reunião para ver o que vocês conversaram.",
  },
  tags: {
    eyebrow: "Etiquetas", icon: Icons.tag,
    title: "Etiquetas são seus rótulos",
    body: "Adicione etiquetas a qualquer item pelo menu ⋯ e depois busque #nome para achar tudo com aquela etiqueta.",
  },
};

/** A one-paragraph card the first time you open a folder, company, person or tag. */
export function SectionWelcome({ section }: { section: keyof typeof SECTION_COPY }) {
  const c = SECTION_COPY[section];
  const Icon = c.icon;
  return (
    <WelcomeCard id={section} label={`dica de ${c.eyebrow.toLowerCase()}`} compact eyebrow={<><Icon />{c.eyebrow}</>} title={c.title}>
      <p className="welcome-p">{c.body}</p>
    </WelcomeCard>
  );
}
