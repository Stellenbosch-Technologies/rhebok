import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  checkConfig,
  describeError,
  getConfig,
  reasonOf,
  saveConfig,
  setEmbedEndpoint,
  type ConfigCheck,
  type ConfigState,
  type EmbedEndpointChange,
  type FieldError,
  type Stats,
  type TomlValue,
} from "../api";
import { count, PageHead } from "../components";
import { useIndexRunner } from "../indexRun";
import { LoadFailure, Notice } from "../Notice";
import type { Ctx } from "../settings/fields";
import { FileProblems } from "../settings/FileProblems";
import { useNextFocus, useRoomBelow } from "../settings/focus";
import { sentence } from "../settings/names";
import { change, countsFrom, fieldId, needsReindex, original, same, sectionOf, toPatch, type Pending, type Section } from "../settings/model";
import { plain } from "../settings/problems";
import { Rebuild } from "../settings/Rebuild";
import { SaveBar } from "../settings/SaveBar";
import { SectionList } from "../settings/SectionList";
import {
  AdvancedSection,
  DocumentsSection,
  EmbeddingSection,
  MemorySection,
  RetrievalSection,
  SourcesSection,
  UpdatesSection,
} from "../settings/sections";

export type SettingsRequest = { section: Section; n: number; focus?: string };

type Checked = { key: string; result: ConfigCheck };

type Saved = { path: string; counts: string };

const CONTROLS = ":is(input:checked, input:not([type=radio]), select, textarea):not(:disabled)";
const FOUND = ["settings-found", "ring-2"];

function sameError(a: FieldError, b: FieldError): boolean {
  return a.path === b.path && a.message === b.message;
}

function merge(a: FieldError[], b: FieldError[]): FieldError[] {
  return [...a, ...b.filter((e) => !a.some((x) => sameError(x, e)))];
}

function placeOf(path: string): HTMLElement | null {
  const parts = path.split(".");
  while (parts.length) {
    const found = document.getElementById(fieldId(parts.join(".")));
    if (found) return found;
    parts.pop();
  }
  return null;
}

function Head() {
  return (
    <PageHead title="Settings">
      <p>Nothing needs a restart. Most changes count from your next prompt on. What you change about the things that rhebok reads counts from the next index run on.</p>
    </PageHead>
  );
}

export default function SettingsTab({
  stats,
  request,
  active,
  onSaved,
}: {
  stats: Stats | null;
  request: SettingsRequest | null;
  active: boolean;
  onSaved: () => void;
}) {
  const [state, setRead] = useState<ConfigState | null>(null);
  const [loadErr, setLoadErr] = useState<string | null>(null);
  const [pending, setPending] = useState<Pending>({});
  const [checked, setChecked] = useState<Checked | null>(null);
  const [serverErrors, setServerErrors] = useState<FieldError[]>([]);
  const [section, setSection] = useState<Section>(request?.section ?? "Sources");
  const [preview, setPreview] = useState(false);
  const [saving, setSaving] = useState(false);
  const [reading, setReading] = useState(false);
  const [endpointBusy, setEndpointBusy] = useState(false);
  const [conflict, setConflict] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [lostEndpoint, setLostEndpoint] = useState<string | null>(null);
  const [saved, setSaved] = useState<Saved | null>(null);
  const [mustReindex, setMustReindex] = useState(false);
  const [focus, setFocus] = useState<{ path: string; n: number } | null>(null);
  const writing = useRef(false);
  const unsaved = useRef(pending);
  unsaved.current = pending;
  const setsUp = useRef(false);
  const newest = useRef(0);
  const start = useRef<HTMLDivElement>(null);
  const place = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const rebuild = useRef<HTMLDivElement>(null);
  const lastField = useRef<string | null>(null);
  const focusNext = useNextFocus();
  const makeRoom = useRoomBelow();
  const holdBar = useCallback((el: HTMLDivElement | null) => {
    bar.current = el;
    makeRoom(el);
  }, []);
  const runner = useIndexRunner();

  const setState = (next: ConfigState) => {
    newest.current += 1;
    setRead({ ...next, errors: next.errors.map(plain) });
  };

  const load = async (keepPending: boolean) => {
    setLoadErr(null);
    const asked = ++newest.current;
    try {
      const next = await getConfig();
      if (asked !== newest.current) return;
      setState(next);
      if (!keepPending) setPending({});
      setServerErrors([]);
    } catch (e) {
      if (asked === newest.current) setLoadErr(describeError(e));
    }
  };

  const lookForOtherChanges = async (known: ConfigState) => {
    const asked = ++newest.current;
    try {
      const next = await getConfig();
      if (asked !== newest.current) return;
      setLoadErr(null);
      if (next.etag === known.etag) return;
      const isChangedTwice = Object.keys(unsaved.current).some((path) => !same(original(known, path), original(next, path)));
      if (isChangedTwice) setConflict(true);
      else setState(next);
    } catch (e) {
      if (asked === newest.current) setLoadErr(describeError(e));
    }
  };

  useEffect(() => {
    if (!active || writing.current || reading || conflict) return;
    if (state) lookForOtherChanges(state);
    else load(false);
  }, [active]);

  useEffect(() => {
    if (!request) return;
    if (request.focus) {
      setSection(sectionOf(request.focus));
      setFocus({ path: request.focus, n: request.n });
    } else setSection(request.section);
  }, [request?.n]);

  const patchKey = useMemo(() => JSON.stringify(toPatch(pending)), [pending]);
  const dirtyCount = Object.keys(pending).length;

  useEffect(() => {
    setServerErrors([]);
    if (dirtyCount === 0) {
      setChecked(null);
      return;
    }
    let current = true;
    const timer = setTimeout(() => {
      checkConfig(toPatch(pending))
        .then(({ errors, blocking }) => current && setChecked({ key: patchKey, result: { errors: errors.map(plain), blocking: blocking.map(plain) } }))
        .catch(() => current && setChecked({ key: patchKey, result: { errors: [], blocking: [] } }));
    }, 300);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [patchKey]);

  useEffect(() => {
    if (!conflict || dirtyCount > 0) return;
    setConflict(false);
    load(true);
  }, [conflict, dirtyCount]);

  useEffect(() => {
    if (!focus || !state) return;
    const target = placeOf(focus.path);
    if (!target && section !== "Advanced") {
      setSection("Advanced");
      return;
    }
    const shown = target ?? document.getElementById(fieldId("raw"));
    if (!shown) return;
    (shown.querySelector<HTMLElement>(CONTROLS) ?? shown).focus({ preventScroll: true });
    shown.scrollIntoView({ block: "center" });
    shown.classList.add(...FOUND);
    setTimeout(() => shown.classList.remove(...FOUND), 1600);
    setFocus(null);
  }, [focus, section, state]);

  useLayoutEffect(() => {
    if (!focus && place.current && place.current.getBoundingClientRect().top < 0) place.current.scrollIntoView({ block: "start" });
  }, [section]);

  const backToTheForm = () => {
    const field = lastField.current && document.getElementById(fieldId(lastField.current));
    if (!field) return heading.current;
    field.scrollIntoView({ block: "nearest" });
    return field;
  };

  const showRebuild = () => {
    rebuild.current?.scrollIntoView({ block: "center" });
    return rebuild.current;
  };

  const firstLoad = async () => {
    focusNext(() => start.current);
    await load(false);
    focusNext(() => heading.current ?? start.current?.querySelector("button"));
  };

  if (!state) {
    return (
      <div className="page" data-testid="settings">
        <Head />
        <div ref={start} tabIndex={-1}>
          <p className="base-quiet" role="status">{!loadErr && "Loading…"}</p>
          {loadErr && <LoadFailure what="your settings" reason={loadErr} onRetry={firstLoad} />}
        </div>
      </div>
    );
  }

  const fresh = checked !== null && checked.key === patchKey;
  const checking = dirtyCount > 0 && !fresh;
  const blocking = merge(fresh ? checked.result.blocking : [], serverErrors);
  const errors = merge(dirtyCount === 0 ? state.errors : fresh ? checked.result.errors : state.errors, serverErrors);
  const locked = saving || endpointBusy || reading;

  const edit = (next: (p: Pending) => Pending) => {
    setPreview(false);
    setFailure(null);
    setSaved(null);
    setPending(next);
  };
  const set = (path: string, value: TomlValue | null) => {
    if (!writing.current) edit((p) => change(state, p, path, value));
  };
  const ctx: Ctx = { state, pending, errors, blocking, locked, set };

  const jump = (path: string) => {
    setSection(sectionOf(path));
    setFocus({ path, n: Date.now() });
  };

  const discard = () => {
    if (writing.current) return;
    edit(() => ({}));
    setServerErrors([]);
    focusNext(backToTheForm);
  };

  const openPreview = (isOpen: boolean) => {
    setPreview(isOpen);
    setFailure(null);
    focusNext(() => bar.current?.querySelector<HTMLElement>(isOpen ? "h2" : ".base-button-main"));
  };

  const refuse = (why: string) => {
    setFailure(why);
    focusNext(() => bar.current?.querySelector<HTMLElement>(".settings-fix, .base-button-main:not(:disabled)"));
  };

  const save = async () => {
    if (writing.current || blocking.length > 0 || checking) return;
    const sent = pending;
    writing.current = true;
    setSaving(true);
    setFailure(null);
    try {
      const result = await saveConfig(state.etag, toPatch(sent));
      if (result.kind === "saved") {
        const isAnotherModel = needsReindex(state, sent);
        setState(result.state);
        setPending({});
        setPreview(false);
        setServerErrors([]);
        setSaved({ path: result.state.path, counts: countsFrom(sent) });
        if (isAnotherModel) {
          runner.forget();
          setMustReindex(true);
        }
        focusNext(isAnotherModel ? showRebuild : backToTheForm);
        onSaved();
      } else if (result.kind === "conflict") {
        setPreview(false);
        setConflict(true);
      } else {
        setServerErrors(result.errors.map(plain));
        setPreview(false);
        refuse(result.error);
      }
    } catch (e) {
      refuse(reasonOf(e));
    } finally {
      writing.current = false;
      setSaving(false);
    }
  };

  const readAgain = async (keepPending: boolean) => {
    setConflict(false);
    setReading(true);
    focusNext(() => bar.current?.querySelector<HTMLElement>(".base-button-main") ?? heading.current);
    await load(keepPending);
    setReading(false);
    focusNext(backToTheForm);
  };

  const onEndpoint = async (changeSet: EmbedEndpointChange): Promise<FieldError[] | null> => {
    if (writing.current) return null;
    writing.current = true;
    setEndpointBusy(true);
    setLostEndpoint(null);
    try {
      const result = await setEmbedEndpoint(changeSet);
      if (result.kind === "saved") {
        setState(result.state);
        onSaved();
        return null;
      }
      return result.errors;
    } catch (e) {
      return [{ path: "endpoint.url", message: reasonOf(e), line: null }];
    } finally {
      writing.current = false;
      setEndpointBusy(false);
    }
  };

  const closeSaved = () => {
    setSaved(null);
    focusNext(backToTheForm);
  };
  const closeRebuild = () => {
    setMustReindex(false);
    setSaved(null);
    focusNext(() => heading.current);
  };

  const closeLostEndpoint = () => {
    setLostEndpoint(null);
    focusNext(() => heading.current);
  };

  const changesIn = (s: Section) => Object.keys(pending).filter((p) => sectionOf(p) === s).length;
  const problemsIn = (s: Section) => errors.filter((e) => sectionOf(e.path) === s).length;

  const news = [
    saving && "rhebok saves your settings. You cannot change them until that is done.",
    reading && "rhebok reads config.toml again.",
    failure && `Nothing is saved. ${failure}`,
    saved && `Saved in ${saved.path}. ${saved.counts}`,
    dirtyCount > 0 && !saving && `${count(dirtyCount, "unsaved change")}.`,
    dirtyCount > 0 && !checking && blocking.length > 0 && `${count(blocking.length, "problem")} before you can save.`,
  ];

  const isBuiltAgain = mustReindex && runner.state.phase === "done" && runner.state.reindex;

  return (
    <div className="page settings" data-testid="settings">
      <Head />
      <p className="unseen" role="status">{news.filter(Boolean).join(" ")}</p>
      <p className="unseen" role="status" data-testid="settings-rebuilt">{isBuiltAgain && "The index is built again. Searches work again, with the new settings."}</p>
      {loadErr && <LoadFailure what="your settings again" reason={loadErr} onRetry={() => readAgain(true)} />}
      <div role="alert">
        {lostEndpoint && (
          <Notice kind="blocked" title="The endpoint is not saved" testid="endpoint-not-saved" onClose={closeLostEndpoint}>
            <p>{lostEndpoint} Open “Embedding” to try again.</p>
          </Notice>
        )}
        <FileProblems errors={state.errors} isUnreadable={state.file === null} onJump={jump} />
      </div>
      <div className="settings-rebuild" ref={rebuild} tabIndex={-1}>
        {mustReindex && <Rebuild runner={runner} isJustSaved={saved !== null} isMain={dirtyCount === 0} onLostFocus={showRebuild} onClose={closeRebuild} />}
      </div>
      <div className="settings-place" ref={place}>
        <div className="settings-side">
          <SectionList current={section} problemsIn={problemsIn} changesIn={changesIn} onOpen={setSection} />
          <p className="settings-file base-note base-quiet">
            These settings stand in <code>{state.path}</code>.{!state.exists && " This file is not there yet. The first Save makes it."}
          </p>
        </div>
        <div className="settings-section" onFocus={(e) => (lastField.current = e.target.closest<HTMLElement>("[data-path]")?.dataset.path ?? lastField.current)}>
          <h2 ref={heading} tabIndex={-1}>{section}</h2>
          {section === "Sources" && <SourcesSection ctx={ctx} runner={runner} />}
          {section === "Retrieval" && <RetrievalSection ctx={ctx} bench={stats?.bench ?? null} />}
          {section === "Embedding" && (
            <EmbeddingSection
              ctx={ctx}
              onEndpoint={onEndpoint}
              onLost={(problems) => setLostEndpoint(problems.map((e) => `${sentence(e.message)}.`.replace("..", ".")).join(" "))}
              setsUp={setsUp}
              onLocalSetUp={async () => {
                await load(true);
                onSaved();
              }}
            />
          )}
          {section === "Memory" && <MemorySection ctx={ctx} />}
          {section === "Documents" && <DocumentsSection ctx={ctx} />}
          {section === "Updates & backup" && <UpdatesSection ctx={ctx} />}
          {section === "Advanced" && <AdvancedSection ctx={ctx} onRaw={(next) => edit(() => next)} />}
        </div>
      </div>
      {dirtyCount > 0 && (
        <SaveBar
          bar={holdBar}
          state={state}
          pending={pending}
          problems={blocking.length}
          isChecking={checking}
          working={saving ? "Saving…" : reading ? "Reading…" : null}
          isLocked={locked}
          isPreview={preview}
          isConflict={conflict}
          failure={failure}
          onPreview={openPreview}
          onSave={save}
          onDiscard={discard}
          onFix={() => jump(blocking[0].path)}
          onJump={jump}
          onReload={() => readAgain(false)}
          onKeep={() => readAgain(true)}
        />
      )}
      {dirtyCount === 0 && saved && !mustReindex && (
        <div className="stays-below settings-bar" data-testid="settings-notice" ref={makeRoom}>
          <div className="settings-bar-line" data-status="done">
            <p className="settings-saved"><span className="base-icon" aria-hidden="true" /><span><b>Saved.</b> {saved.counts}</span></p>
            <button type="button" className="text-button" onClick={closeSaved}>Close this message</button>
          </div>
        </div>
      )}
    </div>
  );
}
