import { useEffect, useState } from "react";
import { describeError, getDocument, type DocumentDetail } from "./api";
import { moment } from "./dates";
import { Failure } from "./Failure";

/// The document facts panel, shared by the graph node panel and an expanded
/// search result. Fetches on mount and whenever `id` changes.
export function DocumentFacts({ id }: { id: string }) {
  const [d, setD] = useState<DocumentDetail | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [tries, setTries] = useState(1);
  useEffect(() => {
    let live = true;
    setD(null);
    setFailure(null);
    // `live` guards the fast-click case: selecting three nodes in a row starts
    // three fetches, and without this the FIRST to resolve can be the LAST to
    // arrive and paint another document's facts under the current selection.
    // `describeError` (api.ts) exists precisely so a caller can tell a 503
    // (the store mid-swap — transient, worth a retry) from an unreachable
    // server; collapsing both to one generic string told a user hitting a
    // re-index that their details were unloadable when the honest answer was
    // "try again in a moment".
    getDocument(id).then((r) => live && setD(r)).catch((e) => live && setFailure(describeError(e)));
    return () => { live = false; };
  }, [id, tries]);

  return (
    <div>
      <Failure reason={failure} onRetry={() => setTries(tries + 1)} />
      {!d && !failure && <p className="base-note base-quiet">Loading…</p>}
      {d?.error && <p className="base-note base-quiet">{d.error}</p>}
      {d && !d.error && <FactsOf d={d} />}
    </div>
  );
}

function FactsOf({ d }: { d: DocumentDetail }) {
  return (
    <dl className="facts">
      <dt>Path</dt>
      <dd className="base-code">{d.uri}</dd>
      <dt>Indexed</dt>
      <dd>{moment(d.indexed_at)}</dd>
      <dt>Status</dt>
      <dd>
        {d.lifecycle}
        {/* The vault's own word, shown only when it differs from the derived
            rung — that is exactly the `proposed` note promoted to
            `Investigating` by an inbound link, and without this the panel
            cannot say why. */}
        {d.status && d.status.toLowerCase() !== d.lifecycle.toLowerCase() && (
          <span className="base-quiet"> (vault says “{d.status}”)</span>
        )}
      </dd>
      <dt>Size</dt>
      <dd>{d.chunks} {d.chunks === 1 ? "passage" : "passages"}, {d.inbound} {d.inbound === 1 ? "link" : "links"} to it</dd>
    </dl>
  );
}
