import { useEffect, useState, type ReactNode } from "react";

/**
 * A button that throws something away asks once more first: the first click swaps it for the
 * question and a way out, and the question goes away by itself after a few seconds.
 */
export function ConfirmButton({
  className,
  question,
  keep = "Manter",
  disabled,
  onConfirm,
  children,
  "aria-label": ariaLabel,
  "data-tip": dataTip,
}: {
  className: string;
  /** What the confirming button says: "Excluir?", "Apagar 2,3 GB?". */
  question: string;
  keep?: string;
  disabled?: boolean;
  onConfirm: () => void;
  children: ReactNode;
  "aria-label"?: string;
  "data-tip"?: string;
}) {
  const [asking, setAsking] = useState(false);
  useEffect(() => {
    if (!asking) return;
    const id = setTimeout(() => setAsking(false), 5000);
    return () => clearTimeout(id);
  }, [asking]);
  if (!asking) {
    return (
      <button className={className} type="button" disabled={disabled} aria-label={ariaLabel} data-tip={dataTip} onClick={() => setAsking(true)}>
        {children}
      </button>
    );
  }
  return (
    <span className="confirm-ask" role="group" aria-label={ariaLabel}>
      <button className="btn g sm confirm-yes" type="button" autoFocus disabled={disabled} onClick={() => { setAsking(false); onConfirm(); }}>
        {question}
      </button>
      <button className="btn g sm" type="button" onClick={() => setAsking(false)}>{keep}</button>
    </span>
  );
}
