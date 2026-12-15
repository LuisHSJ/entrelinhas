import { useCallback, useEffect, useRef, useState } from "react";
import { call } from "../bridge";

/** Picks a trigger by pressing it: any key not used for typing, or an extra
 *  mouse button. The app listens (a page can't see a side button without going
 *  back, nor some keys at all), and keeps that one press from everything else. */
export function KeyCapture({
  label = "Escolher…",
  className = "btn s",
  disabled,
  onPick,
}: {
  label?: string;
  className?: string;
  disabled?: boolean;
  onPick: (id: string) => void;
}) {
  const [listening, setListening] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  // Which round of listening is current; a stopped round's late answer is ignored.
  const round = useRef(0);

  const stop = useCallback(() => {
    round.current++;
    setListening(false);
    void call("hotkeys.cancelCapture").catch(() => undefined);
  }, []);

  const start = async () => {
    const mine = ++round.current;
    setListening(true);
    setMessage(null);
    try {
      for (;;) {
        const r = await call("hotkeys.capture");
        if (mine !== round.current) return;
        if (r.status === "refused") {
          setMessage(`${r.message ?? "Essa tecla não dá para usar."} Aperte outra.`);
          continue;
        }
        setListening(false);
        setMessage(null);
        if (r.status === "key" && r.id) onPick(r.id);
        return;
      }
    } catch (e) {
      if (mine !== round.current) return;
      setListening(false);
      setMessage((e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, ""));
    }
  };

  // Leaving the window or the page stops it: the next key belongs to the other app.
  useEffect(() => {
    if (!listening) return;
    window.addEventListener("blur", stop);
    return () => window.removeEventListener("blur", stop);
  }, [listening, stop]);
  useEffect(() => () => {
    round.current++;
    void call("hotkeys.cancelCapture").catch(() => undefined);
  }, []);

  return (
    <span className="key-cap-pick">
      {listening ? (
        <>
          <span className="key-cap-wait" role="status">{message ?? "Aperte a tecla ou o botão do mouse. Esc cancela."}</span>
          <button type="button" className="btn g sm" onClick={stop}>Cancelar</button>
        </>
      ) : (
        <>
          {message && <span className="key-cap-wait" role="alert">{message}</span>}
          <button type="button" className={className} disabled={disabled} onClick={() => void start()}>{label}</button>
        </>
      )}
    </span>
  );
}
