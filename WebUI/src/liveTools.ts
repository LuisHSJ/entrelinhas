import { useCallback, useEffect, useState } from "react";
import { call, onPush, type CaptionsStatus, type InterpretStatus, type LiveMeeting } from "./bridge";

// The two things Entrelinhas does live, during a call: the subtitle bar (Soniox or this
// computer's own models hear what it plays and translate it) and simultaneous interpretation (hold the talk key, the
// meeting hears you in its language). Settings keep the details; this is what the top bar, the
// live meeting card and Ctrl+K need to show their state and turn them on or off.

/** Soniox's real-time price per hour of audio, translation included
 *  (soniox.com/pricing, stt-rt-v6, June 2026; checked 9/12/2026). Billed on the user's own key. */
export const SONIOX_USD_PER_HOUR = 0.12;

/** "US$ 0,12": the hourly cost of one Soniox stream, or of several at once (a call heard mic
 *  and call apart is two). */
export function sonioxPerHour(streams = 1): string {
  return `US$ ${(SONIOX_USD_PER_HOUR * streams).toFixed(2).replace(".", ",")}`;
}

/** Who is transcribing the meeting being recorded, and what it costs. Mic only (a meeting in the
 *  room) is one stream; a call, heard mic and call apart, is two. */
export function transcriberLine(live: Pick<LiveMeeting, "liveTranscriber" | "systemAudio"> | null | undefined): string | null {
  if (live?.liveTranscriber === "soniox") {
    return `O Soniox transcreve ao vivo, cerca de ${sonioxPerHour(live.systemAudio === false ? 1 : 2)} por hora.`;
  }
  if (live?.liveTranscriber === "local") return "Transcrita neste computador quando a reunião acabar.";
  return null;
}

/** Where the subtitles are: "nomodels" can't start, because they would be made on this computer
 *  (no Soniox key, the 100% local mode, or by choice) and its models aren't here. */
export type CaptionsState = "nomodels" | "off" | "on" | "paused" | "error";

export function captionsState(st: CaptionsStatus | null): CaptionsState {
  if (!st) return "off";
  if (st.running && st.error) return "error";
  if (st.running) return st.paused ? "paused" : "on";
  if (st.engine === "local" && !st.draftModels.installed) return "nomodels";
  return st.error ? "error" : "off";
}

const listeningLine = (device: string | null | undefined) => (device ? `Ligadas, ouvindo ${device}.` : "Ligadas.");

/** "1,5 GB": the models that make the subtitles on this computer. */
export const captionModelsSize = (st: CaptionsStatus): string => `${(st.draftModels.megabytes / 1000).toFixed(1).replace(".", ",")} GB`;

function noModelsLine(st: CaptionsStatus): string {
  const { progress } = st.draftModels;
  if (progress !== null) return `Baixando os modelos das legendas: ${Math.round(progress * 100)}%.`;
  if (st.blocked || st.hasKey) return `Faltam os modelos das legendas (${captionModelsSize(st)}).`;
  return `Baixe os modelos (${captionModelsSize(st)}) ou adicione a chave do Soniox.`;
}

/** One line on the subtitles' state, for the panel and screen readers. */
export function captionsLine(st: CaptionsStatus | null): string {
  if (!st) return "Desligadas.";
  const local = st.engine === "local";
  switch (captionsState(st)) {
    case "nomodels":
      return noModelsLine(st);
    case "on":
      return listeningLine(st.device);
    case "paused":
      return local ? "Em pausa enquanto nada toca." : "Em pausa enquanto nada toca. O Soniox não cobra a pausa.";
    case "error":
      return st.error ?? "As legendas pararam.";
    case "off":
      return local
        ? "Desligadas. São feitas neste computador, sem custo."
        : `Desligadas. Ligadas, custam cerca de ${sonioxPerHour()} por hora no Soniox.`;
  }
}

/** Where interpretation is: "blocked" can't be turned on (no Soniox key); "localonly" neither
 *  (the 100% local mode). */
export type InterpretState = "localonly" | "blocked" | "off" | "on" | "problem";

export function interpretState(st: InterpretStatus | null): InterpretState {
  if (!st) return "off";
  if (st.blocked) return "localonly";
  if (!st.hasSonioxKey) return "blocked";
  if (!st.enabled) return "off";
  return st.problem ? "problem" : "on";
}

/** The talk key and the meeting's language, with stand-ins until the status loads. */
function keyAndLanguage(st: InterpretStatus | null): { key: string; lang: string } {
  return { key: st?.talkKeyLabel ?? "a tecla", lang: st?.targetName ?? "outro idioma" };
}

/** "Segure Ctrl direito para falar em inglês." and the like. */
export function interpretLine(st: InterpretStatus | null): string {
  const { key, lang } = keyAndLanguage(st);
  switch (interpretState(st)) {
    case "localonly":
      return "Desligada: usa a nuvem, e o modo 100% local está ligado.";
    case "blocked":
      return "Precisa da chave do Soniox, a mesma das legendas.";
    case "on":
      return `Segure ${key} para falar em ${lang}.`;
    case "problem":
      return st?.problem ?? "A interpretação não está pronta.";
    case "off":
      return st ? `Desligada. Ligada, você segura ${key} e a reunião ouve você em ${lang}.` : "Desligada.";
  }
}

/** The language the meeting hears, as a short tag ("EN"). */
export const targetTag = (st: InterpretStatus | null): string => (st?.target ?? "").slice(0, 2).toUpperCase();

export interface LiveTools {
  captions: CaptionsStatus | null;
  interpret: InterpretStatus | null;
  busy: "captions" | "interpret" | null;
  error: string | null;
  /** Starts or stops the subtitle bar. When it can't start ("nomodels") it does nothing; callers
   *  send the user to Configurações instead. */
  toggleCaptions: () => Promise<void>;
  setInterpreting: (on: boolean) => Promise<void>;
  clearError: () => void;
}

export function useLiveTools(): LiveTools {
  const [captions, setCaptions] = useState<CaptionsStatus | null>(null);
  const [interpret, setInterpret] = useState<InterpretStatus | null>(null);
  const [busy, setBusy] = useState<LiveTools["busy"]>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    call("captions.status").then(setCaptions).catch(() => undefined);
    call("interpret.status").then(setInterpret).catch(() => undefined);
    return onPush((e) => {
      if (e.name === "captions.changed") {
        setCaptions(e.payload);
        // The Soniox key lives with the subtitles; interpretation needs it too.
        call("interpret.status").then(setInterpret).catch(() => undefined);
      }
      if (e.name === "interpret.changed") setInterpret(e.payload);
    });
  }, []);

  const toggleCaptions = useCallback(async () => {
    if (!captions || captionsState(captions) === "nomodels") return;
    setBusy("captions");
    setError(null);
    try {
      setCaptions(await call(captions.running ? "captions.stop" : "captions.start"));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(null);
    }
  }, [captions]);

  const setInterpreting = useCallback(async (on: boolean) => {
    setBusy("interpret");
    setError(null);
    try {
      setInterpret(await call("interpret.set", { enabled: on }));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(null);
    }
  }, []);

  const clearError = useCallback(() => setError(null), []);

  return { captions, interpret, busy, error, toggleCaptions, setInterpreting, clearError };
}
