import { Switch } from "@base-ui/react/switch";
import type { FullSettings } from "../bridge";
import { Icons } from "../components/Icons";
import { SettingsRow, SettingsSection } from "../components/SettingsLayout";
import type { SettingsPage, SettingsView } from "../settingsNav";
import { isWindowsPlatform } from "../platform";
import "../screens.css";

export type LabsFlag =
  | "labsAllIndicatorsEnabled"
  | "glassPillClearGlass"
  | "glassCircleEnabled"
  | "liveFieldStreamingEnabled"
  | "labsMeetingTagsEnabled"
  | "labsSmartAutoStopEnabled";

/** The beta flags, in the order Labs lists them. */
export const LABS_FLAGS: readonly {
  key: LabsFlag;
  title: string;
  description: string;
  windows?: boolean;
  /** The page where this option's switch lives; here it is only pointed to. */
  home?: { page: SettingsView; anchor: string; label: string };
}[] = [
  {
    key: "labsAllIndicatorsEnabled",
    title: "Indicadores extras",
    description: "Libera os nove indicadores de ditado (Notch superior, Barra superior, Orbe de vidro, Ponto no cursor, Fresta na borda e outros), os layouts clássicos da Pílula inferior e o indicador de reunião Notch superior em Indicador.",
  },
  {
    key: "glassPillClearGlass",
    title: "Pílula de vidro transparente",
    description: "Usa vidro transparente com refração e tinta adaptável na pílula de ditado e nos menus flutuantes, em vez de vidro escuro.",
  },
  {
    key: "glassCircleEnabled",
    title: "Círculo de vidro",
    description: "Reduz a Pílula de vidro a um único círculo que você arrasta para qualquer lugar da tela. Palavras ao vivo, modelos, microfones e reuniões saem dele. Redefina a posição pela bandeja do sistema.",
  },
  {
    key: "liveFieldStreamingEnabled",
    title: "Digitar ao vivo no campo de texto",
    description: "Digita as palavras no campo de texto em foco enquanto você fala e as ajusta quando você termina. Nos apps que não permitem isso, as palavras aparecem ao lado do cursor.",
  },
  {
    key: "labsMeetingTagsEnabled",
    title: "Etiquetas de reunião",
    description: "Mostra #etiquetas e os controles de etiqueta nas reuniões e no menu de organização.",
  },
  {
    key: "labsSmartAutoStopEnabled",
    title: "Parada automática inteligente",
    description: "Detecta o uso do microfone e da saída de áudio por app, acompanha os silêncios entre falas e faz contagens regressivas conforme o motivo, para parar a gravação no momento certo sem se confundir com outros sons do computador.",
    windows: true,
    home: { page: "meetings", anchor: "sec-smart-auto-stop", label: "Reuniões" },
  },
];

type FlagHome = NonNullable<(typeof LABS_FLAGS)[number]["home"]>;

function HomeLink({ home, on, onNavigate }: { home: FlagHome; on: boolean; onNavigate: (page: SettingsPage | SettingsView, anchor?: string | null) => void }) {
  return (
    <button type="button" className="btn s sm" onClick={() => onNavigate(home.page, home.anchor)}>
      {on ? "Ligada" : "Desligada"} · abrir em {home.label}
      <Icons.chev />
    </button>
  );
}

/** General › Advanced › Labs: beta flags. (The telemetry badge and row are hidden: this build sends no telemetry.) */
export function LabsSection({
  s,
  onUpdate,
  onNavigate,
}: {
  s: FullSettings | null;
  onUpdate: (patch: Partial<Record<string, boolean | number | string | string[] | null>>) => Promise<void>;
  onNavigate?: (page: SettingsPage | SettingsView, anchor?: string | null) => void;
}) {
  const onWindows = isWindowsPlatform();
  const visibleFlags = onWindows ? LABS_FLAGS.filter((f) => f.windows) : LABS_FLAGS;

  return (
    <SettingsSection
      id="sec-labs"
      title="Experimentos"
      description="Recursos em teste, que podem mudar ou ser removidos. Todos vêm desligados."
    >
      {visibleFlags.length === 0 ? (
        <SettingsRow title="Nenhum experimento no Windows por enquanto" description="Todos os estilos de indicador já estão disponíveis em Indicador.">
          <button type="button" className="btn s sm" onClick={() => onNavigate?.("indicators")}>
            Abrir Indicador
            <Icons.chev />
          </button>
        </SettingsRow>
      ) : (
        visibleFlags.map((f) => (
          <SettingsRow
            key={f.key}
            title={
              <span className="labs-title">
                <span>{f.title}</span>
                <span className="mdl-tag beta">Beta</span>
              </span>
            }
            description={f.description}
          >
            {f.home && onNavigate ? (
              // The switch lives on its own page: one place to change it, a way there from here.
              <HomeLink home={f.home} on={Boolean(s?.[f.key])} onNavigate={onNavigate} />
            ) : (
              <Switch.Root
                className="sw"
                checked={Boolean(s?.[f.key])}
                disabled={!s}
                onCheckedChange={(v) => void onUpdate({ [f.key]: v })}
                aria-label={f.title}
              >
                <Switch.Thumb className="sw-th" />
              </Switch.Root>
            )}
          </SettingsRow>
        ))
      )}
    </SettingsSection>
  );
}
