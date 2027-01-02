import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  type Agent,
  AgentChange,
  AgentId,
  Agents,
  connectAgent,
  describeError,
  disconnectAgent,
  getAgents,
  reasonOf,
} from "../api";
import { isHere } from "./words";

type Action = "connect" | "disconnect";

type AgentState = Agent["status"]["state"];

export type Outcome = { action: Action; agent?: Agent; change?: AgentChange; error?: string; unparseable?: boolean; stateAfter?: AgentState };

type Outcomes = Partial<Record<AgentId, Outcome>>;

export type AgentActions = {
  busy: Partial<Record<AgentId, Action>>;
  last: Outcomes;
  act: (id: AgentId, action: Action, instructions?: boolean) => Promise<void>;
  close: (id: AgentId) => void;
};

const stateOf = (id: AgentId, found: Agents | null) => found?.agents.find((agent) => agent.id === id)?.status.state;

function withoutOldNews(outcomes: Outcomes, found: Agents | null): Outcomes {
  const kept = { ...outcomes };
  let isSame = true;
  for (const id of Object.keys(outcomes) as AgentId[]) {
    const [outcome, state] = [outcomes[id], stateOf(id, found)];
    if (!outcome || state === undefined || state === outcome.stateAfter) continue;
    kept[id] = outcome.stateAfter === undefined ? { ...outcome, stateAfter: state } : undefined;
    isSame = false;
  }
  return isSame ? outcomes : kept;
}

export function useAgents(active = true) {
  const [agents, setAgents] = useState<Agents | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const asked = useRef(0);
  const shown = useRef(0);
  const load = useCallback(async (): Promise<Agents | null> => {
    const mine = ++asked.current;
    try {
      const found = await getAgents();
      if (mine < shown.current) return found;
      shown.current = mine;
      setAgents(found);
      setErr(null);
      return found;
    } catch (e) {
      if (mine > shown.current) setErr(describeError(e));
      return null;
    }
  }, []);
  const replace = useCallback((changed: Agent) => {
    setAgents((known) => known && { ...known, agents: known.agents.map((agent) => (agent.id === changed.id ? changed : agent)) });
  }, []);
  useEffect(() => {
    if (active) load();
  }, [active, load]);
  return { agents, err, reload: load, replace };
}

export const onThePage = (agents: Agent[], { busy, last }: AgentActions): Agent[] => agents.filter((a) => isHere(a) || busy[a.id] || last[a.id]);

export async function changeAgent(id: AgentId, action: Action, instructions?: boolean): Promise<Outcome> {
  try {
    const r = action === "connect" ? await connectAgent(id, instructions) : await disconnectAgent(id);
    if (r.kind === "done") return { action, agent: r.outcome.agent, change: r.outcome.change };
    return { action, error: r.error, unparseable: r.unparseable };
  } catch (e) {
    return { action, error: reasonOf(e) };
  }
}

export function useAgentActions({ agents, reload, replace }: ReturnType<typeof useAgents>, onChanged: () => void): AgentActions {
  const [busy, setBusy] = useState<Partial<Record<AgentId, Action>>>({});
  const [last, setLast] = useState<Outcomes>({});
  const inFlight = useRef(new Set<AgentId>());
  useLayoutEffect(() => setLast((outcomes) => withoutOldNews(outcomes, agents)), [agents]);
  const act = async (id: AgentId, action: Action, instructions?: boolean) => {
    if (inFlight.current.has(id)) return;
    inFlight.current.add(id);
    setBusy((b) => ({ ...b, [id]: action }));
    setLast((l) => ({ ...l, [id]: undefined }));
    const outcome = await changeAgent(id, action, instructions);
    onChanged();
    const found = await reload();
    if (!found && outcome.agent) replace(outcome.agent);
    inFlight.current.delete(id);
    setLast((l) => ({ ...l, [id]: { ...outcome, stateAfter: stateOf(id, found) ?? outcome.agent?.status.state } }));
    setBusy((b) => ({ ...b, [id]: undefined }));
  };
  const close = (id: AgentId) => setLast((l) => ({ ...l, [id]: undefined }));
  return { busy, last, act, close };
}
