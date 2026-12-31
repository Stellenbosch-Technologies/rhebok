import { useState, type ReactNode } from "react";
import type { Explain, HitSummary, RareBoost } from "../api";
import { Divider } from "../components";
import { DocumentFacts } from "../DocumentFacts";
import { boostOf, gate as gateOf, goesOn, origin, part, passage, preview, relevance, sentHits, stageHits, whyEmpty } from "./answer";
import { Folded } from "./Folded";

// `relevance` is captured at three genuinely different points in the
// pipeline, and a card must say which one it is looking at:
//
//   "real"       — the fused/injected columns. `weight_trace_and_gate`
//                  multiplies in the ranking weight and records the trace
//                  BEFORE applying the gate (retrieval/infrastructure/retriever/mod.rs), so this
//                  is the actual number `min_relevance` was compared
//                  against — the one real gate decision.
//   "pre-weight" — the vector column. Its `relevance` is a real cosine, but
//                  captured before `weight_and_order` multiplies in the
//                  ranking weight, so comparing it to the threshold is only
//                  a preview of the real decision above.
//   "unmeasured" — the bm25 and graph columns. Both stages set
//                  `relevance: 0.0` at capture time (shared/domain/hit.rs
//                  for bm25, src/shared/infrastructure/store/query.rs for graph expansion) because
//                  neither retriever measures cosine similarity — "never
//                  measured", not "dissimilar". The post-fusion measure
//                  stage backfills a real cosine later, but that happens
//                  AFTER these `HitSummary` snapshots are already taken, so
//                  the trace can never see it. Rendering a gate verdict off
//                  a 0.0 that means "not measured yet" is exactly the
//                  score/relevance conflation CLAUDE.md calls out as this
//                  project's whole defect class — so these columns get no
//                  above/below claim at all, regardless of what the number
//                  in a given hit happens to be today.
//
// This is a required prop with no default on purpose: the previous version
// used an optional boolean (`preWeight`) that defaulted to `false`, so a
// call site that forgot to pass it silently rendered the unqualified "real"
// verdict — the most dangerous of the three to get by accident.
type Gate = "real" | "pre-weight" | "unmeasured";

const FOUND_BY: { stage: string; title: string; how: string; gate: Gate }[] = [
  { stage: "vector", title: "By meaning", how: "vector search", gate: "pre-weight" },
  { stage: "bm25", title: "By word", how: "BM25", gate: "unmeasured" },
  { stage: "graph", title: "By link", how: "the graph", gate: "unmeasured" },
];

const CAP = 6;

function Measure({ hit, stage, gate, threshold }: { hit: HitSummary; stage: string; gate: Gate; threshold: number }) {
  if (gate === "unmeasured") {
    return <p className="stage-measure">{stage === "bm25" ? `Raw score ${hit.score.toFixed(2)}` : "Linked, so no score of its own"}</p>;
  }
  return (
    <p className="stage-measure">
      <span className="stage-bar"><span style={{ width: `${Math.min(100, Math.max(0, hit.relevance * 100))}%` }} /></span>
      <span data-relevance>{relevance(hit, threshold)}</span>
    </p>
  );
}

// Ranking weights multiply `relevance` in `weight_and_order`,
// which runs AFTER the per-stage (vector/bm25/graph) hit lists
// are captured but BEFORE the fused/injected lists are. So the
// same chunk_id legitimately carries a different `relevance` in
// a plain-stage column than in the fused column — comparing
// either one to `threshold` is arithmetically correct, but only
// the fused/injected comparison is the actual gate the hook
// applies. The "pre-weight" gate labels the other one as the
// hypothetical it is, so the two never read as the same claim.
function verdict(hit: HitSummary, gate: Gate, threshold: number): string {
  if (gate === "unmeasured") return "Its relevance is not measured at this stage.";
  const side = hit.relevance >= threshold ? `It reaches ${gateOf(threshold)}` : `It is under ${gateOf(threshold)}`;
  return gate === "pre-weight" ? `${side}, before its source is weighted.` : `${side}.`;
}

function BoostNote({ boost }: { boost: RareBoost }) {
  return (
    <p data-testid="boost-note">
      Lifted by rare words: raw {boost.unboosted.toFixed(3)} → {boost.boosted.toFixed(3)}, before source weighting. It holds {Math.round(boost.share * 100)}% of the weight of the rare words.
    </p>
  );
}

function Card({ ex, hit, stage, gate, mark }: { ex: Explain; hit: HitSummary; stage: string; gate: Gate; mark?: string }) {
  const [open, setOpen] = useState(false);
  const boost = gate === "real" ? boostOf(ex, hit) : undefined;
  return (
    <li className="stage-card" data-hit={hit.chunk_id}>
      <button type="button" className="stage-name" aria-expanded={open} onClick={() => setOpen(!open)}><span dir="auto">{hit.title}</span></button>
      <p className="stage-part" dir="auto">{part(hit) || preview(hit)}</p>
      <Measure hit={hit} stage={stage} gate={gate} threshold={ex.threshold} />
      {hit.memory_kind && <p>{origin(hit)}</p>}
      {mark && <p className="stage-sent">{mark}</p>}
      {boost && <BoostNote boost={boost} />}
      {open && (
        <div className="stage-open">
          <p>{verdict(hit, gate, ex.threshold)}</p>
          <p className="hit-text" dir="auto">{passage(hit) || "This passage has no text."}</p>
          {goesOn(hit) && <p className="base-quiet">{goesOn(hit)}</p>}
          <p className="base-code">{hit.chunk_id}</p>
          {!hit.memory_kind && <DocumentFacts id={hit.doc_id} />}
        </div>
      )}
    </li>
  );
}

function Column({ stage, title, how, count, children }: { stage: string; title: string; how: string; count: number; children: ReactNode }) {
  return (
    <section className="stage" data-testid={`${stage}-column`}>
      <h2>{title} <span className="base-number" data-count>{count}</span></h2>
      <p className="base-note base-quiet">{how}</p>
      {children}
    </section>
  );
}

function Cards({ hits, none, children }: { hits: HitSummary[]; none?: string; children: (hit: HitSummary) => ReactNode }) {
  if (hits.length === 0) return none ? <p className="stage-none">{none}</p> : null;
  return <Folded items={hits} first={CAP}>{children}</Folded>;
}

const WHEN_SENT = { title: "Sent", how: "injected into the prompt", none: "Nothing was sent." };
const WHEN_NOT_SENT = { title: "Chosen", how: "what a prompt would get", none: "Nothing was chosen." };

export function Stages({ ex, tier, isSent }: { ex: Explain; tier?: number; isSent: boolean }) {
  // Three states exist, and a card's appearance has to distinguish all three
  // or this tab is lying about the pipeline:
  //   1. cleared the gate — in the "fused" stage above the dashed line;
  //   2. survived MMR — also in `ex.fused` (the post-gate, post-MMR list);
  //   3. fit the token budget — also in `ex.injected`, which is what the hook
  //      REALLY puts in the prompt (see `Retriever::search_explained`).
  // The fused column shows the whole pre-gate pool, so its badge and its cards
  // can never disagree; the word "Sent" on a card there means "this one was
  // injected" ("Chosen" when no agent gets it), so an above-gate card without it was dropped by MMR or by the
  // budget. The injected column then shows all of `ex.fused` split by the
  // budget line, so a chunk that cleared the gate and lost only to `max_tokens`
  // is visible as such instead of vanishing.
  const pool = stageHits(ex, "fused");
  const above = pool.filter((h) => h.relevance >= ex.threshold);
  const under = pool.filter((h) => h.relevance < ex.threshold);
  const sent = sentHits(ex);
  const sentIds = new Set(ex.injected);
  const words = isSent ? WHEN_SENT : WHEN_NOT_SENT;
  const noRoom = ex.fused.filter((h) => !sentIds.has(h.chunk_id));
  return (
    <div className="stages">
      {!!ex.entities?.length && (
        <p className="stage-words" data-testid="matched-entities">
          Names in your question that rhebok knows, four at most: {ex.entities.join(", ")}.
        </p>
      )}
      {!!ex.rare_terms?.length && (
        <p className="stage-words" data-testid="rare-terms">
          Rare words in your question, by their stem, which can lift a note: {ex.rare_terms.map(([term, weight]) => `${term} (weight ${weight.toFixed(2)})`).join(", ")}.
        </p>
      )}
      <div className="stage-columns">
        {FOUND_BY.map(({ stage, title, how, gate }) => (
          <Column key={stage} stage={stage} title={title} how={how} count={stageHits(ex, stage).length}>
            {/* vector's relevance is a real, measured cosine — just not yet
                weighted; bm25 and graph never measure one at all. The call
                site decides "unmeasured" from which COLUMN this is, never
                from the hit's own value, so a bm25 hit that happens to
                arrive with a non-zero relevance still reads as unmeasured. */}
            <Cards hits={stageHits(ex, stage)} none={whyEmpty(ex, stage, tier)}>{(h) => <Card key={h.chunk_id} ex={ex} hit={h} stage={stage} gate={gate} />}</Cards>
          </Column>
        ))}
        <Column stage="fused" title="Together" how="merged and weighted by source" count={pool.length}>
          <Cards hits={above} none="Nothing scored high enough.">{(h) => <Card key={h.chunk_id} ex={ex} hit={h} stage="fused" gate="real" mark={sentIds.has(h.chunk_id) ? words.title : undefined} />}</Cards>
          <Divider label={`must reach ${gateOf(ex.threshold)}`} />
          <Cards hits={under}>{(h) => <Card key={h.chunk_id} ex={ex} hit={h} stage="fused" gate="real" />}</Cards>
        </Column>
        <Column stage="injected" title={words.title} how={words.how} count={sent.length}>
          <Cards hits={sent} none={words.none}>{(h) => <Card key={h.chunk_id} ex={ex} hit={h} stage="injected" gate="real" />}</Cards>
          {noRoom.length > 0 && (
            <>
              <Divider label="limit of text for one prompt" />
              <Cards hits={noRoom}>{(h) => <Card key={h.chunk_id} ex={ex} hit={h} stage="injected" gate="real" />}</Cards>
            </>
          )}
        </Column>
      </div>
    </div>
  );
}
