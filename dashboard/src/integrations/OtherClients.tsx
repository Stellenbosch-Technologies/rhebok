import type { AgentSnippets } from "../api";
import { CopyButton, Part } from "../components";

function Snippet({ title, name, text }: { title: string; name: string; text: string }) {
  return (
    <div className="agent-snippet" data-snippet={name}>
      <div className="agent-snippet-head">
        <h3 className="field-name">{title}</h3>
        <CopyButton text={text} name={`the ${name}`} />
      </div>
      <pre className="base-scroll" tabIndex={0} role="region" aria-label={`The ${name}`}><code>{text}</code></pre>
    </div>
  );
}

export function OtherClients({ snippets }: { snippets: AgentSnippets }) {
  return (
    <Part title="Any other MCP client" testid="other-mcp">
      <p>Copy one of these texts into the MCP config of the client. Both start the rhebok that is installed on this computer, by its full path.</p>
      <div className="agent-snippets">
        <Snippet title="JSON, for most clients" name="JSON text" text={snippets.mcp_json} />
        <Snippet title="TOML, as Codex reads it" name="TOML text" text={snippets.codex_toml} />
      </div>
    </Part>
  );
}
