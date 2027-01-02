import { Group, NumberField, SwitchField, TextField, type Ctx } from "./fields";

export function MemorySection({ ctx }: { ctx: Ctx }) {
  return (
    <>
      <Group title="Memories">
        <SwitchField ctx={ctx} path="memory.enabled" hint="When this is off, your agents get no lessons, facts or past sessions, and save none." />
        <div className="settings-row">
          <NumberField ctx={ctx} path="memory.lessons_max_tokens" hint="The most text that an agent gets when a session starts." />
          <NumberField ctx={ctx} path="memory.min_confidence" hint="From 0 to 100. A memory of an agent with less than this is not saved, and not used." />
          <NumberField ctx={ctx} path="memory.duplicate_similarity" hint="From 0 to 1. A new lesson or fact that is as near as this to an old one takes its place. A past session that is as near is not saved." />
          <NumberField ctx={ctx} path="memory.max_memories" hint="Above this number, the oldest past sessions go." />
          <NumberField ctx={ctx} path="memory.episode_half_life_days" hint="A past session counts for less as it gets older. A short half-life makes that go fast." />
          <NumberField ctx={ctx} path="memory.episode_decay_floor" hint="From 0 to 1. However old it is, it never counts for less than this." />
        </div>
      </Group>
      <Group title="Past sessions">
        <SwitchField ctx={ctx} path="memory.distill_episodes" hint="A chat model reads each finished session and saves what was done in it as a memory. This works only while “Read the sessions of your agents” is on, under Sources." />
        <div className="settings-row">
          <NumberField ctx={ctx} path="memory.distill_after_hours" hint="A session is finished when nothing was added to it for this long." />
          <NumberField ctx={ctx} path="memory.distill_idle_secs" hint="rhebok does not start on a session while you are at work." />
        </div>
        <TextField ctx={ctx} path="memory.distill_model" hint="The model in Ollama that writes the memory." />
      </Group>
    </>
  );
}
