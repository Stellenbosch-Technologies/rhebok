import { useEffect, useRef, useState, type SubmitEvent } from "react";
import { flushSync } from "react-dom";
import { describeError, getAgents, getConfig, search } from "../api";
import { draw } from "../drawings";
import { condition, found, goes, headline, sentHits, TIERS, whatAgentsTake, whyNothing, type Answer, type YourAgent } from "../search/answer";
import { Notice } from "../search/Notice";
import { SentNotes } from "../search/SentNotes";
import { Failure, NothingIndexed, Shortfalls } from "../search/Shortfalls";
import { Stages } from "../search/Stages";

const EMPTY = { __html: draw.empty("rhebok") };

export type SearchSuggestion = { q: string; n: number };

function FirstVisit() {
  return (
    <div className="base-empty search-first">
      <div className="base-empty-art" aria-hidden="true" dangerouslySetInnerHTML={EMPTY} />
      <div className="base-empty-words">
        <h1 className="base-title">See what goes to your agent</h1>
        <p>Ask a question as you would ask your agent. You then see which notes rhebok adds to that prompt, and why.</p>
      </div>
    </div>
  );
}

function Summary({ answer, agent }: { answer: Answer; agent: YourAgent }) {
  const unless = condition(answer, agent);
  return (
    <>
      <h1 className="base-title">{headline(answer, agent)}</h1>
      {unless && <p>{unless}</p>}
      <p className="base-quiet base-tabular">
        {found(answer.ex)}
        {sentHits(answer.ex).length === 0 && ` ${whyNothing(answer.ex)}`}
      </p>
    </>
  );
}

type Known = Pick<YourAgent, "takes" | "hasProjects">;

const UNKNOWN: Known = { takes: null, hasProjects: false };

async function askWhatAgentsTake(): Promise<Known> {
  const [{ agents }, { effective, has_projects }] = await Promise.all([getAgents(), getConfig()]);
  return {
    takes: whatAgentsTake(agents, effective.prehook?.injector),
    hasProjects: has_projects,
  };
}

function useWhatAgentsTake(active: boolean, agentChanges: number): Known & { isAsking: boolean } {
  const [last, setLast] = useState<{ known: Known; after: number }>();
  useEffect(() => {
    if (!active) return;
    let live = true;
    askWhatAgentsTake()
      .catch(() => UNKNOWN)
      .then((known) => live && setLast({ known, after: agentChanges }));
    return () => {
      live = false;
    };
  }, [active, agentChanges]);
  return last?.after === agentChanges ? { ...last.known, isAsking: false } : { ...UNKNOWN, isAsking: true };
}

export default function SearchTab({
  onHits, suggestion, counts, active, agentTier, agentChanges, noteChanges, nothingIndexed, onOpenModel, onSetup,
}: {
  onHits: (docIds: string[]) => void;
  suggestion?: SearchSuggestion | null;
  counts: string;
  active: boolean;
  agentTier?: number;
  agentChanges: number;
  noteChanges: number;
  nothingIndexed: boolean;
  onOpenModel: () => void;
  onSetup: () => void;
}) {
  const [q, setQ] = useState("");
  const [chosen, setChosen] = useState<number>();
  const [answer, setAnswer] = useState<Answer | null>(null);
  const [inStages, setInStages] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [suggested, setSuggested] = useState<string | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const page = useRef<HTMLDivElement>(null);
  const running = useRef<{ asked: string } | null>(null);
  const newestQuestion = useRef<string>(null);
  const { isAsking, ...known } = useWhatAgentsTake(active, agentChanges);
  const agent: YourAgent = { ...known, tier: agentTier };
  useEffect(() => {
    if (newestQuestion.current === null) return;
    running.current = null;
    run(newestQuestion.current);
  }, [noteChanges]);
  useEffect(() => {
    if (!suggestion) return;
    setQ(suggestion.q);
    setSuggested(suggestion.q);
    run(suggestion.q);
  }, [suggestion?.n]);
  const keepFocus = (change: () => void) => {
    const hadFocus = page.current?.contains(document.activeElement);
    flushSync(change);
    if (hadFocus && document.activeElement === document.body) field.current?.focus();
  };
  const run = async (question: string) => {
    const asked = `${chosen} ${question}`;
    if (running.current?.asked === asked) return;
    const mine = { asked };
    running.current = mine;
    newestQuestion.current = question;
    setBusy(true);
    try {
      const ex = await search(question, chosen);
      if (running.current !== mine) return;
      keepFocus(() => {
        setErr(null);
        setAnswer({ ex, question, tier: chosen ?? agentTier });
      });
      if (!ex.error) onHits(ex.fused.map((h) => h.doc_id));
    } catch (e) {
      // A 503 that survived `api.ts`'s one retry (store busy — e.g. a
      // reindex mid-swap) used to reach here as an unhandled rejection:
      // the answer kept its stale value, the spinner reset, and the user saw
      // nothing happen at all. Surface it instead, distinct from the
      // embedding-outage notice, which comes from a 200 the server
      // sends on purpose.
      if (running.current === mine) keepFocus(() => setErr(describeError(e)));
    } finally {
      if (running.current === mine) {
        running.current = null;
        setBusy(false);
      }
    }
  };
  const ask = (e: SubmitEvent) => {
    e.preventDefault();
    if (q.trim()) run(q);
    else field.current?.focus();
  };
  const failure = err ?? answer?.ex.error;
  const shown = failure ? null : answer;
  const closeSuggestion = () => {
    setSuggested(null);
    field.current?.focus();
  };
  return (
    <div className="search" ref={page}>
      <form className="search-ask" role="search" onSubmit={ask}>
        <input ref={field} className="base-field" value={q} onChange={(e) => setQ(e.target.value)} enterKeyHint="search"
          aria-label="Search your knowledge base" placeholder="Search your knowledge base…" />
        <select className="base-field" aria-label="Quality of the search" value={chosen ?? agentTier ?? ""} onChange={(e) => setChosen(Number(e.target.value))}>
          {chosen === undefined && agentTier === undefined && <option value="">Quality: as in Settings</option>}
          {TIERS.map((name, i) => <option key={name} value={i}>Quality: {name}</option>)}
        </select>
        <button type="submit" className="base-button base-button-main">{busy ? "Searching…" : "Search"}</button>
      </form>
      <div role="status">
        {suggested !== null && suggested === q && (
          <Notice testid="suggested-query" title="Setup is done">
            <p>rhebok asked this to show you what it finds. Now type your own question above.</p>
            <button type="button" className="base-button" onClick={closeSuggestion}>Close</button>
          </Notice>
        )}
      </div>
      <div className={shown ? "search-sum" : undefined} data-testid={shown ? "search-summary" : undefined}>
        <div role="status" aria-busy={isAsking}>{shown && <Summary answer={shown} agent={agent} />}</div>
        {shown && (
          <button type="button" className="base-link base-link-alone" onClick={() => setInStages(!inStages)}>
            {inStages ? "Back to the list" : "See the five stages"}
          </button>
        )}
      </div>
      {failure && (nothingIndexed ? <NothingIndexed onSetup={onSetup} /> : <Failure error={failure} onOpenModel={onOpenModel} />)}
      <div role="status">{shown && <Shortfalls ex={shown.ex} />}</div>
      {shown && (
        <div key={shown.question}>
          <div hidden={inStages}><SentNotes ex={shown.ex} /></div>
          {inStages && <Stages ex={shown.ex} tier={shown.tier ?? agentTier} isSent={goes(shown, agent)} />}
        </div>
      )}
      {!failure && !answer && <FirstVisit />}
      <p className="counts base-note base-quiet base-tabular">{counts}</p>
    </div>
  );
}
