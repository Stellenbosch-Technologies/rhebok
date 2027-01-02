import type { Agent, Settings, Stats } from "../api";
import { count } from "../components";

export function Sessions({ agent, settings, stats, onOpenSetting }: { agent: Agent; settings: Settings; stats: Stats | null; onOpenSetting: (key: string) => void }) {
  const all = settings.index_transcripts;
  const key = agent.id === "codex" && all ? "index_codex_sessions" : "index_transcripts";
  const isOn = settings[key];
  const indexed = stats?.sessions_by_agent?.[agent.id];
  return (
    <span className="agent-sessions" data-testid="sessions-line">
      <span>{isOn ? `rhebok indexes them.${indexed === undefined ? "" : ` In the index: ${count(indexed, "session")}.`}` : "rhebok does not index them."}</span>
      <code>{key} = {String(isOn)}</code>
      <button type="button" className="text-button" onClick={() => onOpenSetting(key)}>Change this in Settings<span className="unseen">, for {agent.name}</span></button>
    </span>
  );
}
