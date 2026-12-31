import { FieldErrors, Group, NumberField, NumberInput, SwitchField, type Ctx } from "./fields";
import { at, fieldId, valueOf, type Pending } from "./model";
import { SURFACES, WEIGHTS } from "./names";
import { RawToml } from "./RawToml";

type WeightKey = keyof typeof WEIGHTS;

type Cell = { ctx: Ctx; path: string; label: string; inUse?: number; global?: unknown };

function stateOf({ ctx, path, inUse, global }: Cell): string {
  if (path in ctx.pending) return "Changed";
  if (inUse === undefined || valueOf(ctx.state, ctx.pending, path) != null) return "";
  return inUse === global ? "As every search" : "A default of its own";
}

function WeightCell(cell: Cell) {
  const { ctx, path, label, inUse } = cell;
  const isOptional = inUse !== undefined;
  return (
    <td>
      <div id={fieldId(path)} className="settings-weight" data-path={path} tabIndex={-1}>
        <NumberInput ctx={ctx} path={path} optional={isOptional} placeholder={isOptional ? String(inUse) : undefined} label={label} />
        <span className="base-quiet" id={`${fieldId(path)}-hint`}>{stateOf(cell)}</span>
        <FieldErrors id={`${fieldId(path)}-errors`} errors={ctx.errors.filter((e) => e.path === path)} blocking={ctx.blocking} />
      </div>
    </td>
  );
}

function WeightRow({ ctx, name }: { ctx: Ctx; name: WeightKey }) {
  const global = at(ctx.state.effective, `weights.${name}`);
  const used = ctx.state.surface_weights;
  const words = WEIGHTS[name];
  return (
    <tr>
      <th scope="row">{words}<br /><code>{name}</code></th>
      <td className="base-number">{String(at(ctx.state.defaults, `weights.${name}`))}</td>
      <WeightCell ctx={ctx} path={`weights.${name}`} label={`${words}, every search`} />
      <WeightCell ctx={ctx} path={`hook.weights.${name}`} label={`${words}, ${SURFACES.hook}`} inUse={used.hook[name]} global={global} />
      <WeightCell ctx={ctx} path={`mcp.weights.${name}`} label={`${words}, ${SURFACES.mcp}`} inUse={used.mcp[name]} global={global} />
    </tr>
  );
}

function Weights({ ctx }: { ctx: Ctx }) {
  return (
    <Group title="What counts for more">
      <p>
        rhebok multiplies the relevance of what it finds by a weight: 1 changes nothing, and 0.5 makes it half. “Links to a note” is different: there 0 is off,
        and more than 0 lifts the notes to which many others link.
      </p>
      <p>
        An empty field takes the number that stands in it in grey. One default differs: sessions count for more in the searches by your agent, as long as they stand
        at {String(ctx.state.defaults.weights.transcript)} for every search. Any other number there counts for both.
      </p>
      <div className="base-scroll">
        <table className="base-table settings-weights">
          <thead>
            <tr>
              <th scope="col">Kind</th>
              <th scope="col" className="base-number">Default</th>
              <th scope="col">Every search<br /><code>weights</code></th>
              <th scope="col">{SURFACES.hook}<br /><code>hook.weights</code></th>
              <th scope="col">{SURFACES.mcp}<br /><code>mcp.weights</code></th>
            </tr>
          </thead>
          <tbody>
            {(Object.keys(WEIGHTS) as WeightKey[]).map((name) => <WeightRow key={name} ctx={ctx} name={name} />)}
          </tbody>
        </table>
      </div>
    </Group>
  );
}

export function AdvancedSection({ ctx, onRaw }: { ctx: Ctx; onRaw: (next: Pending) => void }) {
  return (
    <>
      <Weights ctx={ctx} />
      <Group title="Sessions that nobody uses">
        <SwitchField ctx={ctx} path="weights.decay.enabled" hint="A session that no search found for a long time then counts for less." />
        <div className="settings-row">
          <NumberField ctx={ctx} path="weights.decay.grace_days" hint="In this time it loses nothing." />
          <NumberField ctx={ctx} path="weights.decay.half_life_days" hint="After this time it counts for half." />
          <NumberField ctx={ctx} path="weights.decay.floor" hint="From 0 to 1. It never counts for less than this." />
        </div>
      </Group>
      <RawToml ctx={ctx} onApply={onRaw} />
    </>
  );
}
