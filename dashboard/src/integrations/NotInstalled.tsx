import type { Agent } from "../api";
import { Part } from "../components";
import { type Injector, wouldGet } from "./words";

export function NotInstalled({ agents, injector }: { agents: Agent[]; injector?: Injector }) {
  return (
    <Part title="Not installed" testid="not-installed">
      <ul className="rows">
        {agents.map((agent) => (
          <li key={agent.id} className="agent-missing" data-missing={agent.id}>
            <b>{agent.name}</b>
            <span>{wouldGet(agent, injector)}</span>
            <a className="text-button" href={agent.homepage} target="_blank" rel="noreferrer">Get {agent.name}<span className="unseen"> (opens in a new tab)</span></a>
          </li>
        ))}
      </ul>
    </Part>
  );
}
