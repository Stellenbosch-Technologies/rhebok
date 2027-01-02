import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { deleteMemory, describeError, getMemories, reasonOf, saveMemory, type Memories } from "../api";
import { Confirm, PageHead } from "../components";
import { EMPTY } from "../drawings";
import { draftFrom, NEW_DRAFT, refusal, sameDraft, sameText, type Draft } from "../memories/draft";
import { MemoryEditor, type Busy, type NotDone } from "../memories/MemoryEditor";
import { MemoryFilter, MemoryList, type Filter } from "../memories/MemoryList";
import { clip, isGone, kindName, namesOfProjects, projectOf, WAS_GONE } from "../memories/words";
import { LoadFailure, Notice } from "../Notice";
import { useNextFocus } from "../settings/focus";
import { WithCode } from "../WithCode";

type Message = { title: string; words?: string; kind?: "review" | "blocked"; open?: string; kept?: boolean; isAboutDraft?: boolean };

type Leave = { to: "pick"; id: string } | { to: "new" } | { to: "close" };

type Saved = Awaited<ReturnType<typeof saveMemory>>;

function whatWasSaved(saved: Saved, editedId: string | null, isChanged: boolean): Message {
  if (editedId === null && saved.outcome === "replaced") {
    const gone = saved.previous_title ? `“${saved.previous_title}”` : "The other one";
    return { title: "The memory is saved, and it replaced another one", words: `${gone} said nearly the same, so it is gone.`, kind: "review" };
  }
  if (editedId === null) return { title: "The memory is saved" };
  return { title: isChanged ? "Your change is saved" : "The memory is saved", words: saved.id === editedId ? undefined : `The memory has a new id now: ${saved.id}.` };
}

function NothingSaved() {
  return (
    <div className="base-empty">
      <div className="base-empty-art" aria-hidden="true" dangerouslySetInnerHTML={EMPTY} />
      <div className="base-empty-words">
        <h2 className="base-part">Nothing is saved yet</h2>
        <p>A memory is a short text that your agent gets when it fits the question. Write one here, or tell your agent: “Remember that we use pnpm in this project.” In a terminal, <code>rhebok memory add</code> saves one too.</p>
      </div>
    </div>
  );
}

export default function MemoriesTab({ active, onWritten }: { active: boolean; onWritten: () => void }) {
  const [data, setData] = useState<Memories | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [filter, setFilter] = useState<Filter>({ kind: "all", project: "all", words: "" });
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [baseline, setBaseline] = useState<Draft | null>(null);
  const [failure, setFailure] = useState<NotDone | null>(null);
  const [message, setMessage] = useState<Message | null>(null);
  const [stale, setStale] = useState<string | null>(null);
  const [busy, setBusy] = useState<Busy>(null);
  const [isDeleting, setIsDeleting] = useState(false);
  const [leaving, setLeaving] = useState<Leave | null>(null);
  const panelGeneration = useRef(0);
  const writing = useRef(false);
  const isNews = useRef(false);
  const focusNext = useNextFocus();
  const newestRead = useRef(0);
  const page = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const cameFrom = useRef<{ id: string | null; at: number } | null>(null);

  const show = (fresh: Memories) => {
    setData(fresh);
    setStale(null);
  };

  const firstLoad = () => {
    const mine = ++newestRead.current;
    const ifNewest = (tell: () => void) => mine === newestRead.current && tell();
    setErr(null);
    setData(null);
    getMemories().then(
      (d) => ifNewest(() => show(d)),
      (e) => ifNewest(() => setErr(describeError(e))),
    );
  };

  const readAgainQuietly = () => {
    const mine = ++newestRead.current;
    getMemories()
      .then((d) => {
        if (mine === newestRead.current && !d.unavailable) show(d);
      })
      .catch(() => {});
  };

  const load = async (): Promise<Memories> => {
    newestRead.current += 1;
    const d = await getMemories();
    if (d.unavailable) throw new Error(d.unavailable);
    show(d);
    return d;
  };

  const readAgain = () =>
    load().catch((e) => {
      setStale(describeError(e));
      return null;
    });

  useEffect(() => {
    if (!active) return;
    if (data) readAgainQuietly();
    else firstLoad();
  }, [active]);

  const all = useMemo(() => [...(data?.memories ?? [])].sort((a, b) => b.facts.created - a.facts.created), [data]);
  const selected = all.find((m) => m.id === selectedId) ?? null;
  const projects = useMemo(
    () => [...namesOfProjects(all)].sort(([a], [b]) => a.localeCompare(b)),
    [all],
  );
  const project = projects.some(([path]) => path === filter.project) ? filter.project : "all";

  const shown = useMemo(() => {
    const words = filter.words.trim().toLowerCase();
    return all.filter((m) => {
      if (filter.kind !== "all" && m.facts.kind !== filter.kind) return false;
      if (project !== "all" && projectOf(m) !== project) return false;
      return [m.text, m.title, m.id].some((text) => text.toLowerCase().includes(words));
    });
  }, [all, filter, project]);

  const isChanged = draft !== null && baseline !== null && !sameDraft(draft, baseline);
  const locked = busy !== null;
  const isOpen = draft !== null;

  useLayoutEffect(() => {
    if (!page.current?.checkVisibility()) {
      if (!isOpen) cameFrom.current = null;
      return;
    }
    if (isOpen) {
      const list = page.current?.querySelector<HTMLElement>(".memory-list");
      if (!list?.checkVisibility()) window.scrollTo(0, 0);
      const panel = heading.current?.closest("section");
      if (!panel || panel.contains(document.activeElement)) return;
      panel.scrollTop = 0;
      heading.current?.focus({ preventScroll: true });
      return;
    }
    const { id, at } = cameFrom.current ?? {};
    cameFrom.current = null;
    if (at === undefined || document.activeElement !== document.body) return;
    window.scrollTo(0, at);
    const row = page.current?.querySelector<HTMLElement>(`[data-memory="${id}"]`) ?? page.current?.querySelector<HTMLElement>(".page-head button");
    row?.focus({ preventScroll: true });
  }, [isOpen, selectedId]);

  useLayoutEffect(() => {
    if (!message || !isNews.current) return;
    isNews.current = false;
    if (page.current?.checkVisibility()) page.current.querySelector(isOpen ? ".memory-news" : ":scope > [role=status]")?.scrollIntoView({ block: "nearest" });
  }, [message]);

  const tell = (news: Message) => {
    isNews.current = true;
    setMessage(news);
  };

  const openPanel = (id: string | null, next: Draft | null, saved = next) => {
    panelGeneration.current += 1;
    if (next) cameFrom.current = { id, at: cameFrom.current?.at ?? window.scrollY };
    setSelectedId(id);
    setDraft(next);
    setBaseline(saved);
    setFailure(null);
    setIsDeleting(false);
    setLeaving(null);
  };

  const letGoOfGoneMemory = () => {
    if (isChanged) openPanel(null, { ...draft, id: null }, NEW_DRAFT);
    else openPanel(null, null);
    tell({ title: WAS_GONE, kind: isChanged ? "review" : undefined, kept: isChanged });
  };

  const readAgainWithoutGoneMemory = async () => {
    onWritten();
    await readAgain();
    letGoOfGoneMemory();
  };

  useEffect(() => {
    if (writing.current || !draft?.id || !baseline) return;
    const now = all.find((m) => m.id === draft.id);
    if (!now) return letGoOfGoneMemory();
    const fresh = draftFrom(now);
    if (sameDraft(fresh, baseline)) return;
    setBaseline(fresh);
    if (isChanged) tell({ title: "This memory was changed elsewhere", words: "The list shows the new text. Save puts yours in its place.", kind: "review", kept: true, isAboutDraft: true });
    else setDraft(fresh);
  }, [data]);

  const go = (to: Leave) => {
    if (to.to !== "pick") {
      setMessage((m) => (to.to === "new" || m?.isAboutDraft ? null : m && { ...m, kept: false }));
      return openPanel(null, to.to === "new" ? { ...NEW_DRAFT } : null);
    }
    const m = all.find((x) => x.id === to.id);
    if (!m) {
      setLeaving(null);
      tell({ title: "This memory is not in the list any more", words: `So it cannot be opened: ${to.id}.`, kind: "review" });
      return;
    }
    setMessage(null);
    openPanel(m.id, draftFrom(m));
  };

  const request = (to: Leave) => {
    if (writing.current) return;
    if (to.to === "pick" && to.id === selectedId) return;
    if (isChanged) setLeaving(to);
    else go(to);
  };

  const edit = (patch: Partial<Draft>) => {
    panelGeneration.current += 1;
    setFailure(null);
    setMessage((m) => (m?.kind ? m : null));
    setDraft((d) => (d ? { ...d, ...patch } : d));
  };

  const save = async () => {
    if (!draft || writing.current) return;
    const problem = refusal(draft);
    if (problem) {
      setMessage(null);
      setFailure({ title: "Not saved", words: problem });
      return;
    }
    const sent = draft;
    const token = panelGeneration.current;
    const stillHere = () => panelGeneration.current === token;
    writing.current = true;
    setBusy({ op: "save", label: clip(sent.text) });
    setFailure(null);
    setMessage(null);
    setIsDeleting(false);
    setLeaving(null);
    try {
      let saved: Saved;
      try {
        saved = await saveMemory({
          kind: sent.kind,
          text: baseline && sameText(sent, baseline) ? baseline.text : sent.text,
          scope: sent.global ? "global" : sent.scope,
          confidence: Number(sent.confidence),
          ...(sent.id ? { id: sent.id } : {}),
        });
      } catch (e) {
        const words = reasonOf(e);
        if (isGone(words)) await readAgainWithoutGoneMemory();
        else if (stillHere()) setFailure({ title: "Not saved", words });
        else tell({ title: `“${clip(sent.text)}” is not saved`, words, kind: "blocked" });
        return;
      }
      if (saved.outcome !== "duplicate") onWritten();
      const fresh = await readAgain();
      if (saved.outcome === "duplicate") {
        tell({ title: "Nothing was saved", words: "A memory that says nearly the same exists already.", kind: "review", kept: stillHere(), open: saved.id });
        return;
      }
      const landed = fresh?.memories.find((m) => m.id === saved.id) ?? null;
      const outcome = whatWasSaved(saved, sent.id, isChanged);
      if (fresh && !landed) tell({ ...outcome, words: [outcome.words, `It is not in the list yet. Its id is ${saved.id}.`].filter(Boolean).join(" "), kind: "review" });
      else tell(outcome);
      if (!stillHere()) return;
      if (fresh) openPanel(landed?.id ?? null, landed && draftFrom(landed));
      else openPanel(saved.id, { ...sent, id: saved.id });
    } finally {
      writing.current = false;
      setBusy(null);
    }
  };

  const remove = async () => {
    if (!selected || writing.current) return;
    const { id, title } = selected;
    const token = panelGeneration.current;
    writing.current = true;
    setBusy({ op: "delete", label: title });
    setFailure(null);
    setMessage(null);
    setLeaving(null);
    try {
      let gone;
      try {
        gone = await deleteMemory(id);
      } catch (e) {
        const words = reasonOf(e);
        if (isGone(words)) await readAgainWithoutGoneMemory();
        else if (panelGeneration.current === token) setFailure({ title: "Not deleted", words });
        else tell({ title: `“${title}” is not deleted`, words, kind: "blocked" });
        return;
      }
      onWritten();
      await readAgain();
      if (panelGeneration.current === token) openPanel(null, null);
      tell({ title: `“${gone.title}” is deleted` });
    } finally {
      writing.current = false;
      setBusy(null);
    }
  };

  const unavailable = err ?? data?.unavailable ?? null;
  if (unavailable) return <div className="page"><PageHead title="Memories" /><LoadFailure what="your memories" reason={unavailable} onRetry={firstLoad} /></div>;
  if (!data) return <div className="page"><PageHead title="Memories" /><p className="base-quiet">Loading…</p></div>;

  const next = leaving?.to === "pick" ? `open “${clip(all.find((m) => m.id === leaving.id)?.title ?? leaving.id, 48)}”` : leaving?.to === "new" ? "start a new memory" : "close it";
  const lost = draft?.id ? "your changes" : `the new ${kindName(draft?.kind ?? "").toLowerCase()} that you were writing`;
  const question = leaving && (
    <Confirm title={`Discard ${lost} and ${next}?`} yes="Discard" no="Keep editing" isBusy={locked} onYes={() => { if (!writing.current) go(leaving); }} onNo={() => setLeaving(null)}>
      Nothing is saved until you press Save.
    </Confirm>
  );

  const besideTheNews = () => (document.activeElement === document.body ? page.current?.querySelector<HTMLElement>(isOpen ? ".memory-editor > .acts button" : ".page-head button") : null);
  const closeNews = () => {
    setMessage(null);
    setStale(null);
    focusNext(besideTheNews);
  };
  const readTheListAgain = async () => {
    if (await readAgain()) focusNext(besideTheNews);
  };

  const news = (
    <>
      {busy && <p className="base-quiet">{busy.op === "save" ? `Saving “${busy.label}”. This can take a minute when Ollama is busy.` : `Deleting “${busy.label}”.`}</p>}
      {(message || stale) && (
        <Notice title={message?.title ?? "The list can be out of date"} kind={message?.kind ?? (stale ? "review" : undefined)} onClose={closeNews}>
          {message?.words && <p><WithCode>{message.words}</WithCode></p>}
          {message?.kept && <p>What you typed is still in the editor.</p>}
          {stale && <p>The list could not be read again{message && ", so it can be out of date"}: <WithCode>{stale}</WithCode></p>}
          {stale && <button type="button" className="base-button" onClick={readTheListAgain}>Read the list again</button>}
          {message?.open && <button type="button" className="base-button" onClick={() => request({ to: "pick", id: message.open! })} disabled={locked}>Open that memory</button>}
        </Notice>
      )}
    </>
  );

  return (
    <div className="page memories" data-open={isOpen} ref={page}>
      <PageHead title="Memories" aside={<button type="button" className="base-button base-button-main" onClick={() => request({ to: "new" })} disabled={locked}>New memory</button>}>
        <p>What rhebok remembers for your agents: lessons, facts, and what was done in past sessions.</p>
      </PageHead>
      <div role="status">{!isOpen && news}</div>
      {all.length === 0 && !isOpen && <NothingSaved />}
      {all.length > 0 && <MemoryFilter filter={{ ...filter, project }} projects={projects} onChange={(change) => setFilter((f) => ({ ...f, ...change }))} />}
      <div className="memory-place" data-open={isOpen}>
        {all.length > 0 && <MemoryList shown={shown} all={all.length} projects={projects} selectedId={selectedId} locked={locked} onOpen={(id) => request({ to: "pick", id })} />}
        {draft && (
          <MemoryEditor
            heading={heading}
            draft={draft}
            memory={selected}
            isChanged={isChanged}
            busy={busy}
            failure={failure}
            leaving={question}
            news={news}
            isDeleting={isDeleting}
            onEdit={edit}
            onSave={save}
            onClose={() => request({ to: "close" })}
            onAskToDelete={setIsDeleting}
            onDelete={remove}
            onGone={readAgainQuietly}
          />
        )}
      </div>
    </div>
  );
}
