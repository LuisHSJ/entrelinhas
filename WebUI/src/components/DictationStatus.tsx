import { useEffect, useRef, useState } from "react";
import { isNative, onPush, type AudioSource } from "../bridge";
import { useHotkeyInfo, type HotkeyInfo } from "../hotkeys";
import { COMMANDS_HIDDEN } from "../screens/Settings";

// The microphone's activity, shown as the wave at the end of the meeting bar. At rest the wave
// is the "Gravar um memo" button; while audio input is active (dictation, a voice command, a
// memo, or a meeting) its bars turn the brand red and move with the live microphone level.

const SOURCE_LABEL: Record<AudioSource, string> = {
  dictation: "Ditado",
  command: "Comando",
  memo: "Memo",
  meeting: "Reunião",
};

/** Raw mic RMS (≈0.02 quiet room … 0.35 loud speech) → 0…1 display level.
 *  A gentle curve so normal conversation reaches the outer rings without clipping. */
export function displayLevel(raw: number): number {
  const x = Math.max(0, Math.min(1, raw));
  if (x < 0.015) return 0;
  return Math.min(1, Math.pow((x - 0.015) / 0.3, 0.6));
}

/** Computes the headline, secondary hint, accessibility label, and tooltip copy for DictationStatus. */
export function dictationStatusCopy({
  hearing,
  activeSource,
  sourceLabel,
  micName,
  hotkey,
  commandsHidden = COMMANDS_HIDDEN,
}: {
  hearing: boolean;
  activeSource: AudioSource | null;
  sourceLabel: string | null;
  micName: string | null;
  hotkey: Pick<HotkeyInfo, "trigger" | "verb" | "commandKeys"> & { commandEnabled?: boolean };
  commandsHidden?: boolean;
}) {
  const key = hotkey.trigger;
  let headline: string;
  let detail: string | null = null;
  if (hearing) {
    headline =
      activeSource === "dictation" ? "Ouvindo o ditado"
      : activeSource === "command" ? "Ouvindo um comando"
      : activeSource === "memo" ? "Gravando um memo"
      : activeSource === "meeting" ? "Gravando uma reunião"
      : "Microfone ativo";
    if (activeSource === "dictation") detail = `Solte ${key} para colar`;
    else if (activeSource === "command") detail = "Solte para enviar ao seu agente de IA";
  } else {
    headline = hotkey.verb === "Tap" ? `Aperte ${key} para ditar` : `Segure ${key} para ditar`;
    detail = commandsHidden || hotkey.commandEnabled === false ? null : `${hotkey.commandKeys.join(" + ")} para um comando de voz`;
  }
  const ariaLabel = hearing
    ? `${sourceLabel ?? "Microfone"} ${activeSource === "meeting" ? "ativa" : "ativo"}${micName ? ` · ${micName}` : ""}`
    : `Pronto para ditar. ${headline}`;
  const tipText = [headline, micName, detail].filter(Boolean).join(" · ");
  return { headline, detail, ariaLabel, tipText };
}

/** Swift `mic.level` payloads arrive already dB-linearized and curved via
 *  `perceptualMicLevel(pow(dB, 0.55))` where quiet room noise sits ~0.25–0.40
 *  and speech spans ~0.55–0.92. Rescale once without double-compressing. */
export function normalizeNativeLevel(perceptual: number): number {
  const x = Math.max(0, Math.min(1, perceptual));
  if (x < 0.32) return 0;
  return Math.min(1, (x - 0.32) / 0.62);
}

/** Whether the microphone is in use, by what, and how loud it hears right now. */
export function useMicActivity({
  recording,
  source: initialSource = null,
  micName: initialMicName = null,
  meetingRecording = false,
}: {
  recording: boolean;
  source?: AudioSource | null;
  micName?: string | null;
  meetingRecording?: boolean;
}) {
  const hotkey = useHotkeyInfo();
  const [level, setLevel] = useState(0);
  const [pushActive, setPushActive] = useState(false);
  const [source, setSource] = useState<AudioSource | null>(initialSource);
  const [micName, setMicName] = useState<string | null>(initialMicName);
  const decayTimer = useRef<number | undefined>(undefined);
  const lastNativePushAt = useRef(0);
  // Smoothed level: fast attack, slower release, so rings feel alive instead of flickering.
  const smooth = useRef(0);

  useEffect(() => { setSource(initialSource); }, [initialSource]);
  useEffect(() => { setMicName(initialMicName); }, [initialMicName]);

  useEffect(() => {
    if (!isNative) return;
    const applyLevel = (target: number) => {
      const prev = smooth.current;
      smooth.current = target > prev ? prev + (target - prev) * 0.65 : prev + (target - prev) * 0.25;
      setLevel(smooth.current);
    };
    const reset = () => {
      clearTimeout(decayTimer.current);
      smooth.current = 0;
      setLevel(0);
      setPushActive(false);
    };
    const off = onPush((e) => {
      if (e.name === "mic.level") {
        lastNativePushAt.current = Date.now();
        clearTimeout(decayTimer.current);
        applyLevel(normalizeNativeLevel(e.payload.level));
        if (e.payload.active !== undefined) setPushActive(e.payload.active);
        if (e.payload.source !== undefined) setSource(e.payload.source);
        if (e.payload.micName !== undefined) setMicName(e.payload.micName);
        decayTimer.current = window.setTimeout(() => {
          smooth.current = 0;
          setLevel(0);
          setPushActive(false);
        }, 700);
      } else if (e.name === "recording.changed") {
        if (e.payload.source !== undefined) setSource(e.payload.source);
        if (e.payload.micName !== undefined) setMicName(e.payload.micName);
        if (!e.payload.isRecording) {
          reset();
        }
      }
    });
    return () => {
      clearTimeout(decayTimer.current);
      off();
    };
  }, []);

  useEffect(() => {
    if (isNative) {
      if (!recording && !meetingRecording) {
        const settleTimer = window.setTimeout(() => {
          if (Date.now() - lastNativePushAt.current >= 350) {
            smooth.current = 0;
            setLevel(0);
            setPushActive(false);
          }
        }, 350);
        return () => clearTimeout(settleTimer);
      }
      return;
    }
    if (!recording && !meetingRecording) {
      smooth.current = 0;
      setLevel(0);
      setPushActive(false);
      return;
    }
    // Dev server and canvas: simulate conversational speech (raw RMS ~0.04–0.3).
    let t = 0;
    const sim = setInterval(() => {
      t += 0.18;
      const target = displayLevel(Math.max(0, 0.15 + Math.sin(t) * 0.09 + Math.sin(t * 3.1) * 0.06));
      const prev = smooth.current;
      smooth.current = target > prev ? prev + (target - prev) * 0.65 : prev + (target - prev) * 0.25;
      setLevel(smooth.current);
    }, 70);
    return () => clearInterval(sim);
  }, [recording, meetingRecording]);

  const activeSource: AudioSource | null = source ?? (meetingRecording ? "meeting" : recording ? "dictation" : null);
  const active = recording || meetingRecording || pushActive;
  const hearing = active || level > 0.04;
  const sourceLabel = activeSource ? SOURCE_LABEL[activeSource] : null;
  const { ariaLabel, tipText } = dictationStatusCopy({
    hearing,
    activeSource,
    sourceLabel,
    micName,
    hotkey,
  });

  return { level, hearing, ariaLabel, tipText };
}

/** Each bar: how tall it may get (the middle one tallest) and how fast it wobbles. */
const WAVE_BARS = [
  { shape: 0.5, speed: 1.7 },
  { shape: 0.8, speed: 1.1 },
  { shape: 1, speed: 0.8 },
  { shape: 0.8, speed: 1.3 },
  { shape: 0.5, speed: 1.9 },
];

/** The wave while the microphone is in use: five bars that follow the voice. It says what is
 *  listening and through which microphone in its tooltip; it is a meter, not a button. */
export function MicWave({ level, label, tip }: { level: number; label: string; tip: string }) {
  const loud = Math.max(level, 0.05);
  return (
    <span className="mc-wave" role="img" aria-label={label} tabIndex={0} data-tip={tip}>
      {WAVE_BARS.map((bar, i) => {
        // The level never sits still while someone speaks, so it also drives each bar's wobble.
        const wobble = 0.65 + 0.35 * Math.abs(Math.sin(level * 37 * bar.speed + i));
        return <i key={bar.speed} style={{ height: `${Math.round(3 + loud * bar.shape * wobble * 15)}px` }} />;
      })}
    </span>
  );
}
