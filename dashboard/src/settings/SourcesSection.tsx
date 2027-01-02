import type { IndexRunner } from "../indexRun";
import { Press } from "../Press";
import { IndexStatus } from "../RunStatus";
import { Group, NumberField, SwitchField, type Ctx } from "./fields";
import { isAboutSource, ListField, sourceProblem } from "./ListField";

export function SourcesSection({ ctx, runner }: { ctx: Ctx; runner: IndexRunner }) {
  return (
    <>
      <Group title="What rhebok reads">
        <ListField
          ctx={ctx}
          path="sources"
          hint="rhebok reads a folder with everything in it. A single file works too. A change counts from the next index run on."
          empty="There is no folder in the list yet."
          addName="Add a folder or a file"
          addLabel="Add folder"
          placeholder="~/notes or /path/to/notes"
          validate={sourceProblem(ctx.state, ctx.pending)}
          isMissing={(source) => ctx.errors.some((e) => isAboutSource(e, source))}
        />
        <ListField
          ctx={ctx}
          path="ignore"
          hint="This holds for notes and for sessions. A name skips every file or folder with that name. A path skips it and everything under it. A pattern such as *.tmp skips every path that fits it."
          empty="rhebok skips nothing."
          addName="Add a name, a path or a pattern to skip"
          addLabel="Add entry"
          placeholder="_templates, ~/notes/drafts or *.tmp"
        />
      </Group>
      <Group title="Agent sessions">
        <SwitchField ctx={ctx} path="index_transcripts"
          hint={<>Claude Code keeps its sessions in <code>~/.claude/projects</code>. When this is off, rhebok reads no sessions of any agent, those of Codex included.</>} />
        <SwitchField ctx={ctx} path="index_codex_sessions"
          hint={<>Codex keeps them in <code>$CODEX_HOME/sessions</code>, which is <code>~/.codex/sessions</code> as a rule. This counts only while rhebok reads the sessions of your agents.</>} />
        <NumberField ctx={ctx} path="index_transcripts_max_age_days" optional hint="Leave it empty to read sessions of any age." />
      </Group>
      <Group
        title="Index"
        aside={<Press isOff={runner.isBusy} onPress={() => runner.start(false)}>{runner.isBusy ? "Indexing…" : "Index now"}</Press>}
      >
        <p>
          rhebok reads what is new or changed, with the saved settings. It runs <code>rhebok index</code> in the background.
          {Object.keys(ctx.pending).length > 0 && " Your unsaved changes do not count yet, so save them first."}
        </p>
        <IndexStatus runner={runner} />
      </Group>
    </>
  );
}
