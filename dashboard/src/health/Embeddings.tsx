import type { InstallState, LocalEmbed } from "../api";
import { Press } from "../Press";
import { WithCode } from "../WithCode";
import { CheckRow } from "./CheckRow";
import { embedState, isTested } from "./checks";
import type { Checks } from "./useChecks";

const WORD = { running: "Not tested yet", failed: "No answer", done: "Answers" };

function MadeBy({ embed }: { embed: InstallState["embed"] }) {
  const model = embed.model ? <>with the model <code>{embed.model}</code></> : "but no model is set";
  if (embed.backend === "local") return <p>rhebok needs them to search by meaning. It makes them on this computer, {model}.</p>;
  const who = embed.backend === "remote" ? "Another server makes them" : "Ollama makes them";
  return <p>rhebok needs them to search by meaning. {who} at {embed.url ? <code>{embed.url}</code> : "an address that is not set"}, {model}.</p>;
}

function LastTest({ embed }: { embed: Checks["embed"] }) {
  if (embed.isTesting) return <>Testing. The first test can take some seconds.</>;
  if (embed.result?.ok) return <>The last test took {embed.result.latency_ms} ms, and the model answered with {embed.result.dimensions} dimensions.</>;
  if (embed.result || embed.failure) return <>The last test failed: <WithCode>{embed.failure ?? embed.result?.error ?? "no answer"}</WithCode></>;
  return null;
}

function EmbedProcess({ local }: { local: LocalEmbed }) {
  const lacksRuntime = local.server === null && local.runtime === null && !local.process.includes(local.runtime_install);
  return (
    <p className="base-note base-quiet" data-testid="embed-process">
      Embed process: {local.process}.
      {lacksRuntime && <> ONNX Runtime is missing too: <code>{local.runtime_install}</code></>}
    </p>
  );
}

export function Embeddings({ checks, install, onOpenSetting }: { checks: Checks; install: InstallState; onOpenSetting: (key: string) => void }) {
  const { embed, local, testEmbed } = checks;
  const is = embedState(checks);
  const isLocal = install.embed.backend === "local";
  const isOnlyTheProcess = is === "failed" && embed.result?.ok;
  const word = embed.isTesting && !isTested(checks) ? "Testing" : isOnlyTheProcess ? "Needs repair" : WORD[is];
  return (
    <CheckRow
      is={is}
      word={word}
      name="Embeddings"
      data-testid="embed-line"
      repair={
        <div className="health-ways" data-returns="test-embeddings">
          <Press isOff={embed.isTesting} onPress={testEmbed}>Test again<span className="unseen"> if the embeddings answer</span></Press>
          {is === "failed" && <Press look="text" onPress={() => onOpenSetting("embed.model")}>Change it in Settings</Press>}
        </div>
      }
    >
      <MadeBy embed={install.embed} />
      <p className="base-note base-quiet" role="status"><LastTest embed={embed} /></p>
      {isLocal && local && <EmbedProcess local={local} />}
    </CheckRow>
  );
}
