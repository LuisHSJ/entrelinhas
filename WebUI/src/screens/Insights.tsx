import { useCallback, useEffect, useState, type CSSProperties } from "react";
import { call, onPush, type InsightsSnapshot, type InsightsTimeRange, type LevelColorOption } from "../bridge";
import { Icons } from "../components/Icons";
import { AppLogo } from "../components/AppLogo";
import "../screens.css";
import { thisDevice } from "../platform";

const RANGES: { id: InsightsTimeRange; label: string }[] = [
  { id: "Today", label: "Hoje" },
  { id: "7D", label: "7 dias" },
  { id: "30D", label: "30 dias" },
  { id: "All", label: "Tudo" },
];

export const formatDuration = (seconds: number): string => {
  const total = Math.max(0, Math.round(seconds));
  if (total === 0) return "0min";
  if (total < 60) return `${total}s`;
  const hours = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  if (hours > 0) return mins > 0 ? `${hours}h ${mins}min` : `${hours}h`;
  return secs > 0 && mins < 10 ? `${mins}min ${secs}s` : `${mins}min`;
};

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, "");

type Day = InsightsSnapshot["dailyActivity"][number];

/** Bar heights (0–100) for the week, the days that get a value label (today and the
 *  busiest day; the rest are in each bar's tooltip), and the average of active days. */
export function weekChart(days: readonly Day[]): { heights: number[]; labelled: Set<number>; average: number; peak: number } {
  const max = Math.max(0, ...days.map((d) => d.speakingSeconds));
  const heights = days.map((d) => (max > 0 && d.speakingSeconds > 0 ? Math.max(6, Math.round((d.speakingSeconds / max) * 100)) : 0));
  const peak = max > 0 ? days.findIndex((d) => d.speakingSeconds === max) : -1;
  const labelled = new Set<number>();
  const today = days.length - 1;
  if (today >= 0 && days[today].speakingSeconds > 0) labelled.add(today);
  if (peak >= 0) labelled.add(peak);
  const active = days.filter((d) => d.speakingSeconds > 0);
  const average = active.length > 1 ? active.reduce((n, d) => n + d.speakingSeconds, 0) / active.length : 0;
  return { heights, labelled, average: max > 0 ? average : 0, peak };
}

const plural = new Intl.PluralRules("pt-BR");
const count = (n: number, one: string, other: string) => `${n.toLocaleString("pt-BR")} ${plural.select(n) === "one" ? one : other}`;

/** One KPI tile; its kind's colour sits on the icon only, the number stays in ink. */
function Stat({ tone, label, icon, value, sub, index }: { tone: "dict" | "talk" | "meet" | "memo"; label: string; icon: React.ReactNode; value: string; sub: string; index: number }) {
  return (
    <div className={`vault-stat ins-stat t-${tone}`} style={{ "--i": index } as CSSProperties}>
      <div className="vault-stat-top">
        <span className="eyebrow">{label}</span>
        <span className="ins-stat-ic" aria-hidden="true">{icon}</span>
      </div>
      <span className="vault-stat-num">{value}</span>
      <small className="ins-stat-sub">{sub}</small>
    </div>
  );
}

export function InsightsScreen({
  onBack,
  onOpenMeetings,
}: {
  onBack?: () => void;
  onOpenMeetings: () => void;
}) {
  const [range, setRange] = useState<InsightsTimeRange>("All");
  const [snap, setSnap] = useState<InsightsSnapshot | null>(null);
  const [levels, setLevels] = useState<LevelColorOption[]>([]);
  const [showAllApps, setShowAllApps] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback((r: InsightsTimeRange) => {
    return call("insights.snapshot", { range: r })
      .then((res) => {
        setSnap(res);
        setError(null);
      })
      .catch((e) => setError(errorText(e)));
  }, []);

  useEffect(() => {
    load(range);
    return onPush((e) => {
      if (e.name === "feed.changed" || e.name === "meeting.changed") {
        load(range);
      }
    });
  }, [load, range]);

  // Level colours live with the level system in Swift; Settings carries them.
  useEffect(() => {
    call("settings.full").then((s) => setLevels(s?.levelColors ?? [])).catch(() => undefined);
  }, []);

  const week = weekChart(snap?.dailyActivity ?? []);
  const hasDaily = Boolean(snap?.dailyActivity.some((d) => d.speakingSeconds > 0 || d.dictations > 0));
  const visibleApps = snap ? (showAllApps ? snap.topApps : snap.topApps.slice(0, 8)) : [];
  const meetingSeconds = Math.max(1, snap?.meetingApps.reduce((n, a) => n + a.durationSeconds, 0) ?? 1);
  const maxDaily = Math.max(1, ...(snap?.dailyActivity.map((d) => d.speakingSeconds) ?? [1]));

  const levelIndex = snap ? levels.findIndex((l) => l.name === snap.currentLevelName) : -1;
  const level = levelIndex >= 0 ? levels[levelIndex] : undefined;
  const nextLevel = snap?.nextLevelName ? levels.find((l) => l.name === snap.nextLevelName) : undefined;
  const levelStyle = {
    "--lv": level?.hex ?? "var(--ink)",
    "--lv-next": nextLevel?.hex ?? level?.hex ?? "var(--ink)",
  } as CSSProperties;
  const progress = snap ? Math.min(1, Math.max(0, snap.levelProgress)) : 0;

  return (
    <section className="col set-page ins-page">
      <div className="scr-head">
        <div className="scr-head-main">
          {onBack && (
            <button className="scr-back" type="button" onClick={onBack}>
              <Icons.back />
              Voltar ao Início
            </button>
          )}
          <h1>Estatísticas</h1>
          <p className="scr-sub">Sua atividade de voz, velocidade e evolução de nível no {thisDevice()}.</p>
        </div>
        <div className="set-seg" role="group" aria-label="Período">
          {RANGES.map((r) => (
            <button
              key={r.id}
              type="button"
              className="set-seg-btn"
              aria-pressed={range === r.id}
              onClick={() => setRange(r.id)}
            >
              {r.label}
            </button>
          ))}
        </div>
      </div>

      {error && (
        <div className="scr-err" role="alert">
          <span>{error}</span>
          <button className="btn g sm" type="button" onClick={() => load(range)}>Tentar de novo</button>
        </div>
      )}

      <div className="ins-kpi-grid">
        <Stat
          index={0} tone="dict" label="Ditados" icon={<Icons.dictation />}
          value={snap ? snap.totalDictations.toLocaleString("pt-BR") : "—"}
          sub={snap ? (snap.averageWordsPerMinute > 0 ? `${count(snap.totalDictationWords, "palavra", "palavras")} · ${snap.averageWordsPerMinute} PPM` : count(snap.totalDictationWords, "palavra", "palavras")) : ""}
        />
        <Stat
          index={1} tone="talk" label="Tempo falando" icon={<Icons.pulse />}
          value={snap ? formatDuration(snap.totalTalkingSeconds) : "—"}
          sub={snap && snap.estimatedMinutesSaved >= 1 ? `~${formatDuration(snap.estimatedMinutesSaved * 60)} economizados vs. digitar` : "Ditados e memos"}
        />
        <Stat
          index={2} tone="meet" label="Reuniões" icon={<Icons.meeting />}
          value={snap ? snap.totalMeetings.toLocaleString("pt-BR") : "—"}
          sub={snap && snap.totalMeetings > 0 ? `${formatDuration(snap.totalMeetingSeconds)} · ${count(snap.totalMeetingWords, "palavra", "palavras")}` : "Nenhuma reunião gravada"}
        />
        <Stat
          index={3} tone="memo" label="Memos de voz" icon={<Icons.memo />}
          value={snap ? snap.totalMemos.toLocaleString("pt-BR") : "—"}
          sub={snap ? (snap.streakDays > 0 ? `${formatDuration(snap.totalMemoSeconds)} · ${snap.streakDays === 1 ? "1 dia seguido" : `${snap.streakDays} dias seguidos`}` : `${formatDuration(snap.totalMemoSeconds)} gravados`) : ""}
        />
      </div>

      {snap && (
        <div className="set-body">
          <div className="set-card ins-card ins-level" style={levelStyle}>
            <div className="ins-card-head">
              <span className="eyebrow">Evolução de nível</span>
              <span className="ins-level-tag">
                <span className="ins-level-dot" aria-hidden="true" />
                Nível {snap.currentLevelNumber} · {snap.currentLevelName}
              </span>
            </div>
            <div
              className="ins-progress-track"
              role="progressbar"
              aria-label={snap.nextLevelName ? `Progresso até ${snap.nextLevelName}` : "Progresso de nível"}
              aria-valuenow={Math.round(progress * 100)}
              aria-valuemin={0}
              aria-valuemax={100}
            >
              <div className="ins-progress-fill" style={{ "--p": progress } as CSSProperties} />
            </div>
            <div className="ins-level-foot">
              <small>
                {snap.wordsToNextLevel != null && snap.nextLevelName
                  ? `${count(snap.wordsToNextLevel, "palavra", "palavras")} até ${snap.nextLevelName}`
                  : "Nível máximo alcançado"}
              </small>
              {levels.length > 0 && (
                <ol className="ins-ladder" aria-label="Níveis">
                  {levels.map((l, i) => (
                    <li
                      key={l.name}
                      className={(l.unlocked ? "on" : "") + (i === levelIndex ? " now" : "")}
                      style={{ "--c": l.hex } as CSSProperties}
                      data-tip={`${l.name} · ${count(l.minWords, "palavra", "palavras")}${l.unlocked ? "" : " (bloqueado)"}`}
                    >
                      <span className="sr-only">{l.name}{i === levelIndex ? ", seu nível" : l.unlocked ? ", alcançado" : ", bloqueado"}</span>
                    </li>
                  ))}
                </ol>
              )}
            </div>
          </div>

          <div className="set-card ins-card">
            <div className="ins-card-head">
              <span className="eyebrow">Atividade de fala · últimos 7 dias</span>
              {week.average > 0 && <span className="ins-avg-key"><span aria-hidden="true" />Média diária {formatDuration(week.average)}</span>}
            </div>
            {hasDaily ? (
              <div className="ins-chart">
                <div className="ins-plot" aria-hidden="true">
                  <div className="ins-plot-in">
                    {week.average > 0 && <div className="ins-avg" style={{ bottom: `${Math.round((week.average / maxDaily) * 100)}%` }} />}
                    {snap.dailyActivity.map((pt, i) => {
                      const isToday = i === snap.dailyActivity.length - 1;
                      const h = week.heights[i];
                      return (
                        <div
                          key={pt.day}
                          className={"ins-col" + (isToday ? " today" : "") + (h === 0 ? " zero" : "")}
                          style={{ "--h": `${h}%`, "--i": i } as CSSProperties}
                          data-tip={`${pt.label}: ${formatDuration(pt.speakingSeconds)} · ${count(pt.dictations, "ditado", "ditados")} · ${count(pt.words, "palavra", "palavras")}`}
                        >
                          {week.labelled.has(i) && <span className="ins-bar-val">{formatDuration(pt.speakingSeconds)}</span>}
                          <div className="ins-bar" />
                        </div>
                      );
                    })}
                  </div>
                </div>
                <div className="ins-lbls" aria-hidden="true">
                  {snap.dailyActivity.map((pt, i) => (
                    <span key={pt.day} className={i === snap.dailyActivity.length - 1 ? "today" : ""}>{pt.label}</span>
                  ))}
                </div>
                <table className="sr-only">
                  <caption>Tempo de fala por dia, últimos 7 dias</caption>
                  <thead><tr><th scope="col">Dia</th><th scope="col">Tempo de fala</th><th scope="col">Ditados</th><th scope="col">Palavras</th></tr></thead>
                  <tbody>
                    {snap.dailyActivity.map((pt) => (
                      <tr key={pt.day}><th scope="row">{pt.label}</th><td>{formatDuration(pt.speakingSeconds)}</td><td>{pt.dictations}</td><td>{pt.words}</td></tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <p className="set-card-desc">Comece a ditar em qualquer app para ver seu tempo de fala por dia.</p>
            )}
          </div>

          <div className="set-card ins-card">
            <span className="eyebrow">Tempo falando por app</span>
            {snap.topApps.length === 0 ? (
              <p className="set-card-desc">Ainda não há dados de ditado por app neste período.</p>
            ) : (
              <div className="ins-app-list t-talk">
                {visibleApps.map((app, i) => (
                  <div key={app.id} className="ins-app-row" style={{ "--i": i } as CSSProperties}>
                    <div className="ins-app-top">
                      <span className="ins-app-ico">
                        <AppLogo source={{ bundleId: app.bundleId, appName: app.appName }} size={20} />
                      </span>
                      <div className="ins-app-info">
                        <b>{app.appName}</b>
                        <small>{count(app.dictationCount, "ditado", "ditados")} · {count(app.wordCount, "palavra", "palavras")}</small>
                      </div>
                      <div className="ins-app-right">
                        <b>{formatDuration(app.durationSeconds)}</b>
                        <small>{Math.round(app.shareOfSpeakingTime * 100)}%</small>
                      </div>
                    </div>
                    <div className="ins-app-bar">
                      <div className="ins-app-bar-fill" style={{ width: `${Math.max(3, Math.round(app.shareOfSpeakingTime * 100))}%` }} />
                    </div>
                  </div>
                ))}
                {snap.topApps.length > 8 && (
                  <button className="btn g sm ins-more" type="button" onClick={() => setShowAllApps((v) => !v)}>
                    {showAllApps ? "Mostrar menos apps" : `Mostrar todos os ${snap.topApps.length} apps`}
                  </button>
                )}
              </div>
            )}
          </div>

          <div className="set-card ins-card">
            <div className="ins-card-head">
              <span className="eyebrow">Apps de reunião</span>
              <button className="btn g sm" type="button" onClick={onOpenMeetings}>Abrir reuniões</button>
            </div>
            {snap.meetingApps.length === 0 ? (
              <p className="set-card-desc">Nenhuma reunião gravada neste período.</p>
            ) : (
              <div className="ins-app-list t-meet">
                {snap.meetingApps.map((app, i) => {
                  const share = app.durationSeconds / meetingSeconds;
                  return (
                    <div key={app.id} className="ins-app-row" style={{ "--i": i } as CSSProperties}>
                      <div className="ins-app-top">
                        <span className="ins-app-ico">
                          <AppLogo source={{ appName: app.appName }} size={20} />
                        </span>
                        <div className="ins-app-info">
                          <b>{app.appName}</b>
                          <small>{count(app.meetingCount, "reunião", "reuniões")}</small>
                        </div>
                        <div className="ins-app-right">
                          <b>{formatDuration(app.durationSeconds)}</b>
                          <small>{Math.round(share * 100)}%</small>
                        </div>
                      </div>
                      <div className="ins-app-bar">
                        <div className="ins-app-bar-fill" style={{ width: `${Math.max(3, Math.round(share * 100))}%` }} />
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      )}
    </section>
  );
}
