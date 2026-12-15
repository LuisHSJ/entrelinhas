import { Switch } from "@base-ui/react/switch";
import type { FullSettings } from "../../bridge";
import { SettingsRow, SettingsSection } from "../../components/SettingsLayout";
import { byPlatform } from "../../platform";

type Patch = Partial<FullSettings>;

/** Indicator › Advanced: the classic notch overlay and orb colour. They only do
 *  anything with Labs › Additional indicators on, so Indicator shows them only then. */
export function LegacyOverlayControls({ s, onUpdate }: { s: FullSettings | null; onUpdate: (patch: Patch) => void }) {
  const toggle = (key: "notchHidden" | "notchIdleVisible" | "recoverableDictationIssueNoticesEnabled", title: string, description: string) => (
    <SettingsRow title={title} description={description}>
      <Switch.Root className="sw" checked={Boolean(s?.[key])} disabled={!s} onCheckedChange={(v) => onUpdate({ [key]: v })} aria-label={title}>
        <Switch.Thumb className="sw-th" />
      </Switch.Root>
    </SettingsRow>
  );
  return (
    <SettingsSection id="sec-overlay" title={byPlatform("Notch e sobreposição", "Sobreposição")} description="Para os indicadores clássicos de Experimentos.">
      {toggle("notchHidden", byPlatform("Ocultar o indicador do notch", "Ocultar a sobreposição do topo"), "Oculta a pílula no topo da tela quando o app está parado.")}
      {toggle("notchIdleVisible", "Mostrar o indicador quando parado", byPlatform("Mantém uma presença discreta no notch mesmo sem gravar.", "Mantém uma presença discreta no topo da tela mesmo sem gravar."))}
      <SettingsRow title="Estilo da sobreposição" description="Mínimo fica compacto; Expandido mostra uma prévia da transcrição ao vivo.">
        <div className="set-seg" role="group" aria-label="Estilo da sobreposição">
          <button type="button" className="set-seg-btn" aria-pressed={(s?.overlayMode ?? "notch") === "notch"} disabled={!s} onClick={() => onUpdate({ overlayMode: "notch" })}>Mínimo</button>
          <button type="button" className="set-seg-btn" aria-pressed={s?.overlayMode === "panel"} disabled={!s} onClick={() => onUpdate({ overlayMode: "panel" })}>Expandido</button>
        </div>
      </SettingsRow>
      {toggle("recoverableDictationIssueNoticesEnabled", "Mostrar avisos de falhas recuperadas", "Avisa quando o ditado se recupera de interrupções curtas de áudio ou de acessibilidade.")}
      <SettingsRow
        title={byPlatform("Cor do orbe do notch", "Cor do orbe")}
        description={s?.currentLevelName
          ? `Nível ${s.currentLevelNumber ?? 1} (${s.currentLevelName}) — ${s.totalWords?.toLocaleString("pt-BR") ?? 0} palavras`
          : "Desbloqueie mais cores à medida que dita mais palavras."}
      >
        <span className="wr-link-acts">
          <span className="set-orbs" role="radiogroup" aria-label={byPlatform("Tom do orbe do notch", "Tom do orbe")}>
            {(s?.levelColors ?? []).map((c) => {
              const active = Math.abs((s?.dictationOrbHue ?? s?.defaultOrbHue ?? 0.6) - c.hue) < 0.015;
              return (
                <button
                  key={c.index}
                  type="button"
                  role="radio"
                  className={`set-orb ${active ? "on" : ""} ${!c.unlocked ? "locked" : ""}`}
                  style={{ background: c.hex }}
                  data-tip={c.unlocked ? `${c.name} (${c.abbreviation})` : `${c.name}, desbloqueia com ${c.minWords.toLocaleString("pt-BR")} palavras`}
                  aria-label={c.name}
                  aria-checked={active}
                  disabled={!c.unlocked}
                  onClick={() => onUpdate({ dictationOrbHue: c.hue })}
                >
                  {!c.unlocked && <span className="set-orb-lock">•</span>}
                </button>
              );
            })}
          </span>
          <button type="button" className="btn g sm" disabled={!s} onClick={() => onUpdate({ dictationOrbHue: s?.defaultOrbHue ?? 0.6 })}>Redefinir</button>
        </span>
      </SettingsRow>
    </SettingsSection>
  );
}
