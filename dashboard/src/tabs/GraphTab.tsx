import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { describeError, getGraph, getMemories, type Graph, type Memories } from "../api";
import { PageHead } from "../components";
import { Controls, type Shows } from "../graph/Controls";
import { dotsOf, type Dot, type Dots } from "../graph/dots";
import { Drawing } from "../graph/Drawing";
import { Facts } from "../graph/Facts";
import { FindDot } from "../graph/FindDot";
import { Legend } from "../graph/Legend";
import { NoNotes } from "../graph/NoNotes";
import { howMany } from "../graph/words";
import { LoadFailure } from "../Notice";

type Choice = { dot: Dot; isInView: boolean };

const NO_DOTS: Dots = new Map();

function whyNotDrawn(dot: Dot, dots: Dots, shows: Shows): string | null {
  if (!dots.has(dot.id)) return "This dot is not in the graph any more.";
  if (dot.group === "session" && !shows.sessions) return "The drawing does not show this dot, because “Past sessions” is off.";
  if (dot.group === "entity" && !shows.names) return "The drawing does not show this dot, because “Names” is off.";
  return null;
}

function whatIsNotShown(shows: Shows, sessions: number, names: number): string | null {
  const off = [!shows.sessions && sessions > 0 && "Past sessions", !shows.names && names > 0 && "Names"].filter(Boolean);
  return off.length ? `Not shown now: ${off.join(" and ").toLowerCase()}.` : null;
}

export default function GraphTab({
  highlight,
  reloads,
  onAddSource,
  onSetup,
}: {
  highlight: Set<string>;
  reloads: number;
  onAddSource: () => void;
  onSetup: () => void;
}) {
  const [graph, setGraph] = useState<Graph | null>(null);
  const [memories, setMemories] = useState<Memories | null>(null);
  const [shows, setShows] = useState<Shows>({ sessions: false, names: true, minDocs: 2 });
  const [choice, setChoice] = useState<Choice | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [memoryAttempt, setMemoryAttempt] = useState(0);
  const [isReading, setIsReading] = useState(true);
  const page = useRef<HTMLDivElement>(null);
  const drawing = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const cameFrom = useRef<HTMLElement | null>(null);

  useEffect(() => {
    let live = true;
    setErr(null);
    setIsReading(true);
    getGraph(shows.minDocs)
      .then((g) => live && setGraph(g))
      .catch((e) => live && setErr(describeError(e)))
      .finally(() => live && setIsReading(false));
    return () => { live = false; };
  }, [attempt, reloads, shows.minDocs]);
  useEffect(() => {
    let live = true;
    getMemories()
      .catch((e): Memories => ({ memories: [], unavailable: describeError(e) }))
      .then((m) => live && setMemories(m));
    return () => { live = false; };
  }, [attempt, memoryAttempt, reloads]);

  const dots = useMemo(() => (graph ? dotsOf(graph) : NO_DOTS), [graph]);
  const all = useMemo(() => [...dots.values()], [dots]);
  const drawn = useMemo(
    () => all.filter((dot) => (shows.sessions || dot.group !== "session") && (shows.names || dot.group !== "entity")),
    [all, shows.sessions, shows.names],
  );
  const sessions = howMany(all, "session");
  const notShown = graph && whatIsNotShown(shows, sessions, graph.entities.length);
  const hasNotes = sessions > 0 || howMany(all, "note") > 0;
  const chosen = choice && (dots.get(choice.dot.id) ?? choice.dot);
  const moveTo = useMemo(() => (choice && !choice.isInView ? { id: choice.dot.id } : null), [choice]);

  useLayoutEffect(() => {
    if (!choice) return;
    heading.current?.focus({ preventScroll: true });
    heading.current?.closest("section")?.scrollIntoView({ block: "nearest" });
  }, [choice]);

  const choose = (dot: Dot, from: HTMLElement | null, isInView: boolean) => {
    if (from) cameFrom.current = from;
    setChoice({ dot, isInView });
  };

  const close = () => {
    const from = cameFrom.current?.isConnected ? cameFrom.current : page.current;
    setChoice(null);
    from?.focus();
  };

  const tryAgain = () => {
    page.current?.focus({ preventScroll: true });
    setAttempt((n) => n + 1);
  };

  const readMemories = () => {
    setMemories(null);
    setMemoryAttempt((n) => n + 1);
  };

  return (
    <div className="page graph" ref={page} tabIndex={-1}>
      <PageHead title="Graph"><p>Each dot is a note, a tag, a name or a memory. A line joins two that belong together.</p></PageHead>
      {err && <LoadFailure what="the graph" reason={graph ? `${err} The drawing below is from before.` : err} onRetry={tryAgain} />}
      <div role="status">{!graph && !err && <p className="base-quiet">Loading…</p>}</div>
      {graph && !hasNotes && <NoNotes isAlone={all.length === 0} onAddSource={onAddSource} onSetup={onSetup} />}
      {graph && all.length > 0 && (
        <>
          <Controls
            graph={graph}
            sessions={sessions}
            shows={shows}
            isReading={isReading}
            find={<FindDot dots={drawn} notShown={notShown} onChoose={(dot, field) => choose(dot, field, false)} />}
            onChange={(change) => setShows((s) => ({ ...s, ...change }))}
          />
          <div className="graph-place">
            <Drawing
              graph={graph}
              dots={drawn}
              notShown={notShown}
              highlight={highlight}
              chosen={chosen}
              moveTo={moveTo}
              place={drawing}
              legend={<Legend all={all} drawn={drawn} highlight={highlight} />}
              onChoose={(id) => choose(dots.get(id)!, drawing.current, true)}
            />
            {chosen && (
              <Facts
                key={chosen.id}
                heading={heading}
                graph={graph}
                dots={dots}
                chosen={chosen}
                notDrawn={whyNotDrawn(chosen, dots, shows)}
                memories={memories}
                readings={reloads}
                onChoose={(dot) => choose(dot, null, false)}
                onReadMemories={readMemories}
                onClose={close}
              />
            )}
          </div>
        </>
      )}
    </div>
  );
}
