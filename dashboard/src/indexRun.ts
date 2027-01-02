import { useSyncExternalStore } from "react";
import { describeError, getIndexRun, getProgress, NO_ANSWER, reasonOf, startIndex, type IndexRun, type Progress } from "./api";
import { withCapital } from "./words";

export type IndexState =
  | { phase: "idle" }
  | { phase: "starting"; reindex: boolean }
  | { phase: "running"; reindex: boolean; pid: number | undefined; progress: Progress; isFromElsewhere: boolean }
  | { phase: "done"; reindex: boolean; pid: number }
  | { phase: "ended" }
  | { phase: "failed"; reason: string; pid?: number };

type Seen = { state: IndexState; isSilent: boolean; isUnreachable: boolean };

export type IndexRunner = Seen & { isBusy: boolean; progress: Progress; start: (reindex: boolean) => void; forget: () => void };

const WHILE_IT_RUNS = 700;
const WHILE_WATCHED = 2000;
const MISSES_BEFORE_SILENT = 3;
const NOTHING_RUNS: Progress = { idle: true };

let seen: Seen = { state: { phase: "idle" }, isSilent: false, isUnreachable: false };
let misses = 0;
let isWatched = false;
let isOutdated = false;
let newestLook = 0;
let timer: ReturnType<typeof setTimeout> | undefined;
const readers = new Set<() => void>();
const waiting = new Set<() => void>();

function say(change: Partial<Seen>) {
  if (Object.entries(change).every(([key, value]) => seen[key as keyof Seen] === value)) return;
  seen = { ...seen, ...change };
  readers.forEach((read) => read());
}

const isGoingOn = ({ phase }: IndexState): boolean => phase === "starting" || phase === "running";

function whatBecameOf(run: IndexRun): IndexState {
  if (run.ok) return { phase: "done", reindex: run.reindex, pid: run.pid };
  const why = run.code === null ? "because something else ended it" : `with the error code ${run.code}`;
  return { phase: "failed", pid: run.pid, reason: `rhebok index stopped ${why}. What it wrote is in ${run.log}` };
}

function follow(state: IndexState, reported: Progress, run: IndexRun | null | undefined): IndexState {
  const progress = run?.finished && run.pid === reported.pid ? NOTHING_RUNS : reported;
  const isRunning = state.phase === "running";
  if (run && !run.finished) return { phase: "running", reindex: run.reindex, pid: run.pid, progress, isFromElsewhere: false };
  if (isRunning && run && (!state.isFromElsewhere || run.pid === state.pid)) return whatBecameOf(run);
  if (!progress.idle) {
    const isOver = (state.phase === "done" || state.phase === "failed") && state.pid === progress.pid;
    return isOver ? state : { phase: "running", reindex: isRunning && state.reindex, pid: progress.pid, progress, isFromElsewhere: isRunning ? state.isFromElsewhere : true };
  }
  return isRunning && !state.progress.idle ? { phase: "ended" } : state;
}

function withoutOutdatedNews(before: IndexState, next: IndexState): IndexState {
  if (!isOutdated || next.phase === "starting") return next;
  const isSameRun = next.phase === "running" && (before.phase !== "running" || before.pid === next.pid);
  isOutdated = isSameRun;
  return isGoingOn(next) ? next : { phase: "idle" };
}

function lookLater() {
  clearTimeout(timer);
  if (seen.state.phase === "running") timer = setTimeout(look, WHILE_IT_RUNS);
  else if (isWatched && seen.state.phase !== "starting") timer = setTimeout(look, WHILE_WATCHED);
}

async function look() {
  clearTimeout(timer);
  const mine = ++newestLook;
  try {
    const [progress, { run }] = await Promise.all([getProgress(), getIndexRun()]);
    if (mine !== newestLook) return;
    const before = seen.state;
    misses = 0;
    say({ state: withoutOutdatedNews(before, follow(before, progress, run)), isSilent: false, isUnreachable: false });
    if (before.phase === "running" && seen.state.phase !== "running") waiting.forEach((tell) => tell());
  } catch (e) {
    if (mine !== newestLook) return;
    misses += 1;
    const isSilent = misses >= MISSES_BEFORE_SILENT;
    say({ isSilent, isUnreachable: isSilent && describeError(e) === NO_ANSWER });
  }
  lookLater();
}

async function start(reindex: boolean) {
  if (isGoingOn(seen.state)) return;
  newestLook += 1;
  clearTimeout(timer);
  isOutdated = false;
  say({ state: { phase: "starting", reindex } });
  const state = await startIndex(reindex).then(
    (answer): IndexState =>
      answer.kind === "busy"
        ? { phase: "failed", reason: `${withCapital(answer.error)}. Wait until that one is finished, then try again.` }
        : { phase: "running", reindex: answer.reindex, pid: answer.pid, progress: NOTHING_RUNS, isFromElsewhere: false },
    (e): IndexState => ({ phase: "failed", reason: reasonOf(e) }),
  );
  say({ state });
  look();
}

const forget = () => {
  isOutdated = isGoingOn(seen.state);
  if (!isOutdated) say({ state: { phase: "idle" } });
};

export function watchIndexRun(isOn: boolean) {
  isWatched = isOn;
  if (isGoingOn(seen.state)) return;
  if (isOn) look();
  else {
    newestLook += 1;
    clearTimeout(timer);
  }
}

export function onIndexRunEnded(tell: () => void): () => void {
  waiting.add(tell);
  return () => {
    waiting.delete(tell);
  };
}

function subscribe(read: () => void): () => void {
  readers.add(read);
  return () => {
    readers.delete(read);
  };
}

export function useIndexRunner(): IndexRunner {
  const now = useSyncExternalStore(subscribe, () => seen);
  const { state } = now;
  return { ...now, isBusy: isGoingOn(state), progress: state.phase === "running" ? state.progress : NOTHING_RUNS, start, forget };
}
