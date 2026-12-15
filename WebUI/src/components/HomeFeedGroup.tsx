import type { ReactNode } from "react";
import type { FeedItem, LiveMeeting, MeetingEvent } from "../bridge";
import {
  formatFeedTime,
  upcomingHoverMeta,
  upcomingRestStatus,
  type FeedDayGroup,
  type UpcomingStatusTone,
} from "../homeFeed";
import { eventStatus } from "../meetings";
import { isWindowsPlatform } from "../platform";
import { captionsState, interpretState, type LiveTools } from "../liveTools";
import { Icons } from "./Icons";
import type { LiveSettingsAnchor } from "./LiveTools";

interface UpcomingActionsProps {
  ev: MeetingEvent;
  now: number;
  live: LiveMeeting | null | undefined;
  busy: boolean;
  recording: boolean;
  liveTools?: LiveTools;
  onOpenLiveSettings?: (anchor: LiveSettingsAnchor) => void;
  onJoin: (eventId: string) => void;
  onRecord: (eventId: string) => void;
  onContinue: (meetingId: string) => void;
  onOpenMeeting: (meetingId: string) => void;
}

function liveRowState(activeLive: LiveMeeting | null) {
  if (!activeLive) {
    return { isLiveRecording: false, isLiveProcessing: false, liveMeetingId: null };
  }
  const isLiveRecording = activeLive.phase === "recording" || activeLive.phase === "starting";
  return {
    isLiveRecording,
    isLiveProcessing: activeLive.phase === "processing",
    liveMeetingId: isLiveRecording ? (activeLive.meetingId ?? null) : null,
  };
}

function resolveUpcomingActions(ev: MeetingEvent, live: LiveMeeting | null | undefined, recording: boolean) {
  const activeLive = live && live.eventId === ev.id ? live : null;
  const { isLiveRecording, isLiveProcessing, liveMeetingId } = liveRowState(activeLive);
  const processingAny = live?.phase === "processing";
  return {
    liveMeetingId,
    isLiveProcessing,
    canStart: !isLiveRecording && !isLiveProcessing && !recording && !processingAny,
  };
}

function isEmphasizedTone(tone: UpcomingStatusTone): boolean {
  return tone === "now" || tone === "soon" || tone === "recording";
}

/** The meeting is happening (or being recorded): the moment the subtitles and the
 *  interpretation are for. */
function isLiveTone(tone: UpcomingStatusTone): boolean {
  return tone === "now" || tone === "recording" || tone === "paused";
}

function UpcomingIndicator({ tone }: { tone: UpcomingStatusTone }) {
  if (tone === "recording") return <span className="mc-rec small" aria-hidden="true" />;
  if (tone === "paused") return <span className="mc-rec small paused" aria-hidden="true" />;
  const cls = tone === "now" || tone === "soon" || tone === "processing" ? "up-ring is-next" : "up-ring";
  return <span className={cls} aria-hidden="true" />;
}

function UpcomingStartButton({
  ev,
  busy,
  onRecord,
  onContinue,
}: {
  ev: MeetingEvent;
  busy: boolean;
  onRecord: (eventId: string) => void;
  onContinue: (meetingId: string) => void;
}) {
  const recordedId = ev.recordedMeetingId && !isWindowsPlatform() ? ev.recordedMeetingId : null;
  if (recordedId) {
    return (
      <button type="button" className="mc-btn rec" disabled={busy} onClick={() => onContinue(recordedId)} aria-label={`Continuar ${ev.title}`}>
        <span className="dot" aria-hidden="true" />
        Continuar
      </button>
    );
  }
  return (
    <button type="button" className="mc-btn rec" disabled={busy} onClick={() => onRecord(ev.id)} aria-label={`Gravar ${ev.title}`}>
      <span className="dot" aria-hidden="true" />
      Gravar
    </button>
  );
}

function CaptionsRowAct({ tools, onOpenSettings }: { tools: LiveTools; onOpenSettings?: (anchor: LiveSettingsAnchor) => void }) {
  const cap = captionsState(tools.captions);
  if (cap === "nomodels") {
    if (!onOpenSettings) return null;
    const label = "Configurar as legendas";
    return (
      <button type="button" className="row-act" aria-label={label} data-tip={label} onClick={() => onOpenSettings("sec-captions")}>
        <Icons.captions />
      </button>
    );
  }
  const on = cap === "on" || cap === "paused";
  const label = on ? "Parar as legendas" : "Ligar as legendas";
  return (
    <button
      type="button"
      className={"row-act lt-act" + (on ? " on" : "")}
      aria-label={label}
      aria-pressed={on}
      data-tip={label}
      disabled={tools.busy === "captions"}
      onClick={() => void tools.toggleCaptions()}
    >
      <Icons.captions />
    </button>
  );
}

function InterpretRowAct({ tools }: { tools: LiveTools }) {
  const itp = interpretState(tools.interpret);
  if (itp === "blocked" || itp === "localonly") return null;
  const on = itp === "on" || itp === "problem";
  const label = on ? "Parar a interpretação" : `Interpretar em ${tools.interpret?.targetName ?? "outro idioma"}`;
  return (
    <button
      type="button"
      className={"row-act lt-act" + (on ? " on" : "")}
      aria-label={label}
      aria-pressed={on}
      data-tip={label}
      disabled={tools.busy === "interpret"}
      onClick={() => void tools.setInterpreting(!on)}
    >
      <Icons.interpret />
    </button>
  );
}

function JoinOpenButtons({ ev, liveMeetingId, onJoin, onOpenMeeting }: {
  ev: MeetingEvent;
  liveMeetingId: string | null;
  onJoin: (eventId: string) => void;
  onOpenMeeting: (meetingId: string) => void;
}) {
  return (
    <>
      {ev.url && (
        <button type="button" className={liveMeetingId ? "mc-btn" : "mc-btn pri"} onClick={() => onJoin(ev.id)} aria-label={`Entrar em ${ev.title}`}>
          Entrar
        </button>
      )}
      {liveMeetingId && (
        <button type="button" className="mc-btn pri" onClick={() => onOpenMeeting(liveMeetingId)} aria-label={`Abrir ${ev.title}`}>
          Abrir
        </button>
      )}
    </>
  );
}

function UpcomingRowActions({
  ev,
  hoverMeta,
  liveMeetingId,
  busy,
  canStart,
  isLiveProcessing,
  liveNow,
  liveTools,
  onOpenLiveSettings,
  onJoin,
  onRecord,
  onContinue,
  onOpenMeeting,
}: {
  ev: MeetingEvent;
  hoverMeta: string;
  liveMeetingId: string | null;
  busy: boolean;
  canStart: boolean;
  isLiveProcessing: boolean;
  liveNow: boolean;
  liveTools?: LiveTools;
  onOpenLiveSettings?: (anchor: LiveSettingsAnchor) => void;
  onJoin: (eventId: string) => void;
  onRecord: (eventId: string) => void;
  onContinue: (meetingId: string) => void;
  onOpenMeeting: (meetingId: string) => void;
}) {
  if (isLiveProcessing) return null;
  const tools = liveNow ? liveTools : undefined;
  if (!ev.url && !liveMeetingId && !canStart && !tools) return null;
  return (
    <span className="row-acts row-acts-up">
      <span className="row-meta tnum">{hoverMeta}</span>
      {tools && (
        <>
          <CaptionsRowAct tools={tools} onOpenSettings={onOpenLiveSettings} />
          <InterpretRowAct tools={tools} />
        </>
      )}
      <JoinOpenButtons ev={ev} liveMeetingId={liveMeetingId} onJoin={onJoin} onOpenMeeting={onOpenMeeting} />
      {canStart && <UpcomingStartButton ev={ev} busy={busy} onRecord={onRecord} onContinue={onContinue} />}
    </span>
  );
}

/** One of today's calendar meetings (still to come, or happening) at the top of "Hoje" on Início.
 *  While it happens, the hover rail also carries the subtitles and interpretation switches. */
export function UpcomingMeetingRow({
  ev,
  now,
  live,
  busy,
  recording,
  liveTools,
  onOpenLiveSettings,
  onJoin,
  onRecord,
  onContinue,
  onOpenMeeting,
}: UpcomingActionsProps) {
  const st = eventStatus(ev, now);
  const startTime = formatFeedTime(ev.start);
  const endTime = formatFeedTime(ev.end);
  const status = upcomingRestStatus(ev, now, live);
  const actions = resolveUpcomingActions(ev, live, recording);
  const ariaLabel = `${ev.title}, das ${startTime} às ${endTime}${status.text ? `, ${status.text}` : ""}`;

  return (
    <div className="row row-upcoming" data-upcoming-event-id={ev.id} data-event-status={st} data-upcoming-tone={status.tone}>
      <div className="row-hit" aria-label={ariaLabel}>
        <span className="t">{startTime}</span>
        <span className="k">
          <UpcomingIndicator tone={status.tone} />
        </span>
        <span className="w">
          <span className="ttl">{ev.title}</span>
        </span>
        <span className="row-right">
          {status.text && (
            <span className={"row-rest" + (isEmphasizedTone(status.tone) ? " is-next" : "")}>{status.text}</span>
          )}
        </span>
      </div>
      <UpcomingRowActions
        ev={ev}
        hoverMeta={upcomingHoverMeta(ev)}
        liveMeetingId={actions.liveMeetingId}
        busy={busy}
        canStart={actions.canStart}
        isLiveProcessing={actions.isLiveProcessing}
        liveNow={isLiveTone(status.tone)}
        liveTools={liveTools}
        onOpenLiveSettings={onOpenLiveSettings}
        onJoin={onJoin}
        onRecord={onRecord}
        onContinue={onContinue}
        onOpenMeeting={onOpenMeeting}
      />
    </div>
  );
}

/** One day of the feed. On Início, today's calendar meetings come first, then the recorded
 *  meetings, a hairline, and the dictations, commands and memos. */
export function HomeFeedGroup({
  group,
  renderRow,
  ...rowProps
}: Omit<UpcomingActionsProps, "ev"> & {
  group: FeedDayGroup;
  renderRow: (item: FeedItem) => ReactNode;
}) {
  const upcoming = group.upcomingEvents.map((ev) => (
    <UpcomingMeetingRow key={`upcoming:${ev.id}`} ev={ev} {...rowProps} />
  ));
  // Today's calendar meetings still ahead get their own heading, so they don't read as part of
  // the day's history below them (which runs newest-first).
  const splitUpcoming = upcoming.length > 0 && group.items.length > 0;
  return (
    <>
      {splitUpcoming && (
        <div data-feed-upcoming>
          <div className="group-h">Próximas</div>
          <div className="rows">{upcoming}</div>
        </div>
      )}
      <div data-day-key={group.key}>
        <div className="group-h">{group.label}</div>
        <div className="rows">
          {!splitUpcoming && upcoming}
          {/* With the upcoming ones moved out, split only when recorded meetings remain on top. */}
          {group.groupMeetingsAtTop && (!splitUpcoming || group.meetings.length > 0) ? (
            <>
              {group.meetings.map(renderRow)}
              <div className="feed-split" role="separator" data-feed-split />
              {group.otherItems.map(renderRow)}
            </>
          ) : (
            group.items.map(renderRow)
          )}
        </div>
      </div>
    </>
  );
}
