import { useRef, type ReactNode } from "react";
import type { Agent } from "../api";
import type { AgentActions } from "./agents";
import { AgentCard } from "./AgentCard";
import { WhatConnectingWrites, WhatHermesKeeps } from "./WhatConnectingWrites";
import type { Injector } from "./words";

const canConnect = (agent: Agent) => agent.status.state !== "connected";

export function AgentList({ agents, actions, heading, mainId, showsRecommended, injector, sessionsOf }: {
  agents: Agent[];
  actions: AgentActions;
  heading?: "h2" | "h3";
  mainId?: string;
  showsRecommended?: boolean;
  injector?: Injector;
  sessionsOf?: (agent: Agent) => ReactNode;
}) {
  const explainedAt = useRef<string | undefined>(undefined);
  if (!agents.some((agent) => agent.id === explainedAt.current)) explainedAt.current = agents.find(canConnect)?.id;
  return (
    <>
      {agents.map((agent) => (
        <AgentCard
          key={agent.id}
          agent={agent}
          actions={actions}
          heading={heading}
          isMain={agent.id === mainId}
          highlight={showsRecommended && agent.recommended ? "Recommended" : undefined}
          injector={injector}
          sessions={sessionsOf?.(agent)}
          about={
            <>
              {agent.id === explainedAt.current && <WhatConnectingWrites />}
              {agent.id === "hermes" && canConnect(agent) && <WhatHermesKeeps />}
            </>
          }
        />
      ))}
    </>
  );
}
