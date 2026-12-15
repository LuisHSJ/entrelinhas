import { useEffect, useRef, useState } from "react";
import { Popover } from "@base-ui/react/popover";
import { Tooltip } from "@base-ui/react/tooltip";
import { call, type AudioSource } from "../bridge";
import { MicWave, useMicActivity } from "./DictationStatus";
import { autoStopHeadline, autoStopLeft, clock, elapsed, eventStatus, liveElapsed, relative, useMeetings } from "../meetings";
import { isWindowsPlatform } from "../platform";
import { BrandMark } from "./AppLogo";
import { Icons } from "./Icons";
import { MicPicker, Notes } from "./MeetingPanel";
import { LiveToolsRow, type LiveSettingsAnchor } from "./LiveTools";
import { transcriberLine, type LiveTools } from "../liveTools";

// Top-centre controller: one pill that answers "what's my recording situation?"
// and starts or stops anything right there — a meeting (calendar event or
// room), a quick memo, or the live controls of a meeting in progress. Click it
// for today's schedule; while a meeting records, the popover holds its notes,
// mic, pause, bookmark and stop, so nothing needs a side panel.

const meetingCount = (n: number) => (n === 0 ? "" : `${n} ${n === 1 ? "reunião" : "reuniões"}`);

function Tip({ label, children }: { label: string; children: React.ReactElement }) {
  return (
    <Tooltip.Root>
      {/* Enforced by WebUI/src/__tests__/ui-invariants.test.ts and scripts/check_repo_invariants.py: tooltips show instantly with delay={0}. */}
      <Tooltip.Trigger render={children} delay={0} />
      <Tooltip.Portal>
        <Tooltip.Positioner side="bottom" align="center" sideOffset={8}>
          <Tooltip.Popup className="tip">{label}</Tooltip.Popup>
        </Tooltip.Positioner>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}

/** Fired to open the meeting card under the title bar from elsewhere (the Reuniões list while a
 *  meeting records, which isn't on the list until it is saved). */
export const OPEN_MEETING_CARD = "entrelinhas:open-meeting-card";

export function openMeetingCard() {
  window.dispatchEvent(new Event(OPEN_MEETING_CARD));
}

/** The stop button's clock, always as 00:12:34, so its width never jumps. */
function stopwatch(time: string): string {
  const parts = time.split(":");
  while (parts.length < 3) parts.unshift("0");
  return parts.map((p) => p.padStart(2, "0")).join(":");
}

export function MeetingController({
  onOpenMeetings,
  audioRecording = false,
  audioSource = null,
  audioStartedAt = null,
  micName = null,
  onError,
  liveTools,
  onOpenLiveSettings,
}: {
  onOpenMeetings?: () => void;
  /** Dictation/memo/command capture state from home.snapshot + recording.changed. */
  audioRecording?: boolean;
  audioSource?: AudioSource | null;
  audioStartedAt?: string | null;
  /** The microphone in use, named in the wave's tooltip. */
  micName?: string | null;
  /** Shows an error from an action here (Importar áudio) as an app notice; without it the memo error line is used. */
  onError?: (message: string) => void;
  /** Subtitles and interpretation, shown in the live meeting card. */
  liveTools?: LiveTools;
  onOpenLiveSettings?: (anchor: LiveSettingsAnchor) => void;
}) {
  const { data, busy, actionError, now, recording, focus, focusStatus, record, continueMeeting, stop, join, dismiss, startRoom, togglePause, bookmark, keepRecording } = useMeetings();
  const [open, setOpen] = useState(() => new URLSearchParams(location.search).get("meetings") === "open");
  const [memoBusy, setMemoBusy] = useState(false);
  const [memoError, setMemoError] = useState<string | null>(null);
  const [marked, setMarked] = useState(false);
  const [tick, setTick] = useState(() => Date.now());
  const popRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const show = () => setOpen(true);
    window.addEventListener(OPEN_MEETING_CARD, show);
    return () => window.removeEventListener(OPEN_MEETING_CARD, show);
  }, []);
  /** The whole pill (title and buttons): the panel centres under it, not under the title alone. */
  const pillRef = useRef<HTMLDivElement>(null);

  const memoOn = audioRecording && audioSource === "memo";
  const livePaused = Boolean(data?.live?.paused);
  const mic = useMicActivity({ recording: Boolean(audioRecording), source: audioSource, micName, meetingRecording: recording && !livePaused });
  useEffect(() => {
    if (!memoOn) return;
    const id = setInterval(() => setTick(Date.now()), 500);
    return () => clearInterval(id);
  }, [memoOn]);
  useEffect(() => { if (!marked) return; const id = setTimeout(() => setMarked(false), 1600); return () => clearTimeout(id); }, [marked]);
  useEffect(() => { if (!memoError) return; const id = setTimeout(() => setMemoError(null), 4000); return () => clearTimeout(id); }, [memoError]);

  if (!data) return <div className="mc-slot" data-drag />;
  const live = data.live;
  const events = data.events;
  const processing = live?.phase === "processing";
  const winError = isWindowsPlatform() && live?.phase === "error";

  const startMemo = async () => {
    setMemoBusy(true);
    setMemoError(null);
    try { await call("memo.record"); } catch (e) { setMemoError(e instanceof Error ? e.message : String(e)); } finally { setMemoBusy(false); }
  };
  const stopMemo = async () => {
    setMemoBusy(true);
    try { await call("memo.stop"); } catch (e) { setMemoError(e instanceof Error ? e.message : String(e)); } finally { setMemoBusy(false); }
  };
  const doBookmark = async () => setMarked(await bookmark());
  const focusNotes = () => { popRef.current?.querySelector<HTMLTextAreaElement>("textarea")?.focus(); };

  /** One click each: record/continue a meeting (the current event when there is one) or a memo. */
  const recordPair = (eventId?: string, recordedMeetingId?: string | null) => (
    <>
      {recordedMeetingId && !isWindowsPlatform() ? (
        <button className="mc-btn rec" onClick={() => continueMeeting(recordedMeetingId)} disabled={busy || memoBusy} aria-label={`Continuar ${focus?.title ?? "reunião"}`}>
          <span className="dot" />Continuar
        </button>
      ) : (
        <button className="mc-btn rec" onClick={() => record(eventId, !eventId && data?.recentContinuable ? { forceNew: true } : undefined)} disabled={busy || memoBusy} aria-label={eventId ? `Gravar ${focus?.title ?? "reunião"}` : "Gravar uma reunião"}>
          <span className="dot" />Gravar
        </button>
      )}
      {!mic.hearing && (
        <Tip label="Gravar um memo">
          <button className="mc-btn icon" onClick={startMemo} disabled={busy || memoBusy || audioRecording} aria-label="Gravar um memo">
            <Icons.memo />
          </button>
        </Tip>
      )}
    </>
  );

  let body: React.ReactNode;
  let action: React.ReactNode = null;

  if (live && (live.phase === "recording" || live.phase === "starting")) {
    body = (
      <>
        <span className="mc-title">{live.title ?? "Reunião"}</span>
        {live.paused && <span className="mc-meta">Pausada</span>}
      </>
    );
    action = (
      <>
        <Tip label={live.paused ? "Retomar" : "Pausar"}>
          <button className="mc-btn icon" onClick={togglePause} disabled={busy} aria-label={live.paused ? "Retomar gravação" : "Pausar gravação"}>
            {live.paused ? <Icons.play /> : <Icons.pause />}
          </button>
        </Tip>
        <button className="mc-btn stop" onClick={stop} disabled={busy} aria-label="Parar gravação"><span className={"dot" + (live.paused ? " paused" : "")} aria-hidden="true" /><span className="mc-btn-time">{stopwatch(liveElapsed(live, now))}</span>Parar</button>
      </>
    );
  } else if (memoOn) {
    body = (
      <>
        <span className="mc-title">Gravando memo</span>
      </>
    );
    action = <button className="mc-btn stop" onClick={stopMemo} disabled={memoBusy} aria-label="Parar memo"><span className="dot" aria-hidden="true" /><span className="mc-btn-time">{stopwatch(audioStartedAt ? elapsed(audioStartedAt, tick) : "0:00")}</span>Parar</button>;
  } else if (processing) {
    body = <><span className="mc-dots" aria-hidden="true"><i /><i /><i /></span><span className="mc-title">Escrevendo a ata de {live?.title ?? "a reunião"}</span></>;
  } else if (live?.phase === "error") {
    body = <><BrandMark source={{ appName: live.appName }} size={14} fallback={<Icons.meeting />} /><span className="mc-title">{live.title ?? "Reunião"}</span><span className="mc-meta">falhou</span></>;
    action = (
      <>
        <button className="mc-btn" onClick={keepRecording} disabled={busy}>Tentar de novo</button>
        <button className="mc-btn" onClick={dismiss} disabled={busy}>Dispensar</button>
      </>
    );
  } else if (live?.phase === "detecting") {
    const continuing = Boolean(live.continuingMeetingId && !isWindowsPlatform());
    body = (
      <>
        <BrandMark source={{ appName: live.appName }} size={14} fallback={<Icons.meeting />} />
        <span className="mc-title">{continuing ? (live.continuingMeetingTitle ?? live.title ?? "Reunião") : (live.title ?? "Reunião detectada")}</span>
        <span className="mc-meta">{continuing ? "retomada" : "detectada"}</span>
      </>
    );
    action = continuing
      ? <button className="mc-btn rec" onClick={() => continueMeeting(live.continuingMeetingId!)} disabled={busy}><span className="dot" />Continuar</button>
      : <button className="mc-btn rec" onClick={() => record()} disabled={busy}><span className="dot" />Gravar</button>;
  } else if (focus && (focusStatus === "now" || focusStatus === "soon")) {
    body = (
      <>
        <BrandMark source={{ url: focus.url }} size={14} fallback={<Icons.meeting />} />
        <span className="mc-title">{focus.title}</span>
        <span className="mc-meta">{relative(focus, now)}</span>
      </>
    );
    action = (
      <>
        {focus.url && <button className="mc-btn" onClick={() => join(focus.id)}>Entrar</button>}
        {recordPair(focus.id, focus.recordedMeetingId)}
      </>
    );
  } else if (focus) {
    body = <><span className="mc-meta">Próxima</span><span className="mc-time">{clock(focus.start)}</span><span className="mc-title">{focus.title}</span></>;
    action = recordPair();
  } else {
    body = <span className="mc-meta">{data.calendarAccess ? "Nenhuma outra reunião hoje" : "Reuniões"}</span>;
    action = recordPair();
  }

  const stopIn = recording ? autoStopLeft(live, now) : null;

  return (
    <div className="mc-slot" data-drag>
      <Popover.Root open={open} onOpenChange={setOpen}>
        <div className={"mc" + (recording || memoOn ? " is-rec" : "")} ref={pillRef}>
          <Popover.Trigger className="mc-main" aria-haspopup="dialog" aria-describedby="mc-hint">
            {body}
            <span id="mc-hint" hidden>{recording ? "Abre os controles da reunião em andamento" : "Abre as reuniões de hoje"}</span>
          </Popover.Trigger>
          {(action || mic.hearing) && (
            <span className="mc-actions">
              {action}
              {/* While the microphone is in use the wave takes the memo button's place and follows the voice. */}
              {mic.hearing && <MicWave level={mic.level} label={mic.ariaLabel} tip={mic.tipText} />}
            </span>
          )}
        </div>
        {memoError && <span className="sr-only" role="alert">{memoError}</span>}
        {!open && actionError && <span className="sr-only" role="alert">{actionError}</span>}
        <Popover.Portal>
          <Popover.Positioner anchor={pillRef} side="bottom" align="center" sideOffset={8}>
            <Popover.Popup className="mc-pop" ref={popRef} initialFocus={(type) => (type === "keyboard" ? true : popRef.current)}>
              {recording && live && (
                <section className="mc-live" aria-label="Reunião em andamento">
                  <div className="mc-live-h">
                    <span className={"mc-rec" + (live.paused ? " paused" : "")} aria-hidden="true" />
                    <span className="mc-live-t">{live.title ?? "Reunião"}</span>
                    <span className="mc-time">{liveElapsed(live, now)}</span>
                  </div>
                  <div className="mc-live-a">
                    <button className="btn s sm" onClick={togglePause} disabled={busy}>{live.paused ? <><Icons.play />Retomar</> : <><Icons.pause />Pausar</>}</button>
                    <button className="btn s sm" onClick={doBookmark} disabled={live.paused} aria-label="Marcar este momento">{marked ? <><Icons.check />Marcado</> : <><Icons.bookmark />Marcador</>}</button>
                    <button className="btn s sm" onClick={focusNotes}><Icons.notes />Ata</button>
                    <span className="mc-live-sp" />
                    <button className="btn p sm" onClick={stop} disabled={busy}><span className="mp-sq" />Parar</button>
                  </div>
                  <span className="sr-only" role="status">{marked ? "Marcador adicionado" : ""}</span>
                  {liveTools && <LiveToolsRow tools={liveTools} onOpenSettings={(anchor) => { setOpen(false); onOpenLiveSettings?.(anchor); }} />}
                  {transcriberLine(live) && <p className="mc-live-who">{transcriberLine(live)}</p>}
                  {stopIn != null && (
                    <div className="mp-alert mp-autostop" role="status">
                      <span>{autoStopHeadline(live)}. A gravação para em <b className="mp-count">{stopIn}s</b>.</span>
                      <button className="btn s sm" onClick={keepRecording} disabled={busy}>Continuar gravando</button>
                    </div>
                  )}
                  {(live.audioHealth || live.error) && <p className="mp-alert">{live.error ?? live.audioHealth}</p>}
                  <div className="mc-live-notes">
                    <div className="mc-live-nh"><span className="eyebrow">Ata</span><MicPicker /></div>
                    <Notes key={live.startedAt ?? "idle"} initial={live.notes ?? ""} disabled={false} session={live.startedAt ?? null} />
                  </div>
                </section>
              )}
              {live?.phase === "detecting" && (
                <section className="mc-live" aria-label="Reunião detectada">
                  <div className="mc-live-h">
                    <span className="mc-live-t">{live.continuingMeetingId && !isWindowsPlatform() ? (live.continuingMeetingTitle ?? live.title ?? "Reunião") : (live.title ?? "Reunião detectada")}</span>
                    <span className="mc-meta">{live.continuingMeetingId && !isWindowsPlatform() ? "retomada" : (live.appName ?? "")}</span>
                  </div>
                  <div className="mc-live-a">
                    {live.continuingMeetingId && !isWindowsPlatform() ? (
                      <>
                        <button className="btn p sm" onClick={() => continueMeeting(live.continuingMeetingId!)} disabled={busy}><span className="mp-dot" />Continuar</button>
                        <button className="btn s sm" onClick={() => record(undefined, { forceNew: true })} disabled={busy}>Nova gravação</button>
                      </>
                    ) : (
                      <button className="btn p sm" onClick={() => record()} disabled={busy}><span className="mp-dot" />Gravar</button>
                    )}
                    {live.canStartRoomMode && <button className="btn s sm" onClick={startRoom} disabled={busy}>Só microfone</button>}
                    <button className="btn g sm" onClick={dismiss} disabled={busy}>Agora não</button>
                  </div>
                </section>
              )}
              {winError && live && (
                <section className="mc-live" aria-label="Reunião com falha">
                  <div className="mc-live-h">
                    <span className="mc-live-t">{live.title ?? "Reunião"}</span>
                    <span className="mc-meta">falhou</span>
                  </div>
                  {live.error && <p className="mp-alert">{live.error}</p>}
                  <div className="mc-live-a">
                    <button className="btn p sm" onClick={() => { setOpen(false); void keepRecording(); }} disabled={busy}>Tentar de novo</button>
                    <button className="btn g sm" onClick={() => { setOpen(false); void dismiss(); }} disabled={busy}>Dispensar</button>
                  </div>
                </section>
              )}
              {!recording && !processing && !winError && live?.phase !== "detecting" && data.recentContinuable && !isWindowsPlatform() && (
                <div className="mp-alert mp-continue-bar" role="region" aria-label="Continuar reunião recente">
                  <span className="ttl">
                    {data.recentContinuable.interrupted ? "Interrompida: " : "Recente: "}
                    <b>{data.recentContinuable.title}</b>
                  </span>
                  <button
                    className="btn s sm"
                    onClick={() => {
                      void continueMeeting(data.recentContinuable!.id).then((err) => {
                        if (!err) setOpen(false);
                      });
                    }}
                    disabled={busy}
                  >
                    <span className="mp-dot" aria-hidden="true" />Continuar
                  </button>
                </div>
              )}
              {actionError && <p className="mp-alert" role="alert">{actionError}</p>}
              <div className="mc-pop-h">
                <span className="eyebrow">Hoje</span>
                <span className="eyebrow">{meetingCount(events.length)}</span>
              </div>
              {!data.calendarAccess && <p className="mc-empty">Conecte sua agenda em Configurações para ver as reuniões aqui.</p>}
              {data.calendarAccess && events.length === 0 && <p className="mc-empty">Nada na sua agenda hoje.</p>}
              <div className="mc-list">
                {events.map((ev) => {
                  const st = eventStatus(ev, now);
                  const canContinueEvent = Boolean(ev.recordedMeetingId && !isWindowsPlatform());
                  return (
                    <div key={ev.id} className={"mc-ev " + st}>
                      <span className="mc-ev-t">{clock(ev.start)}<br /><span>{clock(ev.end)}</span></span>
                      <span className="mc-ev-k"><BrandMark source={{ url: ev.url }} size={16} fallback={<Icons.meeting />} /></span>
                      <span className="mc-ev-w">
                        <span className="ttl">{ev.title}</span>
                        <span className="sub">{st === "now" ? "Agora" : st === "past" ? "Encerrada" : relative(ev, now)}{ev.attendees > 1 ? ` · ${ev.attendees} pessoas` : ""}</span>
                      </span>
                      {(st !== "past" || canContinueEvent) && !winError && (
                        <span className={"mc-ev-a" + (st === "now" || st === "soon" ? " show" : "")}>
                          {st !== "past" && ev.url && <button className="mc-btn" onClick={() => join(ev.id)}>Entrar</button>}
                          {!recording && (canContinueEvent ? (
                            <>
                              <button
                                className="mc-btn rec"
                                onClick={() => {
                                  void continueMeeting(ev.recordedMeetingId!).then((err) => {
                                    if (!err) setOpen(false);
                                  });
                                }}
                                disabled={busy}
                              >
                                <span className="dot" />Continuar
                              </button>
                              <button className="mc-btn" onClick={() => { setOpen(false); void record(ev.id, { forceNew: true }); }} disabled={busy}>Nova</button>
                            </>
                          ) : (
                            <button className="mc-btn rec" onClick={() => record(ev.id)} disabled={busy}>
                              <span className="dot" />Gravar
                            </button>
                          ))}
                        </span>
                      )}
                    </div>
                  );
                })}
              </div>
              <div className="mc-pop-f">
                <span className="mc-pop-fl">
                  {!recording && !processing && !winError && <button className="btn g sm" onClick={() => { setOpen(false); void record(); }} disabled={busy}><span className="mc-rec small" />Gravar reunião</button>}
                  {!recording && !memoOn && <button className="btn g sm" onClick={() => { setOpen(false); void startMemo(); }} disabled={memoBusy || audioRecording}><Icons.memo />Gravar memo</button>}
                  {memoOn && <button className="btn g sm" onClick={() => { setOpen(false); void stopMemo(); }} disabled={memoBusy}><span className="mp-sq" />Parar memo</button>}
                  {!recording && <button className="btn g sm" onClick={() => { setOpen(false); void call("meetings.importAudio").catch((e: unknown) => { const msg = e instanceof Error ? e.message : String(e); if (onError) onError(msg); else setMemoError(msg); }); }} disabled={busy}>Importar áudio…</button>}
                </span>
                {onOpenMeetings && <button className="btn g sm" onClick={() => { setOpen(false); onOpenMeetings(); }}>Todas as reuniões<Icons.chev /></button>}
              </div>
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
    </div>
  );
}
