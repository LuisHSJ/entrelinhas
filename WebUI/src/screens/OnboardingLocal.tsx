import type { OnboardingSnapshot } from "../bridge";
import { LocalSetup, type LocalPart } from "../components/LocalSetup";

// The welcome guide's "Privacidade" step: may anything use the cloud? Whoever says no gets the
// list of models that make up for it, right there.

/** One of the two answers; a real radio underneath. */
function Choice({ checked, disabled, title, desc, onPick }: {
  checked: boolean; disabled: boolean; title: string; desc: string; onPick: () => void;
}) {
  return (
    <label className="onb-choice" data-checked={checked || undefined}>
      <input type="radio" name="onb-cloud" checked={checked} disabled={disabled} onChange={onPick} />
      <span className="onb-choice-w">
        <b>{title}</b>
        <small>{desc}</small>
      </span>
    </label>
  );
}

export function LocalStep({ snap, busy, onPick, onLeft }: {
  snap: OnboardingSnapshot; busy: boolean;
  onPick: (localOnly: boolean) => void;
  /** The models still to download, for the guide's "Baixar e continuar". */
  onLeft: (left: LocalPart[]) => void;
}) {
  return (
    <section className="onb-stage" aria-labelledby="onb-h">
      <h1 id="onb-h" className="onb-title">O Entrelinhas pode usar a nuvem?</h1>
      <p className="onb-lead">Dá para mudar depois, nas Configurações.</p>
      <div className="onb-choices" role="radiogroup" aria-labelledby="onb-h">
        <Choice
          checked={snap.localOnly}
          disabled={busy}
          onPick={() => onPick(true)}
          title="Não, 100% local"
          desc="Nada do que você fala, ouve ou escreve sai deste computador. Ditado, reuniões, atas e legendas ao vivo são feitos aqui. A interpretação fica desligada."
        />
        <Choice
          checked={!snap.localOnly}
          disabled={busy}
          onPick={() => onPick(false)}
          title="Sim, quando eu conectar"
          desc="O ditado continua aqui. Interpretação, legendas e IAs na nuvem só funcionam com uma chave ou assinatura sua."
        />
      </div>
      {snap.localOnly && <div className="set-card onb-local"><LocalSetup onLeft={onLeft} /></div>}
    </section>
  );
}

/** The step's buttons: with models missing, going on starts their downloads, and leaving them for
 *  later is the quiet choice. */
export function LocalStepActions({ missing, disabled, onContinue }: { missing: boolean; disabled: boolean; onContinue: (download: boolean) => void }) {
  return (
    <>
      {missing && (
        <button className="btn g" type="button" disabled={disabled} onClick={() => onContinue(false)}
          data-tip="Os modelos ficam em Configurações › Privacidade">
          Baixar depois
        </button>
      )}
      <button className="btn p" type="button" disabled={disabled} onClick={() => onContinue(missing)}>
        {missing ? "Baixar e continuar" : "Continuar"}
      </button>
    </>
  );
}
