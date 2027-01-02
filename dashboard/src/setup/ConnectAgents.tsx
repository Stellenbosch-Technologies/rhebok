import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { getConfig } from "../api";
import { AgentList } from "../integrations/AgentList";
import { onThePage, useAgentActions, useAgents } from "../integrations/agents";
import { NoAgents } from "../integrations/NoAgents";
import { useLookAgain } from "../integrations/useLookAgain";
import type { Injector } from "../integrations/words";
import { LoadFailure, Notice } from "../Notice";

export function ConnectAgents({ onNext, onRecovered, onAgentsChanged }: { onNext: () => void; onRecovered: () => void; onAgentsChanged: () => void }) {
  const known = useAgents();
  const { agents, err, reload } = known;
  const { said, lookAgain } = useLookAgain(reload, "Looking for coding agents…");
  const [injector, setInjector] = useState<Injector>();
  const triedAgain = useRef(false);
  useEffect(() => {
    getConfig().then((config) => setInjector(config.effective.prehook?.injector)).catch(() => setInjector(null));
  }, []);
  const actions = useAgentActions(known, onAgentsChanged);
  const isKnown = agents !== null;
  useLayoutEffect(() => {
    if (isKnown && triedAgain.current) onRecovered();
  }, [isKnown]);
  if (!agents && !err) return <p className="base-quiet">Looking for coding agents on this computer…</p>;
  const isBusy = Object.values(actions.busy).some((action) => action !== undefined);
  const here = onThePage(agents?.agents ?? [], actions);
  const tryAgain = () => {
    triedAgain.current = true;
    lookAgain();
  };
  return (
    <>
      <p>An agent that you connect can search your notes, and to some agents rhebok also gives notes with each prompt. You can change this later in Integrations.</p>
      <p className="base-note base-quiet setup-said" role="status">{said}</p>
      <div role="alert">
        {err && agents && <Notice kind="blocked" title="rhebok could not look again"><p>What you see here can be out of date: {err}</p></Notice>}
      </div>
      {!agents && err && <LoadFailure what="the list of coding agents" reason={err} onRetry={tryAgain} />}
      {agents && here.length === 0 && <NoAgents heading="h3">You can go on without one. Integrations has a text to copy for any MCP client.</NoAgents>}
      {agents && <div className="setup-agents"><AgentList agents={here} actions={actions} heading="h3" showsRecommended injector={injector} /></div>}
      <div className="acts setup-go-on">
        <button type="button" className="base-button base-button-main" onClick={onNext} disabled={isBusy}>Continue</button>
      </div>
    </>
  );
}
