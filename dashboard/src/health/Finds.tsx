import { useState } from "react";
import type { BenchTier, Stats } from "../api";
import { Command, count, Part, written } from "../components";
import { ago } from "../dates";
import { gate, TIERS } from "../search/answer";
import { Press } from "../Press";

const QUESTIONS = 100;

const outOfHundred = (share: number): number => Math.round(share * QUESTIONS);

const milliseconds = (ms: number): string => `${written(ms)} ms`;

function comparedWith(prompts: BenchTier, tier: BenchTier): string {
  const more = Math.round((tier.recall_at_5 - prompts.recall_at_5) * QUESTIONS);
  const slower = tier.p50_ms - prompts.p50_ms;
  const finds = more === 0 ? "finds the right note as often" : `finds the right note for ${Math.abs(more)} ${more > 0 ? "more" : "fewer"} of every ${QUESTIONS} questions`;
  const takes = slower === 0 ? "takes as long" : `takes ${milliseconds(Math.abs(slower))} ${slower > 0 ? "longer" : "less"}`;
  return `Compared with “${prompts.tier}”, the quality for your prompts, it ${finds}, and a usual search ${takes}.`;
}

function ChosenQuality({ tier, all, prompts, tool, onOpenSetting }: { tier: BenchTier; all: BenchTier[]; prompts: string | null; tool: string | null; onOpenSetting: (key: string) => void }) {
  const base = all.find((t) => t.tier === prompts);
  return (
    <div className="health-chosen" data-testid="tier-detail" data-group>
      <h3 className="field-name">The quality “{tier.tier}”</h3>
      <p role="status">
        For {outOfHundred(tier.recall_at_5)} of every {QUESTIONS} test questions that have an answer, the right note was among the first five.
        Half of the searches took at most {milliseconds(tier.p50_ms)}, and 95% took at most {milliseconds(tier.p95_ms)}.
        {base && base.tier !== tier.tier && ` ${comparedWith(base, tier)}`}
      </p>
      {(tier.tier !== prompts || tier.tier !== tool) && (
        <div className="acts">
          {tier.tier !== prompts && <Press onPress={() => onOpenSetting("hook.quality")}>Change the quality for your prompts</Press>}
          {tier.tier !== tool && <Press onPress={() => onOpenSetting("mcp.quality")}>Change the quality for the search tool</Press>}
        </div>
      )}
    </div>
  );
}

function Qualities({ bench, chosen, prompts, tool, onChoose }: { bench: BenchTier[]; chosen: BenchTier; prompts: string | null; tool: string | null; onChoose: (tier: string) => void }) {
  const usedFor = (tier: string) => (tier === prompts ? `for your prompts${tier === tool ? " and the search tool" : ""}` : tier === tool ? "for the search tool" : "");
  return (
    <div className="base-scroll">
      <table className="base-table health-qualities">
        <thead>
          <tr>
            <th scope="col">Quality</th>
            <th scope="col" className="base-number">Right note in the first five</th>
            <th scope="col" className="base-number">Half of the searches</th>
            <th scope="col" className="base-number">95% of the searches</th>
          </tr>
        </thead>
        <tbody>
          {bench.map((t) => (
            <tr key={t.tier} data-tier={t.tier} data-selected={t.tier === chosen.tier} className="health-quality" onClick={() => onChoose(t.tier)}>
              <td>
                <button type="button" className="text-button" aria-pressed={t.tier === chosen.tier}><span className="unseen">Show the quality </span>{t.tier}</button>{" "}
                <span>{usedFor(t.tier)}</span>
              </td>
              <td className="base-number">{outOfHundred(t.recall_at_5)}%</td>
              <td className="base-number">{milliseconds(t.p50_ms)}</td>
              <td className="base-number">{milliseconds(t.p95_ms)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function OlderIndex({ then, now }: { then: number; now: number }) {
  return (
    <div className="health-older" data-testid="bench-stale">
      <p>What is indexed has changed since then: {count(then, "note or past session", "notes and past sessions")} then, {written(now)} now. So these numbers can be different today.</p>
      <Command name="the command that measures again">rhebok bench</Command>
    </div>
  );
}

function LeastRelevance({ quality, least, onChange }: { quality: string; least: number; onChange: () => void }) {
  return (
    <div className="health-least">
      <p>Before each prompt rhebok searches with the quality “{quality}”. It adds only notes with a relevance of {gate(least)} or more.</p>
      <Press look="text" onPress={onChange}>Change the relevance that a note needs</Press>
    </div>
  );
}

export function Finds({ stats, onOpenSetting }: { stats: Stats; onOpenSetting: (key: string) => void }) {
  const bench = stats.bench ?? [];
  const prompts = stats.tiers ? TIERS[stats.tiers.hook] ?? null : null;
  const tool = stats.tiers ? TIERS[stats.tiers.mcp] ?? null : null;
  const [picked, setPicked] = useState<string | null>(null);
  const chosen = bench.find((t) => t.tier === (picked ?? prompts)) ?? bench[0];
  const measured = stats.bench_provenance;
  const then = measured?.documents;
  return (
    <Part title="How well it finds" testid="retrieval-panel">
      {!chosen && (
        <div className="health-older">
          <p>Nothing is measured yet. This command measures, for each quality, how often rhebok finds the right note and how long a search takes.</p>
          <Command name="the command that measures">rhebok bench</Command>
        </div>
      )}
      {chosen && <p className="base-note base-quiet">Measured {ago(stats.bench_at)}{measured && ` with ${count(measured.cases, "test question")}`}. Choose a quality to compare it.</p>}
      {chosen && then != null && then !== stats.documents && <OlderIndex then={then} now={stats.documents} />}
      {chosen && <Qualities bench={bench} chosen={chosen} prompts={prompts} tool={tool} onChoose={setPicked} />}
      {chosen && <ChosenQuality tier={chosen} all={bench} prompts={prompts} tool={tool} onOpenSetting={onOpenSetting} />}
      {prompts && stats.hook_threshold != null && <LeastRelevance quality={prompts} least={stats.hook_threshold} onChange={() => onOpenSetting("hook.threshold")} />}
    </Part>
  );
}
