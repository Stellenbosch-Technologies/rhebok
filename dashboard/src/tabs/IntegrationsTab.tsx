import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { type Agent, type ConfigState, getConfig, reasonOf, type Stats } from "../api";
import { PageHead } from "../components";
import { AgentList } from "../integrations/AgentList";
import { onThePage, useAgentActions, useAgents } from "../integrations/agents";
import { NoAgents } from "../integrations/NoAgents";
import { NotInstalled } from "../integrations/NotInstalled";
import { OtherClients } from "../integrations/OtherClients";
import { Sessions } from "../integrations/Sessions";
import { useLookAgain } from "../integrations/useLookAgain";
import { nextToConnect } from "../integrations/words";
import { LoadFailure, Notice } from "../Notice";
import { Press } from "../Press";

export default function IntegrationsTab({
  stats,
  active,
  onOpenSetting,
  onAgentsChanged,
}: {
  stats: Stats | null;
  active: boolean;
  onOpenSetting: (key: string) => void;
  onAgentsChanged: () => void;
}) {
  const known = useAgents(active);
  const { agents, err, reload } = known;
  const [config, setConfig] = useState<ConfigState | null>(null);
  const [configErr, setConfigErr] = useState<string | null>(null);
  const readSettings = () => getConfig().then(setConfig).catch((e) => setConfigErr(reasonOf(e)));
  const look = () => {
    readSettings();
    return reload();
  };
  const { isLooking, said, lookAgain } = useLookAgain(look, "Looking for coding agents…", (time) => `rhebok looked again at ${time}.`);
  const page = useRef<HTMLDivElement>(null);
  const triedAgain = useRef(false);
  const actions = useAgentActions(known, onAgentsChanged);
  useEffect(() => {
    if (active) readSettings();
  }, [active]);
  const isKnown = agents !== null;
  useLayoutEffect(() => {
    if (isKnown && triedAgain.current) page.current?.querySelector<HTMLElement>(".page-head button")?.focus();
  }, [isKnown]);

  const tryAgain = () => {
    triedAgain.current = true;
    lookAgain();
  };

  const here = onThePage(agents?.agents ?? [], actions);
  const missing = agents?.agents.filter((a) => !here.includes(a)) ?? [];
  const settings = config?.effective;
  const isUnread = settings === undefined && configErr !== null;
  const injector = isUnread ? null : settings?.prehook?.injector;
  const sessionsOf = (agent: Agent) =>
    agent.capabilities.transcripts && settings && <Sessions agent={agent} settings={settings} stats={stats} onOpenSetting={onOpenSetting} />;

  return (
    <div className="page integrations" ref={page}>
      <PageHead
        title="Integrations"
        aside={
          <div className="agent-look">
            <span className="base-note base-quiet" role="status">{said}</span>
            <Press isOff={isLooking} onPress={lookAgain}>Look again</Press>
          </div>
        }
      >
        <p>Which coding agents use rhebok, and what each one gets.</p>
      </PageHead>
      <div role="alert">
        {err && agents && <Notice kind="blocked" title="rhebok could not look again"><p>What you see here can be out of date: {err}</p></Notice>}
        {isUnread && agents && <Notice kind="blocked" title="rhebok could not read your settings"><p>What an agent gets can be different from what you see here. {configErr}</p></Notice>}
      </div>
      {!agents && err && <LoadFailure what="the list of coding agents" reason={err} onRetry={tryAgain} />}
      {!agents && !err && <p className="base-quiet">Looking for coding agents…</p>}
      {agents && (
        <div data-testid="integrations">
          {here.length === 0 && <NoAgents>Any other MCP client can use rhebok too: copy one of the texts below.</NoAgents>}
          <AgentList agents={here} actions={actions} mainId={nextToConnect(here)?.id} injector={injector} sessionsOf={sessionsOf} />
          {missing.length > 0 && <NotInstalled agents={missing} injector={injector} />}
          <OtherClients snippets={agents.snippets} />
        </div>
      )}
    </div>
  );
}
