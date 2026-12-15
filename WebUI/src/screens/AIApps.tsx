import { MCPSetupContent } from "../components/MCPModal";
import "../screens.css";

/** Settings › AI › Connect AI apps (MCP): every AI app on this device that can
 *  search your Entrelinhas history over MCP. `?settings=mcp`, `nav.open` "ai-apps"
 *  and the MCP pill in the top bar land here (`#sec-ai-apps`). */
export function AIAppsSection() {
  return (
    <section className="sl-sec mcp-screen" id="sec-ai-apps" aria-labelledby="sec-ai-apps-h">
      <MCPSetupContent
        active
        title={
          <div className="sl-sec-h">
            <div className="sl-sec-hw">
              <h2 className="sl-sec-title" id="sec-ai-apps-h">Conectar apps de IA</h2>
              <p className="sl-sec-sub">
                Deixe o Claude, o ChatGPT, o Cursor e outros buscarem no que você disse. O Entrelinhas se conecta localmente neste computador, mas tudo o que um app lê pode ser enviado aos servidores de IA dele.
              </p>
            </div>
          </div>
        }
      />
    </section>
  );
}
