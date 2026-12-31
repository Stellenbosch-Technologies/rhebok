import type { Agent, AgentCapabilities, AgentState } from "../api";
import { whatAgentsTake } from "../search/answer";

type Capability = keyof AgentCapabilities;

export const STATE: Record<AgentState, { is: string; name: string }> = {
  connected: { is: "done", name: "Connected" },
  not_connected: { is: "ready", name: "Not connected" },
  stale: { is: "review", name: "Needs repair" },
  broken: { is: "failed", name: "Broken" },
};

export const GETS: [Capability, string][] = [
  ["mcp", "It can search your notes."],
  ["prompt_hook", "rhebok adds notes to its prompts."],
  ["session_hook", "It gets your lessons when a session starts."],
  ["transcripts", "rhebok can index its sessions."],
  ["instructions", "It can get a text on when to search."],
];

const WOULD: [Capability, string][] = [
  ["mcp", "let it search your notes"],
  ["prompt_hook", "add notes to its prompts"],
  ["session_hook", "give it your lessons when a session starts"],
  ["transcripts", "index its sessions"],
];

const inOneSentence = new Intl.ListFormat("en-GB");

export type Injector = string | null | undefined;

export const getsNoNotes = (agent: Agent, injector: Injector): boolean =>
  agent.capabilities.prompt_hook && whatAgentsTake([{ ...agent, status: { state: "connected" } }], injector ?? undefined) !== "notes";

export function wouldGet(agent: Agent, injector: Injector): string {
  const promisesNoNotes = injector === null || getsNoNotes(agent, injector);
  const gets = WOULD.filter(([capability]) => agent.capabilities[capability] && !(capability === "prompt_hook" && promisesNoNotes));
  return `rhebok would ${inOneSentence.format(gets.map(([, words]) => words))}.`;
}

export const needsRepair = (agent: Agent): boolean => agent.status.state === "stale" || agent.status.state === "broken";

export const isHere = (agent: Agent): boolean => agent.detected.installed || agent.status.state !== "not_connected";

export function nextToConnect(agents: Agent[]): Agent | undefined {
  const broken = agents.find(needsRepair);
  if (broken || agents.some((a) => a.status.state === "connected")) return broken;
  return agents.find((a) => a.recommended) ?? agents[0];
}
