import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { describeError, getConfig, getStats, Stats } from "./api";
import HealthTab from "./tabs/HealthTab";
import GraphTab from "./tabs/GraphTab";
import SearchTab, { SearchSuggestion } from "./tabs/SearchTab";
import MemoriesTab from "./tabs/MemoriesTab";
import IntegrationsTab from "./tabs/IntegrationsTab";
import SettingsTab, { SettingsRequest } from "./tabs/SettingsTab";
import Onboarding from "./Onboarding";
import { Cover } from "./Cover";
import { useFocusThatStays } from "./focus";
import { onIndexRunEnded, watchIndexRun } from "./indexRun";
import { contents, tierOfAgent } from "./search/answer";
import { sectionOf } from "./settings/model";

const TABS = ["Graph", "Search", "Memories", "Integrations", "Health", "Settings"] as const;
type Tab = (typeof TABS)[number];

type Setup = "deciding" | "first" | "again" | "closed";

const SHOWS_THE_INDEX_RUN = new Set<Tab>(["Health", "Settings"]);

const SETUP_DISMISSED = "rhebok.setup.dismissed";

function setupDismissed(): boolean {
  try {
    return window.localStorage.getItem(SETUP_DISMISSED) === "1";
  } catch {
    return false;
  }
}

function dismissSetup() {
  try {
    window.localStorage.setItem(SETUP_DISMISSED, "1");
  } catch {}
}

export default function App() {
  const [tab, setTab] = useState<Tab>("Graph");
  const [setup, setSetup] = useState<Setup>("deciding");
  const isSetup = setup === "first" || setup === "again";
  const isShown = (t: Tab) => setup === "closed" && tab === t;
  // Tabs mount on first visit and then STAY mounted, hidden by CSS.
  // Unmounting threw away everything the tab had loaded, so returning to Graph
  // re-ran `/api/graph` — a store open and a full-graph scan — and re-simulated
  // the force layout from scratch, every single visit. It also discarded the
  // user's search results and their place in the graph. Still lazy: a tab you
  // never open never fetches anything.
  const [seen, setSeen] = useState<Set<Tab>>(() => new Set<Tab>(["Graph"]));
  const scrolledTo = useRef(new Map<Tab, number>());
  const page = useRef<HTMLElement>(null);
  useFocusThatStays(page);
  const show = (t: Tab) => {
    if (setup === "closed") scrolledTo.current.set(tab, window.scrollY);
    if (t !== tab) refreshStats();
    setTab(t);
    setSeen((s) => (s.has(t) ? s : new Set(s).add(t)));
  };
  const focusPage = () => {
    if (!page.current) return;
    page.current.tabIndex = -1;
    page.current.focus({ preventScroll: true });
  };
  const keepFocusWhenPageChanges = () => {
    if (document.activeElement === document.body || page.current?.contains(document.activeElement)) focusPage();
  };
  useLayoutEffect(() => {
    if (page.current?.contains(document.activeElement)) focusPage();
    window.scrollTo(0, isSetup ? 0 : (scrolledTo.current.get(tab) ?? 0));
  }, [tab, setup]);
  const openSetup = () => {
    scrolledTo.current.set(tab, window.scrollY);
    keepFocusWhenPageChanges();
    setSetup("again");
  };
  const [stats, setStats] = useState<Stats | null>(null);
  // Distinguishes "haven't loaded yet" from "tried and failed" — both leave
  // `stats` null, but only one of them should ever read as counts that will
  // never fill in. The counts themselves stay unobtrusive (no banner); Health
  // renders the message, from this same fetch rather than a second one.
  const [statsErr, setStatsErr] = useState<string | null>(null);
  const [memoryWrites, setMemoryWrites] = useState(0);
  const [indexRuns, setIndexRuns] = useState(0);
  const [settingsSaves, setSettingsSaves] = useState(0);
  const [agentChanges, setAgentChanges] = useState(0);
  const onAgentsChanged = () => setAgentChanges((n) => n + 1);
  const [settingsRequest, setSettingsRequest] = useState<SettingsRequest | null>(null);
  const refreshStats = () =>
    getStats()
      .then((s) => {
        setStats(s);
        setStatsErr(null);
      })
      .catch((e) => setStatsErr(describeError(e)));
  const openSources = () => {
    setSettingsRequest({ section: "Sources", n: Date.now() });
    show("Settings");
  };
  useEffect(
    () =>
      onIndexRunEnded(() => {
        refreshStats();
        setIndexRuns((n) => n + 1);
      }),
    [],
  );
  const watchesTheIndexRun = isSetup || SHOWS_THE_INDEX_RUN.has(tab) || stats?.documents === 0;
  useEffect(() => watchIndexRun(watchesTheIndexRun), [watchesTheIndexRun]);
  const openSetting = (key: string) => {
    setSettingsRequest({ section: sectionOf(key), n: Date.now(), focus: key });
    show("Settings");
  };
  const [suggestion, setSuggestion] = useState<SearchSuggestion | null>(null);
  useEffect(() => {
    if (setup !== "deciding") return;
    if (setupDismissed() || statsErr !== null) {
      setSetup("closed");
      return;
    }
    if (!stats) return;
    if (stats.documents > 0) {
      setSetup("closed");
      return;
    }
    getConfig()
      .then((c) => setSetup(c.effective.sources.length === 0 ? "first" : "closed"))
      .catch(() => setSetup("closed"));
  }, [stats, statsErr, setup]);
  const skipSetup = () => {
    dismissSetup();
    keepFocusWhenPageChanges();
    setSetup("closed");
  };
  const finishSetup = (query: string) => {
    dismissSetup();
    keepFocusWhenPageChanges();
    setSuggestion({ q: query, n: Date.now() });
    setSetup("closed");
    show("Search");
  };
  const [highlight, setHighlight] = useState<Set<string>>(new Set());
  const onHits = (ids: string[]) => setHighlight(new Set(ids));
  useEffect(() => {
    refreshStats();
  }, []);
  const counts = stats
    ? contents(stats, Object.values(stats.memory).reduce((all, n) => all + n, 0))
    : statsErr !== null ? "stats unavailable" : "";
  return (
    <div className="base-app">
      <div className="base-app-body">
        <Cover tabs={TABS} current={isSetup ? null : tab} onOpen={(t) => { setSetup((s) => (s === "deciding" ? s : "closed")); show(t); }} />
        <main ref={page} onMouseDown={(e) => e.currentTarget.removeAttribute("tabindex")} className={setup === "closed" && tab === "Graph" ? "base-sheet sheet-fills" : "base-sheet"}>
          {setup === "deciding" && <p className="base-quiet">Loading…</p>}
          {isSetup && <div className="tab"><Onboarding onSkip={skipSetup} onDone={finishSetup} onAgentsChanged={onAgentsChanged} /></div>}
          {(setup === "closed" || setup === "again") && <>
          {seen.has("Graph") && (
            <div className="tab tab-graph" hidden={!isShown("Graph")}>
              <GraphTab highlight={highlight} reloads={memoryWrites + indexRuns} onAddSource={openSources} onSetup={openSetup} />
            </div>
          )}
          {seen.has("Search") && (
            <div className="tab" hidden={!isShown("Search")}>
              <SearchTab
                onHits={onHits}
                suggestion={suggestion}
                counts={counts}
                active={isShown("Search")}
                agentTier={tierOfAgent(stats)}
                agentChanges={agentChanges + settingsSaves}
                noteChanges={memoryWrites + indexRuns + settingsSaves}
                nothingIndexed={stats?.documents === 0}
                onOpenModel={() => openSetting("embed.model")}
                onSetup={openSetup}
              />
            </div>
          )}
          {seen.has("Memories") && (
            <div className="tab" hidden={!isShown("Memories")}>
              <MemoriesTab
                active={isShown("Memories")}
                onWritten={() => {
                  refreshStats();
                  setMemoryWrites((n) => n + 1);
                }}
              />
            </div>
          )}
          {seen.has("Integrations") && (
            <div className="tab" hidden={!isShown("Integrations")}>
              <IntegrationsTab stats={stats} active={isShown("Integrations")} onOpenSetting={openSetting} onAgentsChanged={onAgentsChanged} />
            </div>
          )}
          {seen.has("Health") && (
            <div className="tab" hidden={!isShown("Health")}>
              {/* `active` stops the 2s progress poll while the tab is hidden —
                  staying mounted must not mean polling forever in the background. */}
              <HealthTab
                stats={stats}
                err={statsErr}
                active={isShown("Health")}
                onOpenSetting={openSetting}
                onOpenMemories={() => show("Memories")}
                onStatsChanged={refreshStats}
                onAgentsChanged={onAgentsChanged}
              />
            </div>
          )}
          {seen.has("Settings") && (
            <div className="tab" hidden={!isShown("Settings")}>
              <SettingsTab
                stats={stats}
                request={settingsRequest}
                active={isShown("Settings")}
                onSaved={() => refreshStats().then(() => setSettingsSaves((n) => n + 1))}
              />
            </div>
          )}
          {setup === "closed" && tab !== "Search" && <p className="counts base-note base-quiet base-tabular">{counts}</p>}
          </>}
        </main>
      </div>
    </div>
  );
}
