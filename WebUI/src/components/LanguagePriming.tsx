import type { ReactNode } from "react";
import type { FullSettings } from "../bridge";
import { Icons } from "./Icons";
import { SettingsRow, SettingsSection } from "./SettingsLayout";
import { languageLabel, normalizePrimedLanguages } from "../modelRecommend";
import { byPlatform, modShortcut } from "../platform";

// Settings › Dictation and Settings › Speech Models › Languages.
//
// You prime up to two languages you switch between. The next dictation's
// language is then one click: [ Auto ] [ English ] [ German ]. So when you know
// you're about to speak German, one click primes it before you press the key.

/** Every language a dictation can be locked to, in the order the menus list them. */
export const LANGUAGE_CODES = [
  "pt", "en", "es", "de", "fr", "it", "nl", "sv", "da", "fi", "pl", "cs", "el", "hu", "ro", "tr", "ru",
  "ar", "hi", "ja", "ko", "zh", "yue", "th", "vi", "id", "ms", "fil", "fa", "mk",
] as const;

type LangSettings = Pick<FullSettings, "transcriptionLanguage" | "primedLanguages">;
export type LanguagePatch = { transcriptionLanguage?: string; primedLanguages?: string[] };

/** The patch for new primed languages. The next-dictation language follows a slot
 *  you changed (so German → French in slot 2 moves the switch to French); Auto stays Auto. */
export function primedLanguagesPatch(s: LangSettings | null, next: readonly string[]): LanguagePatch {
  const before = normalizePrimedLanguages(s?.primedLanguages);
  const primed = normalizePrimedLanguages(next);
  const active = (s?.transcriptionLanguage ?? "auto").trim().toLowerCase() || "auto";
  const patch: LanguagePatch = { primedLanguages: primed };
  if (active !== "auto" && before.includes(active) && !primed.includes(active)) {
    const slot = before.indexOf(active);
    const follow = primed[slot] ?? primed[0];
    if (follow) patch.transcriptionLanguage = follow;
  }
  return patch;
}

/** The one-click choices: Auto, the primed languages, and the current language if it isn't primed. */
export function nextDictationChoices(s: LangSettings | null): string[] {
  const primed = normalizePrimedLanguages(s?.primedLanguages);
  const active = (s?.transcriptionLanguage ?? "auto").trim().toLowerCase() || "auto";
  const out = ["auto", ...primed];
  if (!out.includes(active)) out.push(active);
  return out;
}

function LanguageSelect({
  label,
  value,
  exclude,
  disabled,
  noneLabel,
  onChange,
}: {
  label: string;
  value: string;
  exclude?: string;
  disabled?: boolean;
  noneLabel: string;
  onChange: (code: string) => void;
}) {
  const codes: string[] = LANGUAGE_CODES.filter((c) => c !== exclude);
  if (value && !codes.includes(value)) codes.unshift(value);
  return (
    <span className="set-select-wrap">
      <select className="set-select" aria-label={label} disabled={disabled} value={value} onChange={(e) => onChange(e.target.value)}>
        <option value="">{noneLabel}</option>
        {codes.map((c) => <option key={c} value={c}>{languageLabel(c)}</option>)}
      </select>
      <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
    </span>
  );
}

/** The Languages section: the next dictation's language, and the two primed languages. */
export function LanguagePrimingSection({
  s,
  onUpdate,
  title = "Idiomas",
  description = "Deixe prontos até dois idiomas que você alterna. Os modelos e os avisos passam a considerar os dois.",
  anchor = "sec-languages",
  warning,
  footer,
}: {
  s: LangSettings | null;
  onUpdate: (patch: LanguagePatch) => void;
  title?: string;
  /** Section id other screens link to (kept stable, not derived from the translated title). */
  anchor?: string;
  description?: ReactNode;
  /** A mismatch between the model in use and these languages. */
  warning?: ReactNode;
  /** Extra rows under the slots (Speech Models puts its setup here). */
  footer?: ReactNode;
}) {
  const primed = normalizePrimedLanguages(s?.primedLanguages);
  const active = (s?.transcriptionLanguage ?? "auto").trim().toLowerCase() || "auto";
  const [first = "", second = ""] = primed;
  const setPrimed = (next: string[]) => onUpdate(primedLanguagesPatch(s, next));
  const quickHint = byPlatform(
    `Troque aqui, pela barra de menus, pela pílula ou com ${modShortcut("K")}.`,
    `Troque aqui, pela bandeja do sistema ou com ${modShortcut("K")}.`,
  );

  return (
    <SettingsSection
      title={title}
      description={description}
      id={anchor}
      action={
        primed.length > 0 ? (
          <>
            {primed.length === 2 && (
              <button type="button" className="btn g sm" disabled={!s} onClick={() => setPrimed([second, first])}>
                <Icons.repeat />Inverter
              </button>
            )}
            <button type="button" className="btn g sm" disabled={!s} onClick={() => setPrimed([])}>
              Limpar
            </button>
          </>
        ) : undefined
      }
    >
      {primed.length > 0 ? (
        <SettingsRow title="Próximo ditado" description={quickHint} className="lp-next">
          <div className="set-seg lp-seg" role="group" aria-label="Idioma do próximo ditado">
            {nextDictationChoices(s).map((code) => (
              <button
                key={code}
                type="button"
                className="set-seg-btn"
                aria-pressed={active === code}
                disabled={!s}
                onClick={() => { if (active !== code) onUpdate({ transcriptionLanguage: code }); }}
              >
                {code === "auto" ? "Auto" : languageLabel(code)}
              </button>
            ))}
          </div>
        </SettingsRow>
      ) : (
        <SettingsRow title="Idioma do ditado" description="Detecte automaticamente ou fixe todo ditado em um idioma.">
          <span className="set-select-wrap">
            <select
              className="set-select"
              aria-label="Idioma do ditado"
              disabled={!s}
              value={active}
              onChange={(e) => onUpdate({ transcriptionLanguage: e.target.value })}
            >
              <option value="auto">Detecção automática</option>
              {!LANGUAGE_CODES.includes(active as (typeof LANGUAGE_CODES)[number]) && active !== "auto" && (
                <option value={active}>{languageLabel(active)}</option>
              )}
              {LANGUAGE_CODES.map((c) => <option key={c} value={c}>{languageLabel(c)}</option>)}
            </select>
            <span className="set-select-chev" aria-hidden="true"><Icons.chevDown /></span>
          </span>
        </SettingsRow>
      )}

      <SettingsRow
        title="Idioma principal"
        description={first ? `Opção 1 · ${languageLabel(first)} fica a um clique.` : "O idioma em que você mais dita."}
      >
        <LanguageSelect
          label="Idioma principal"
          value={first}
          exclude={second || undefined}
          disabled={!s}
          noneLabel="Nenhum"
          onChange={(code) => setPrimed(code ? [code, second] : second ? [second] : [])}
        />
      </SettingsRow>

      <SettingsRow
        title="Idioma secundário"
        description={
          second
            ? `Opção 2 · troque para ${languageLabel(second).toLowerCase()} antes de falar nele.`
            : first
              ? "Deixe pronto um segundo idioma para alternar, como inglês ao lado do português."
              : "Escolha primeiro um idioma principal."
        }
      >
        <LanguageSelect
          label="Idioma secundário"
          value={second}
          exclude={first || undefined}
          disabled={!s || !first}
          noneLabel={first ? "Adicionar um idioma…" : "Nenhum"}
          onChange={(code) => setPrimed(code ? [first, code] : [first])}
        />
      </SettingsRow>

      {warning && (
        <div className="set-warn lp-warn" role="status">
          <span className="mdl-tag mismatch">Incompatível</span>
          <span>{warning}</span>
        </div>
      )}
      {footer}
    </SettingsSection>
  );
}

/** "Inglês · Alemão", "Detecção automática", for overview rows and summaries. */
export function primedSummary(s: LangSettings | null): string {
  const primed = normalizePrimedLanguages(s?.primedLanguages);
  if (primed.length) return primed.map((c) => languageLabel(c)).join(" · ");
  return languageLabel(s?.transcriptionLanguage ?? "auto");
}
