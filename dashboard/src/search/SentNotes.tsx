import { useId, useState } from "react";
import type { Explain, HitSummary } from "../api";
import { DocumentFacts } from "../DocumentFacts";
import { forFolder, goesOn, leftOut, part, passage, preview, reasons, score, sentHits, type LeftOut } from "./answer";
import { Folded } from "./Folded";

const WITH_TEXT = 3;
const LONGEST_TITLE_WITH_A_LINE = 80;
const WITH_SCORE = 3;

// No `title=` tooltip any more: the excerpt is the evidence for why
// this hit matched, and hiding it behind a hover was the reason a
// person could not tell a good hit from a bad one at a glance.
function Name({ hit }: { hit: HitSummary }) {
  return (
    <>
      {hit.title}
      {hit.heading && <>{" "}<span className="hit-part">{part(hit)}</span></>}
    </>
  );
}

function Whole({ hit }: { hit: HitSummary }) {
  return (
    <>
      <p className="hit-text" dir="auto">{passage(hit) || "This passage has no text."}</p>
      {goesOn(hit) && <p className="base-note base-quiet">{goesOn(hit)}</p>}
      {!hit.memory_kind && <DocumentFacts id={hit.doc_id} />}
    </>
  );
}

function Claim({ ex, hit }: { ex: Explain; hit: HitSummary }) {
  const [open, setOpen] = useState(false);
  const title = useId();
  const more = useId();
  return (
    <li className="base-pair" data-hit={hit.chunk_id}>
      <div className="base-claim">
        <h2 id={title}><bdi><Name hit={hit} /></bdi>{`${hit.title}${hit.heading}`.length <= LONGEST_TITLE_WITH_A_LINE && <>{"\u2060"}<i className="base-lead" aria-hidden="true" /></>}</h2>
        {open ? <Whole hit={hit} /> : <p className="hit-preview" dir="auto">{preview(hit)}</p>}
        <button type="button" id={more} className="hit-more" aria-expanded={open} aria-labelledby={`${more} ${title}`} onClick={() => setOpen(!open)}>
          {open ? "Show less" : "Show more"}
        </button>
      </div>
      <div className="base-proof">
        <b className="base-number">{score(ex, hit)}</b>
        {reasons(ex, hit).join(" ")}
      </div>
    </li>
  );
}

function Row({ ex, hit }: { ex: Explain; hit: HitSummary }) {
  const [open, setOpen] = useState(false);
  return (
    <li data-hit={hit.chunk_id}>
      <button type="button" className="hit-row" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="hit-name" dir="auto"><Name hit={hit} />{forFolder(hit) && <span className="base-quiet"> {forFolder(hit)}</span>}</span>
        <span className="hit-score">{score(ex, hit)}</span>
      </button>
      {open && (
        <div className="hit-open">
          <p className="base-quiet">{reasons(ex, hit).join(" ")}</p>
          <Whole hit={hit} />
        </div>
      )}
    </li>
  );
}

function NotSent({ ex, group, startsOpen }: { ex: Explain; group: LeftOut; startsOpen: boolean }) {
  const [open, setOpen] = useState(startsOpen);
  return (
    <div className="not-sent" data-group={group.name}>
      <p className="base-note base-quiet">
        {group.sentence}{" "}
        <button type="button" className="base-link" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "Hide" : "Show"} {group.hits.length === 1 ? "it" : "them"}
        </button>
      </p>
      {open && <Folded items={group.hits} first={WITH_TEXT + WITH_SCORE} list="hit-rows">{(hit) => <Row key={hit.chunk_id} ex={ex} hit={hit} />}</Folded>}
    </div>
  );
}

export function SentNotes({ ex }: { ex: Explain }) {
  const sent = sentHits(ex);
  const claims = sent.slice(0, WITH_TEXT);
  const rest = sent.slice(WITH_TEXT);
  return (
    <>
      {claims.length > 0 && <ul className="base-evidence hits">{claims.map((hit) => <Claim key={hit.chunk_id} ex={ex} hit={hit} />)}</ul>}
      {rest.length > 0 && <Folded items={rest} first={WITH_SCORE} above={WITH_TEXT} list="hit-rows">{(hit) => <Row key={hit.chunk_id} ex={ex} hit={hit} />}</Folded>}
      {leftOut(ex).map((group) => <NotSent key={group.name} ex={ex} group={group} startsOpen={sent.length === 0} />)}
    </>
  );
}
