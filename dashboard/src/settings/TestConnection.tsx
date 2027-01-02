import { useState } from "react";
import { reasonOf, testEmbedding, type EmbedTest } from "../api";
import { Notice } from "../Notice";
import { Press } from "../Press";
import { type Ctx } from "./fields";
import { at } from "./model";

const THROUGH = { remote: "the remote endpoint", local: "the embed process on this computer", ollama: "Ollama" };

const RESULT = "embed-test-result";

function Result({ result, expected }: { result: EmbedTest; expected: unknown }) {
  if (!result.ok) {
    return <Notice kind="blocked" testid={RESULT} title="The connection does not work"><p>rhebok asked {result.url ?? THROUGH[result.backend]}, and got this: {result.error ?? "no reason"}</p></Notice>;
  }
  const isOther = typeof expected === "number" && result.dimensions !== null && result.dimensions !== expected;
  return (
    <Notice kind={isOther ? "review" : undefined} testid={RESULT} title={`Connected to ${THROUGH[result.backend]} in ${result.latency_ms} ms`}>
      <p>It gives {result.dimensions} dimensions{result.model && <>, with the model <code>{result.model}</code></>}.</p>
      {isOther && <p>The index expects {expected} dimensions, so this model needs a full re-index.</p>}
    </Notice>
  );
}

export function TestConnection({ ctx }: { ctx: Ctx }) {
  const [result, setResult] = useState<EmbedTest | null>(null);
  const [testing, setTesting] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const isUnsaved = Object.keys(ctx.pending).some((k) => k.startsWith("embed."));
  const run = () => {
    setTesting(true);
    setFailure(null);
    setResult(null);
    testEmbedding()
      .then(setResult)
      .catch((e) => setFailure(reasonOf(e)))
      .finally(() => setTesting(false));
  };
  return (
    <div className="settings-test">
      <div className="acts">
        <Press isOff={testing} onPress={run}>{testing ? "Testing…" : "Test connection"}</Press>
        <span className="base-note base-quiet">This embeds one sentence with the saved settings.{isUnsaved && " Save first to test your changes."}</span>
      </div>
      <div role="status">
        {result && <Result result={result} expected={at(ctx.state.effective, "embed.dimensions")} />}
        {failure && <Notice kind="blocked" title="The test did not run"><p>{failure}</p></Notice>}
      </div>
    </div>
  );
}
