import { useRef, useState } from "react";
import { Popover } from "@base-ui/react/popover";
import { Icons } from "./Icons";
import { captionsLine, captionsState, interpretLine, interpretState, targetTag, type LiveTools } from "../liveTools";

/** Where Configurações shows each tool (Ao vivo page anchors), and the 100% local mode (Privacidade). */
export type LiveSettingsAnchor = "sec-local-only" | "sec-live-services" | "sec-captions" | "sec-interpret";
type OpenSettings = (anchor: LiveSettingsAnchor) => void;

const CAPTIONS_LIGHT: Record<string, string | null> = { on: "h-ok", paused: "h-warn", error: "h-error", off: null, nomodels: null };

/** What the top-bar button and the live card both need: on or off, for each tool. */
function liveFlags(tools: LiveTools) {
  const cap = captionsState(tools.captions);
  const itp = interpretState(tools.interpret);
  return {
    cap,
    itp,
    captionsOn: cap === "on" || cap === "paused",
    interpreting: itp === "on" || itp === "problem",
  };
}

function PanelRow({ icon, title, line, bad, action }: { icon: React.ReactNode; title: string; line: string; bad: boolean; action: React.ReactNode }) {
  return (
    <div className="lt-row">
      <span className="lt-k">{icon}</span>
      <span className="lt-w">
        <span className="ttl">{title}</span>
        <span className={"sub" + (bad ? " bad" : "")}>{line}</span>
      </span>
      {action}
    </div>
  );
}

function CaptionsAction({ tools, onSetUp }: { tools: LiveTools; onSetUp: () => void }) {
  if (captionsState(tools.captions) === "nomodels") return <button className="btn s sm" onClick={onSetUp}>Configurar</button>;
  const running = Boolean(tools.captions?.running);
  return (
    <button className={"btn sm " + (running ? "s" : "p")} onClick={() => void tools.toggleCaptions()} disabled={tools.busy === "captions"}>
      {running ? "Parar" : "Ligar"}
    </button>
  );
}

function InterpretAction({ tools, onAddKey }: { tools: LiveTools; onAddKey: () => void }) {
  const { itp, interpreting } = liveFlags(tools);
  if (itp === "localonly") return null;
  if (itp === "blocked") return <button className="btn s sm" onClick={onAddKey}>Adicionar chave</button>;
  return (
    <button className={"btn sm " + (interpreting ? "s" : "p")} onClick={() => void tools.setInterpreting(!interpreting)} disabled={tools.busy === "interpret"}>
      {interpreting ? "Desligar" : "Ligar"}
    </button>
  );
}

function pillLabel(tools: LiveTools): string {
  return `Ao vivo · legendas: ${captionsLine(tools.captions)} · interpretação: ${interpretLine(tools.interpret)}`;
}

/** Top bar: the subtitles and interpretation at a glance, one click from turning either on.
 *  Quiet when both are off; a light shows the subtitles' state and a tag ("→ EN") says the
 *  talk key is armed. */
export function LiveToolsButton({ tools, onOpenSettings }: { tools: LiveTools; onOpenSettings: OpenSettings }) {
  const [open, setOpen] = useState(false);
  const popRef = useRef<HTMLDivElement>(null);
  const { cap, itp, captionsOn, interpreting } = liveFlags(tools);
  const light = CAPTIONS_LIGHT[cap];

  const settings = (anchor: LiveSettingsAnchor) => {
    setOpen(false);
    onOpenSettings(anchor);
  };

  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger
        className={"mcp-pill lt-pill" + (captionsOn || interpreting ? " active" : "") + (interpreting ? " wide" : "")}
        aria-label={pillLabel(tools)}
        data-tip={open ? undefined : "Legendas e interpretação"}
      >
        <Icons.captions />
        <span className="lt-name">Ao vivo</span>
        {interpreting && <span className={"lt-tag" + (itp === "problem" ? " bad" : "")}>→ {targetTag(tools.interpret)}</span>}
        {light && <span className={"mcp-dot " + light} aria-hidden="true" />}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner side="bottom" align="end" sideOffset={8}>
          <Popover.Popup className="mc-pop lt-pop" ref={popRef} initialFocus={(type) => (type === "keyboard" ? true : popRef.current)}>
            <PanelRow
              icon={<Icons.captions />}
              title="Legendas ao vivo"
              line={captionsLine(tools.captions)}
              bad={cap === "error"}
              action={<CaptionsAction tools={tools} onSetUp={() => settings("sec-captions")} />}
            />
            <PanelRow
              icon={<Icons.interpret />}
              title="Interpretação simultânea"
              line={interpretLine(tools.interpret)}
              bad={itp === "problem"}
              action={<InterpretAction tools={tools} onAddKey={() => settings("sec-live-services")} />}
            />
            {tools.error && <p className="mp-alert" role="alert">{tools.error}</p>}
            <div className="mc-pop-f">
              <span className="mc-pop-fl">
                {itp === "localonly" && <button className="btn g sm" onClick={() => settings("sec-local-only")}><Icons.shield />Modo 100% local</button>}
                <button className="btn g sm" onClick={() => settings("sec-captions")}><Icons.gear />Legendas</button>
                <button className="btn g sm" onClick={() => settings("sec-interpret")}><Icons.gear />Interpretação</button>
              </span>
            </div>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** The line under the live card's buttons: an error first, then the talk key, then the pause. */
function liveHint(tools: LiveTools): { text: string; bad: boolean } | null {
  const { cap, itp, interpreting } = liveFlags(tools);
  if (tools.error) return { text: tools.error, bad: true };
  if (cap === "error") return { text: captionsLine(tools.captions), bad: true };
  if (interpreting) return { text: interpretLine(tools.interpret), bad: itp === "problem" };
  if (cap === "paused") return { text: captionsLine(tools.captions), bad: false };
  return null;
}

function CaptionsToggle({ tools, onOpenSettings }: { tools: LiveTools; onOpenSettings: OpenSettings }) {
  const { cap, captionsOn } = liveFlags(tools);
  if (cap === "nomodels") {
    return <button className="btn s sm" onClick={() => onOpenSettings("sec-captions")}><Icons.captions />Configurar as legendas</button>;
  }
  return (
    <button className={"btn s sm lt-toggle" + (captionsOn ? " on" : "")} aria-pressed={captionsOn} onClick={() => void tools.toggleCaptions()} disabled={tools.busy === "captions"}>
      <Icons.captions />Legendas
    </button>
  );
}

function InterpretToggle({ tools }: { tools: LiveTools }) {
  const { itp, interpreting } = liveFlags(tools);
  if (itp === "blocked" || itp === "localonly") return null;
  return (
    <button className={"btn s sm lt-toggle" + (interpreting ? " on" : "")} aria-pressed={interpreting} onClick={() => void tools.setInterpreting(!interpreting)} disabled={tools.busy === "interpret"}>
      <Icons.interpret />Interpretar em {tools.interpret?.targetName ?? "outro idioma"}
    </button>
  );
}

/** Inside the live meeting card: the same two switches, where you are during the call. */
export function LiveToolsRow({ tools, onOpenSettings }: { tools: LiveTools; onOpenSettings: OpenSettings }) {
  const hint = liveHint(tools);
  return (
    <div className="lt-live" role="group" aria-label="Legendas e interpretação">
      <div className="mc-live-a">
        <CaptionsToggle tools={tools} onOpenSettings={onOpenSettings} />
        <InterpretToggle tools={tools} />
      </div>
      {hint && <p className={"lt-hint" + (hint.bad ? " bad" : "")} role="status">{hint.text}</p>}
    </div>
  );
}
