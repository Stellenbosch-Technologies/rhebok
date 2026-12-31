import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { Agent, AgentCapabilities } from "../api";
import { Confirm, Status } from "../components";
import { Press } from "../Press";
import { WithCode } from "../WithCode";
import { type AgentActions } from "./agents";
import { ChangeReport } from "./ChangeReport";
import { Path } from "./Path";
import { GETS, getsNoNotes, type Injector, needsRepair, STATE } from "./words";

const HAS_EXTENSION = /\.\w+$/;

function whatItGets(agent: Agent, capability: keyof AgentCapabilities, words: string, injector: Injector): ReactNode {
  const isConnected = agent.status.state === "connected";
  if (capability === "prompt_hook" && injector === null) return "rhebok can add notes to its prompts.";
  if (capability === "prompt_hook" && getsNoNotes(agent, injector)) {
    return "rhebok adds no notes to its prompts, as “Who adds context” is set. You can change it in Settings, under Retrieval.";
  }
  if (capability !== "instructions") return words;
  if (agent.instructions) return <>Its <code>AGENTS.md</code> has a text from rhebok on when to search.</>;
  return isConnected ? <>{words} To add it, run <code>rhebok connect {agent.id} --instructions</code>.</> : words;
}

function WhatItGets({ agent, injector, sessions }: { agent: Agent; injector: Injector; sessions: boolean }) {
  const isConnected = agent.status.state === "connected";
  const shown = GETS.filter(([capability]) => agent.capabilities[capability] && !(sessions && capability === "transcripts"));
  return (
    <div>
      <p className="field-name">{isConnected ? "What it gets" : `What it gets when it is ${needsRepair(agent) ? "repaired" : "connected"}`}</p>
      <ul className="agent-list">
        {shown.map(([capability, words]) => (
          <li key={capability} data-capability={capability}>{whatItGets(agent, capability, words, injector)}</li>
        ))}
      </ul>
    </div>
  );
}

function Facts({ path, sessions }: { path: string | null; sessions: ReactNode }) {
  if (!path && !sessions) return null;
  return (
    <dl className="agent-facts">
      {path && <div><dt>{HAS_EXTENSION.test(path) ? "Config file" : "Folder of the plugin"}</dt><dd className="base-code"><Path>{path}</Path></dd></div>}
      {sessions && <div><dt>Its sessions</dt><dd>{sessions}</dd></div>}
    </dl>
  );
}

function GuidanceChoice({ name, isOn, locked, onChange }: { name: string; isOn: boolean; locked: boolean; onChange: (isOn: boolean) => void }) {
  const why = useId();
  return (
    <div>
      <label className="check">
        <input type="checkbox" checked={isOn} onChange={(e) => onChange(e.target.checked)} disabled={locked} aria-describedby={why} />
        <span>Also write a text on when to search in <code>AGENTS.md</code></span>
      </label>
      <p className="base-note base-quiet agent-note" id={why}>
        The text tells {name} when to use rhebok. The global <code>AGENTS.md</code> is read in every repository, so this is off unless you want it.
      </p>
    </div>
  );
}

export function AgentCard({ agent, actions, heading: Heading = "h2", isMain, highlight, injector, sessions, about }: {
  agent: Agent;
  actions: AgentActions;
  heading?: "h2" | "h3";
  isMain?: boolean;
  highlight?: string;
  injector?: Injector;
  sessions?: ReactNode;
  about?: ReactNode;
}) {
  const [instructions, setInstructions] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const card = useRef<HTMLElement>(null);
  const report = useRef<HTMLDivElement>(null);
  const { id, name, capabilities, status } = agent;
  const running = actions.busy[id];
  const locked = running !== undefined;
  const outcome = actions.last[id];
  const repair = needsRepair(agent);
  const canConnect = status.state !== "connected";
  const canDisconnect = status.state !== "not_connected";
  const hasGuidance = agent.instructions === true;
  const connect = () => {
    setConfirming(false);
    actions.act(id, "connect", capabilities.instructions ? instructions || hasGuidance : undefined);
  };
  const disconnect = () => {
    setConfirming(false);
    actions.act(id, "disconnect");
  };
  useLayoutEffect(() => {
    const at = document.activeElement;
    if (!outcome || !(at === document.body || card.current?.contains(at))) return;
    report.current?.scrollIntoView({ block: "nearest" });
    if (outcome.change) report.current?.focus({ preventScroll: true });
  }, [outcome]);
  return (
    <section className="part agent" data-agent={id} aria-label={name} aria-busy={locked} ref={card}>
      <header className="part-head agent-head">
        <div className="agent-name">
          <Heading className="base-part">{name}</Heading>
          {agent.detected.version && <span className="base-note base-quiet">{agent.detected.version}</span>}
          {highlight && <span className="base-note base-quiet">{highlight}</span>}
        </div>
        <span data-testid="agent-status" data-state={status.state}><Status is={STATE[status.state].is}>{STATE[status.state].name}</Status></span>
      </header>
      {status.reason && <p className="agent-reason"><b>What is wrong:</b> <WithCode>{status.reason}</WithCode></p>}
      <div className="agent-about">
        <WhatItGets agent={agent} injector={injector} sessions={Boolean(sessions)} />
        <Facts path={agent.detected.config_path} sessions={sessions} />
      </div>
      {about}
      {capabilities.instructions && canConnect && !hasGuidance && <GuidanceChoice name={name} isOn={instructions} locked={locked} onChange={setInstructions} />}
      <div className="acts">
        {canConnect && (
          <Press look={isMain ? "main" : "plain"} aria-label={`${repair ? "Repair" : "Connect"} ${name}`} isOff={locked} onPress={connect}>
            {running === "connect" ? (repair ? "Repairing…" : "Connecting…") : repair ? "Repair" : "Connect"}
          </Press>
        )}
        {canDisconnect && (
          <Press aria-label={`Disconnect ${name}`} aria-expanded={confirming} isOff={locked} onPress={() => setConfirming(!confirming)}>
            {running === "disconnect" ? "Disconnecting…" : "Disconnect"}
          </Press>
        )}
        <span className="base-note base-quiet" role="status">{locked && `rhebok writes the config of ${name}. This can take some seconds.`}</span>
      </div>
      {confirming && canDisconnect && (
        <Confirm title={`Remove rhebok from ${name}?`} yes="Disconnect it" no="Keep it" isBusy={locked} onYes={disconnect} onNo={() => setConfirming(false)}>
          rhebok removes only its own entries. Everything else in the file stays.
        </Confirm>
      )}
      <ChangeReport outcome={outcome} name={name} needsRepair={repair} onClose={() => actions.close(id)} place={report} />
    </section>
  );
}
