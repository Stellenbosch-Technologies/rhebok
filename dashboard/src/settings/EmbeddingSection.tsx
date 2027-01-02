import { useEffect, useRef, useState, type RefObject } from "react";
import type { FieldError } from "../api";
import { Notice } from "../Notice";
import { Press } from "../Press";
import { Choice, Group, NumberField, SelectField, SwitchField, TextField, type Ctx } from "./fields";
import { useIsHere, useNextFocus } from "./focus";
import { LocalEmbedding } from "./LocalEmbedding";
import { needsReindex, valueOf } from "./model";
import { sentence } from "./names";
import { overrideFor, RemoteEndpoint, type ChangeEndpoint } from "./RemoteEndpoint";
import { TestConnection } from "./TestConnection";

type Mode = "ollama" | "remote";

const MODES = { ollama: "On this computer", remote: "At a remote endpoint" };

const PREFIXES = { qwen3: "Those of Qwen3 (qwen3)", nomic: "Those of Nomic (nomic)", e5: "Those of E5 (e5)", gemma: "Those of Gemma (gemma)", plain: "None (plain)" };

const secondsOrText = (raw: string) => (/^-?\d+$/.test(raw.trim()) ? Number(raw.trim()) : raw.trim());

function ModelChoice({ ctx }: { ctx: Ctx }) {
  const choices = ctx.state.embed_models ?? [];
  const model = valueOf(ctx.state, ctx.pending, "embed.model");
  const current = choices.find((c) => c.model === model);
  const choose = (id: string) => {
    const c = choices.find((x) => x.id === id);
    if (!c) return;
    ctx.set("embed.model", c.model);
    ctx.set("embed.dimensions", c.dimensions);
    ctx.set("embed.prefix_scheme", null);
    ctx.set("hook.threshold", c.hook_threshold);
    ctx.set("mcp.threshold", c.mcp_threshold);
  };
  return (
    <div className="settings-field" data-testid="embed-choice">
      <label className="field-name" htmlFor="settings-model">Choose a model</label>
      <select id="settings-model" name="embed.choice" className="base-field settings-text" value={current?.id ?? ""} onChange={(e) => choose(e.target.value)} disabled={ctx.locked} aria-describedby="settings-model-words">
        {!current && <option value="">Another one: {String(model ?? "")}</option>}
        {choices.map((c) => <option key={c.id} value={c.id}>{c.label}, {c.size}</option>)}
      </select>
      <div className="base-note base-quiet" id="settings-model-words">
        {current && <p>{sentence(current.summary)}.{current.min_ollama && <> <code>rhebok install</code> checks the version before it gets the model.</>}</p>}
        {current && <p>A choice here also sets the dimensions and the lowest relevance, {current.hook_threshold} for the prompt hook and {current.mcp_threshold} for searches by your agent, because each model scores in its own way.</p>}
        {!current && <p>rhebok has no values of its own for this model. Set its dimensions, its prefixes and the lowest relevance yourself.</p>}
      </div>
    </div>
  );
}

function BackToOllama({ isBusy, isFixed, onSwitch }: { isBusy: boolean; isFixed: boolean; onSwitch: () => void }) {
  return (
    <div>
      <p>rhebok uses a remote endpoint now. To change back, it takes the address out of the env file. The model and the token stay there.</p>
      <div className="acts settings-next">
        <Press isOff={isBusy} disabled={isFixed} onPress={onSwitch}>Use this computer</Press>
      </div>
    </div>
  );
}

type Props = { ctx: Ctx; setsUp: RefObject<boolean>; onEndpoint: ChangeEndpoint; onLost: (problems: FieldError[]) => void; onLocalSetUp: () => void };

export function EmbeddingSection({ ctx, setsUp, onEndpoint, onLost, onLocalSetUp }: Props) {
  const { state } = ctx;
  const backend = state.endpoint.backend;
  const [mode, setMode] = useState<Mode>(backend);
  const [switching, setSwitching] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const place = useRef<HTMLDivElement>(null);
  const focusNext = useNextFocus();
  const isHere = useIsHere();
  const changeEndpoint: ChangeEndpoint = async (change) => {
    const problems = await onEndpoint(change);
    if (problems && !isHere.current) onLost(problems);
    return problems;
  };
  useEffect(() => setMode(backend), [backend]);
  const isRemote = mode === "remote";
  const switchBack = async () => {
    setSwitching(true);
    const problems = await changeEndpoint({ url: null });
    setSwitching(false);
    setRefusal(problems?.map((e) => e.message).join(" ") ?? null);
    focusNext(() => place.current?.querySelector<HTMLElement>("input:checked"));
  };
  return (
    <>
      <Group title="Where the embedding runs">
        <p>An embedding turns a text into numbers, so that rhebok can find it by what it means.</p>
        <div ref={place}>
          <Choice legend="Place" name="embed.place" options={MODES} value={mode} onChange={setMode} disabled={ctx.locked} />
        </div>
        <div role="alert">
          {state.endpoint.error && <Notice kind="blocked" title="The env file has a problem"><p>{state.endpoint.error}</p></Notice>}
          {refusal && <Notice kind="blocked" title="rhebok still uses the remote endpoint"><p>{refusal}</p></Notice>}
        </div>
        {!isRemote && backend === "remote" && <BackToOllama isBusy={ctx.locked || switching} isFixed={overrideFor(state, "endpoint.url") !== null} onSwitch={switchBack} />}
        {isRemote && <RemoteEndpoint state={state} locked={ctx.locked} onChange={changeEndpoint} />}
        {!isRemote && backend === "ollama" && <LocalEmbedding ctx={ctx} setsUp={setsUp} onSetUp={onLocalSetUp} />}
        <TestConnection ctx={ctx} />
      </Group>
      <Group title="Model">
        <div role="alert">
          {needsReindex(state, ctx.pending) && (
            <Notice kind="review" testid="reindex-warning" title="This change needs a full re-index">
              <p>rhebok cannot read the index with another model, with other dimensions or with other prefixes. Every note must be embedded again. You can start that here after you save, or with <code>rhebok index --reindex</code>.</p>
            </Notice>
          )}
        </div>
        {!isRemote && <ModelChoice ctx={ctx} />}
        <TextField ctx={ctx} path="embed.model" hint={isRemote ? "rhebok writes this name in the index. The name that the endpoint has for the model is set above." : "The name that Ollama has for it."} />
        <div className="settings-row">
          <NumberField ctx={ctx} path="embed.dimensions" hint="How many numbers rhebok keeps for each passage." />
          <SelectField ctx={ctx} path="embed.prefix_scheme" options={PREFIXES} optional="Those that fit the model" hint="The words that a model expects before a text. Other prefixes need a full re-index." />
        </div>
        {!isRemote && <TextField ctx={ctx} path="embed.ollama_url" hint="Where Ollama answers." />}
      </Group>
      <Group title="Speed and memory">
        <div className="settings-row">
          {!isRemote && <TextField ctx={ctx} path="embed.keep_alive" toValue={secondsOrText} hint="Seconds, or a time such as 30m. A shorter time frees memory sooner." />}
          <NumberField ctx={ctx} path="embed.concurrency" hint="While rhebok indexes." />
          <NumberField ctx={ctx} path="embed.batch" hint="While rhebok indexes." />
          <NumberField ctx={ctx} path="embed.chunk_tokens" hint="One token is about four characters. A change needs a full re-index." />
        </div>
      </Group>
      <Group title="Context and summaries">
        <p>A chat model can add a few words to a passage before it is embedded. The passage is then easier to find, and an index run takes longer.</p>
        <SwitchField ctx={ctx} path="embed.contextual" hint="The model writes for each passage where it belongs." />
        <SwitchField ctx={ctx} path="embed.summarize_long_documents" hint="The model writes one summary of a long file, and rhebok puts it before each passage of that file. Sessions and memories get none." />
        <NumberField ctx={ctx} path="embed.long_document_chunks" hint="A file with more passages than this is a long file. The next index run takes over a change, without a full re-index." />
        <TextField ctx={ctx} path="embed.enrich_model" hint="The model in Ollama that writes both." />
      </Group>
    </>
  );
}
