import { useState } from "react";
import type { PersonalizationStatus } from "../bridge";
import { SettingsSection } from "./SettingsLayout";

// The "Share correction examples" (cloud examples) row is hidden: this build has
// no cloud personalization. The setting and its bridge method stay untouched.

/** Shown instead of the bridge's English `disclosureLocalMemory`. */
export const LOCAL_MEMORY_DISCLOSURE = "Os termos aprendidos e os hábitos de formatação ficam guardados só neste computador.";

export function PersonalizationResetRow({
  onReset,
}: {
  onReset: () => Promise<void>;
}) {
  const [confirmReset, setConfirmReset] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [resetDone, setResetDone] = useState(false);

  const handleConfirm = async () => {
    setResetting(true);
    try {
      await onReset();
      setConfirmReset(false);
      setResetDone(true);
    } finally {
      setResetting(false);
    }
  };

  return (
    <>
      <div className="set">
        <div>
          <b>Redefinir a memória aprendida</b>
          <small>Apaga os termos aprendidos, os hábitos de escrita e as regras de formatação guardados neste computador.</small>
        </div>
        {confirmReset ? (
          <div className="wr-link-acts">
            <button
              className="btn sm danger"
              type="button"
              disabled={resetting}
              onClick={handleConfirm}
            >
              {resetting ? "Redefinindo…" : "Confirmar"}
            </button>
            <button
              className="btn g sm"
              type="button"
              disabled={resetting}
              onClick={() => setConfirmReset(false)}
            >
              Cancelar
            </button>
          </div>
        ) : (
          <button
            className="btn s sm"
            type="button"
            onClick={() => {
              setResetDone(false);
              setConfirmReset(true);
            }}
          >
            Redefinir…
          </button>
        )}
      </div>
      {resetDone && <small role="status">Memória de personalização redefinida.</small>}
    </>
  );
}

export function PersonalizationPrivacyCard({
  pers,
  onReset,
}: {
  pers: PersonalizationStatus | null;
  onReset: () => Promise<void>;
}) {
  return (
    <SettingsSection title="Personalização" description={LOCAL_MEMORY_DISCLOSURE} id="personalization">
      {pers && <PersonalizationResetRow onReset={onReset} />}
    </SettingsSection>
  );
}
