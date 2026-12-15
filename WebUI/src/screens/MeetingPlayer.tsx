import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Icons } from "../components/Icons";

/** Seconds as m:ss, or h:mm:ss past the hour. */
export function clock(total: number): string {
  const t = Math.max(0, Math.floor(Number.isFinite(total) ? total : 0));
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const s = String(t % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

const RATES = [1, 1.25, 1.5, 2];
export const SKIP = 10;

/** Where to play from: `n` changes on every request, so asking twice for the same second works. */
export interface PlayRequest {
  sec: number;
  n: number;
}

/** The meeting's recording, played in the app (served in ranges from `/meeting-audio/<id>`):
 *  ±10 s, a position bar, speed, and a click on any time in the notes or transcript. */
export function MeetingPlayer({ id, at, onClose }: { id: string; at: PlayRequest; onClose: () => void }) {
  const audio = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [rate, setRate] = useState(1);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const a = audio.current;
    if (!a) return;
    const go = () => {
      a.currentTime = Math.max(0, at.sec);
      void a.play().catch(() => {});
    };
    if (a.readyState >= 1) go();
    else a.addEventListener("loadedmetadata", go, { once: true });
    return () => a.removeEventListener("loadedmetadata", go);
  }, [at.n, at.sec]);

  const skip = (delta: number) => {
    const a = audio.current;
    if (!a) return;
    const end = Number.isFinite(a.duration) ? a.duration : duration;
    a.currentTime = Math.min(Math.max(0, a.currentTime + delta), end || a.currentTime + delta);
    setTime(a.currentTime);
  };
  const toggle = () => {
    const a = audio.current;
    if (!a) return;
    if (a.paused) void a.play().catch(() => {});
    else a.pause();
  };
  const nextRate = () => {
    const next = RATES[(RATES.indexOf(rate) + 1) % RATES.length]!;
    setRate(next);
    if (audio.current) audio.current.playbackRate = next;
  };
  const onKey = (e: KeyboardEvent) => {
    if ((e.target as HTMLElement).tagName === "INPUT" && e.key !== " ") return;
    if (e.key === "ArrowLeft") { e.preventDefault(); skip(-SKIP); }
    else if (e.key === "ArrowRight") { e.preventDefault(); skip(SKIP); }
    else if (e.key === " ") { e.preventDefault(); toggle(); }
    else if (e.key === "Escape") { e.stopPropagation(); onClose(); }
  };

  return (
    <div className="md-player" role="region" aria-label="Áudio da reunião" onKeyDown={onKey}>
      <audio
        ref={audio}
        src={`/meeting-audio/${encodeURIComponent(id)}`}
        preload="metadata"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => setPlaying(false)}
        onTimeUpdate={(e) => setTime(e.currentTarget.currentTime)}
        onLoadedMetadata={(e) => setDuration(e.currentTarget.duration)}
        onDurationChange={(e) => setDuration(e.currentTarget.duration)}
        onError={() => setFailed(true)}
      />
      <button type="button" className="md-ia wide" aria-label={`Voltar ${SKIP} segundos`} data-tip={`Voltar ${SKIP} s (←)`} onClick={() => skip(-SKIP)}>
        −{SKIP} s
      </button>
      <button type="button" className="md-ia play" aria-label={playing ? "Pausar" : "Tocar"} data-tip={playing ? "Pausar (espaço)" : "Tocar (espaço)"} onClick={toggle} disabled={failed}>
        {playing ? <Icons.pause /> : <Icons.play />}
      </button>
      <button type="button" className="md-ia wide" aria-label={`Avançar ${SKIP} segundos`} data-tip={`Avançar ${SKIP} s (→)`} onClick={() => skip(SKIP)}>
        +{SKIP} s
      </button>
      {failed ? (
        <span className="md-player-time md-player-err">Não consegui abrir o áudio desta reunião.</span>
      ) : (
        <>
          <span className="md-player-time">{clock(time)} / {clock(duration)}</span>
          <input
            className="set-slider md-player-bar"
            type="range"
            min={0}
            max={Number.isFinite(duration) && duration > 0 ? duration : 0}
            step={0.1}
            value={Math.min(time, duration || 0)}
            onChange={(e) => {
              const a = audio.current;
              if (!a) return;
              a.currentTime = Number(e.target.value);
              setTime(a.currentTime);
            }}
            aria-label="Posição no áudio"
            aria-valuetext={`${clock(time)} de ${clock(duration)}`}
          />
          <button type="button" className="md-ia wide" aria-label={`Velocidade ${rate}×`} data-tip="Velocidade" onClick={nextRate}>
            {String(rate).replace(".", ",")}×
          </button>
        </>
      )}
      <button type="button" className="md-ia" aria-label="Fechar o áudio" data-tip="Fechar (Esc)" onClick={onClose}>
        <Icons.x />
      </button>
    </div>
  );
}
