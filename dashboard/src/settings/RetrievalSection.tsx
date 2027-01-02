import type { BenchTier } from "../api";
import { GroupedField, Group, NamedField, NumberField, NumberInput, SelectField, type Ctx } from "./fields";
import { SURFACE_DEFAULT_TIER, TIERS, valueOf } from "./model";
import { SURFACES } from "./names";

type Surface = keyof typeof SURFACES;

const WHAT = {
  hook: <>What rhebok adds to your prompts by itself, before your agent reads them.</>,
  mcp: <>What your agent gets when it asks rhebok itself, with the search tool <code>rhebok_search_knowledge</code>.</>,
};

const MOST = {
  hook: "The most text that rhebok adds to one prompt. One token is about four characters.",
  mcp: "The most text that one search gives back. One token is about four characters.",
};

const REACH = [
  "looks at 5 passages",
  "looks at 20 passages",
  "looks at 30 passages, and at notes that they link to",
  "looks at 40 passages, and at notes that they link to",
  "looks at 80 passages, and follows links two steps far",
];

const MEASURED = <>A higher quality finds more and takes longer. The numbers come from your last <code>rhebok bench</code>: how often the right note is among the first five, and how long a search takes as a rule.</>;
const NOT_MEASURED = <>A higher quality finds more and takes longer. Run <code>rhebok bench</code> to see here how much more, and how long.</>;

function Measured({ tier, bench }: { tier: string; bench: BenchTier[] | null }) {
  const found = bench?.find((b) => b.tier === tier);
  if (!found) return null;
  return <span className="base-tabular">finds {Math.round(found.recall_at_5 * 100)} of 100, {Math.round(found.p50_ms)} ms</span>;
}

function QualityField({ ctx, surface, bench }: { ctx: Ctx; surface: Surface; bench: BenchTier[] | null }) {
  const path = `${surface}.quality`;
  const raw = valueOf(ctx.state, ctx.pending, path);
  const chosen = typeof raw === "number" ? raw : SURFACE_DEFAULT_TIER[surface];
  return (
    <GroupedField ctx={ctx} path={path} role="radiogroup" defaultWords={TIERS[SURFACE_DEFAULT_TIER[surface]]} hint={bench ? MEASURED : NOT_MEASURED}>
      {TIERS.map((tier, i) => (
        <label key={tier} className="check settings-tier">
          <input type="radio" name={path} value={i} checked={i === chosen} onChange={() => ctx.set(path, i)} disabled={ctx.locked} />
          <span className="settings-tier-words">
            <span>{tier}</span>
            <span className="base-note base-quiet">{REACH[i]}</span>
            <span className="base-note base-quiet"><Measured tier={tier} bench={bench} /></span>
          </span>
        </label>
      ))}
    </GroupedField>
  );
}

function ThresholdField({ ctx, surface }: { ctx: Ctx; surface: Surface }) {
  const path = `${surface}.threshold`;
  const threshold = valueOf(ctx.state, ctx.pending, path);
  return (
    <NamedField ctx={ctx} path={path} hint="From 0 to 1. rhebok leaves out what is less relevant than this. A lower number finds more, and lets in more that does not fit.">
      <div className="settings-slide">
        <NumberInput ctx={ctx} path={path} />
        <input
          type="range"
          min={0}
          max={1}
          step={0.01}
          value={typeof threshold === "number" ? threshold : 0}
          onChange={(e) => ctx.set(path, Number(e.target.value))}
          disabled={ctx.locked}
          aria-label="Lowest relevance, as a slider"
        />
      </div>
    </NamedField>
  );
}

function SurfaceGroup({ ctx, surface, bench }: { ctx: Ctx; surface: Surface; bench: BenchTier[] | null }) {
  return (
    <Group title={SURFACES[surface]}>
      <p>{WHAT[surface]}</p>
      <QualityField ctx={ctx} surface={surface} bench={bench} />
      <ThresholdField ctx={ctx} surface={surface} />
      <NumberField ctx={ctx} path={`${surface}.max_tokens`} hint={MOST[surface]} />
    </Group>
  );
}

export function RetrievalSection({ ctx, bench }: { ctx: Ctx; bench: BenchTier[] | null }) {
  return (
    <>
      <SurfaceGroup ctx={ctx} surface="hook" bench={bench} />
      <SurfaceGroup ctx={ctx} surface="mcp" bench={bench} />
      <Group title="Time limits">
        <p>
          How long a search may take at each quality, in milliseconds. When the time is up, rhebok leaves out the steps that are left. 0 means no limit.
          The prompt hook still stops after the five seconds that Claude Code gives it.
        </p>
        <div className="settings-row">
          {TIERS.map((tier) => <NumberField key={tier} ctx={ctx} path={`budget_ms.${tier}`} />)}
        </div>
      </Group>
      <Group title="Claude Code">
        <SelectField ctx={ctx} path="prehook.injector"
          options={{ mod: "The rhebok mod", command: "The command hook", off: "Nobody" }}
          hint={<>The mod <code>rhebok-prehook</code> is part of the plugin, and it is the faster one. The command hook is the classic one, <code>UserPromptSubmit</code>. With nobody, your prompts get no notes.</>} />
        <SelectField ctx={ctx} path="prehook.status"
          options={{ counts: "4 hits · 181 ms", glyph: "● 4 · 181 ms", words: "added 4 notes" }}
          hint="How the mod says in Claude Code what it added." />
      </Group>
    </>
  );
}
