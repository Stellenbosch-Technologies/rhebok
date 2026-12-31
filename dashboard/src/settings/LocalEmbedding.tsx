import { useEffect, useRef, useState, type RefObject } from "react";
import { describeError, getLocalEmbed, reasonOf, startLocalSetup, type LocalEmbed } from "../api";
import { Command } from "../components";
import { Failure } from "../Failure";
import { Notice } from "../Notice";
import { Press } from "../Press";
import { Choice, FieldErrors, type Ctx } from "./fields";
import { useNextFocus } from "./focus";
import { at, errorsFor, fieldId, valueOf } from "./model";
import { nameOf } from "./names";

type Note = { title: string; words: string; isFailure: boolean };

const BACKEND = "embed.backend";
const PLACES = { ollama: "Ollama", local: "rhebok itself, without Ollama" };

function failureOf({ setup }: LocalEmbed): Note {
  const code = setup.code !== null ? ` (exit code ${setup.code})` : "";
  const why = setup.error ? `: ${setup.error}` : `. The reason is at the end of ${setup.log ?? "db.log"}`;
  return { title: "The set up did not finish", words: `It stopped${code}${why}. Embedding still runs in Ollama.`, isFailure: true };
}

const DONE: Note = { title: "The set up is done", words: "Embedding now runs on this computer, and your prompts need no Ollama any more.", isFailure: false };

function NeedsSetUp({ local, isRunning, locked, onSetUp }: { local: LocalEmbed; isRunning: boolean; locked: boolean; onSetUp: () => void }) {
  return (
    <div className="settings-set-up" data-testid="local-setup">
      <p>
        First this computer needs ONNX Runtime and the files of the model EmbeddingGemma-2, about 1.1 GB. The set up looks for ONNX Runtime, downloads
        the model and checks it. Only then does embedding move to this computer.
      </p>
      {local.runtime === null && (
        <p>ONNX Runtime is not installed. Install it first, then set up: <Command name="the command that installs ONNX Runtime">{local.runtime_install}</Command></p>
      )}
      <div className="acts">
        <Press isOff={locked || isRunning} onPress={onSetUp}>{isRunning ? "Setting up…" : "Set up"}</Press>
        <span role="status" className="base-note base-quiet">{isRunning && <>rhebok downloads and checks the model. You can follow it in <code>{local.setup.log ?? "db.log"}</code>.</>}</span>
      </div>
    </div>
  );
}

export function LocalEmbedding({ ctx, setsUp, onSetUp }: { ctx: Ctx; setsUp: RefObject<boolean>; onSetUp: () => void }) {
  const [local, setLocal] = useState<LocalEmbed | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [wanted, setWanted] = useState(false);
  const [starting, setStarting] = useState(false);
  const [note, setNote] = useState<Note | null>(null);
  const place = useRef<HTMLDivElement>(null);
  const focusNext = useNextFocus();
  const sayFailure = (e: unknown) => {
    if (local) return;
    const isWaiting = document.activeElement === place.current;
    focusNext(() => (isWaiting ? place.current?.querySelector("button") : null));
    setFailure(describeError(e));
  };
  const refresh = () =>
    getLocalEmbed()
      .then((v) => {
        if (v.setup.running) setsUp.current = true;
        const hadFocus = place.current?.contains(document.activeElement);
        focusNext(() => (hadFocus && !place.current?.contains(document.activeElement) ? place.current : null));
        setLocal(v);
      })
      .catch(sayFailure);
  const tryAgain = () => {
    focusNext(() => place.current);
    setFailure(null);
    refresh();
  };
  useEffect(() => {
    refresh();
  }, []);
  useEffect(() => {
    if (!local?.setup.running) return;
    const t = setInterval(refresh, 2000);
    return () => clearInterval(t);
  }, [local?.setup.running]);
  useEffect(() => {
    if (!local || local.setup.running || !setsUp.current) return;
    setsUp.current = false;
    if (!local.setup.ok) return setNote(failureOf(local));
    setWanted(false);
    setNote(DONE);
    onSetUp();
  }, [local]);

  const gemma = ctx.state.embed_models.find((c) => c.id === "gemma")?.model;
  const savedModel = at(ctx.state.effective, "embed.model");
  if (!gemma || savedModel !== gemma || "embed.model" in ctx.pending) return null;
  const frame = { className: "settings-field", id: fieldId(BACKEND), "data-path": BACKEND, "data-testid": "embed-runs-in", tabIndex: -1, ref: place };
  if (!local) {
    return (
      <div {...frame}>
        <span className="field-name">{nameOf(BACKEND)}</span>
        {!failure && <p className="base-quiet" role="status">Loading…</p>}
        <Failure reason={failure} onRetry={tryAgain} />
      </div>
    );
  }

  const current = valueOf(ctx.state, ctx.pending, BACKEND) === "local" ? "local" : "ollama";
  const shown = wanted ? "local" : current;
  const isReady = local.files === "ok" && local.runtime !== null && !local.socket_too_long;
  const isRunning = local.setup.running || starting;
  const choose = (v: "ollama" | "local") => {
    setNote(null);
    setWanted(v === "local" && !isReady);
    if (v === "ollama") ctx.set(BACKEND, null);
    else if (isReady) ctx.set(BACKEND, "local");
  };
  const setUp = async () => {
    setStarting(true);
    setNote(null);
    try {
      const r = await startLocalSetup();
      if (r.kind === "refused") {
        setNote({ title: "The set up did not start", words: r.error, isFailure: true });
        return;
      }
      setsUp.current = true;
      setLocal({ ...local, setup: { ...local.setup, running: true } });
      await refresh();
    } catch (e) {
      setNote({ title: "The set up did not start", words: reasonOf(e), isFailure: true });
    } finally {
      setStarting(false);
    }
  };
  return (
    <div {...frame}>
      <Choice legend={nameOf(BACKEND)!} name={BACKEND} options={PLACES} value={shown} onChange={choose} disabled={ctx.locked || !local.supported || isRunning} />
      {!local.supported && <p className="base-note base-quiet">This computer cannot embed without Ollama: {local.reason}</p>}
      {local.supported && shown === "local" && isReady && (
        <p className="base-note base-quiet">
          EmbeddingGemma-2 runs in a process in the background, which starts with your next prompt. So your prompts need no Ollama.
          {at(ctx.state.effective, BACKEND) !== "local" && " Save to change to it."}
        </p>
      )}
      {local.supported && shown === "local" && !isReady && <NeedsSetUp local={local} isRunning={isRunning} locked={ctx.locked} onSetUp={setUp} />}
      <FieldErrors errors={errorsFor(ctx.errors, BACKEND)} blocking={ctx.blocking} />
      <div role="status">
        {note && <Notice kind={note.isFailure ? "blocked" : undefined} title={note.title} testid="local-setup-note"><p>{note.words}</p></Notice>}
      </div>
    </div>
  );
}
