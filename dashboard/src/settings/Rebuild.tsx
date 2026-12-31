import { useLayoutEffect, useRef } from "react";
import type { IndexRunner } from "../indexRun";
import { Notice } from "../Notice";
import { Press } from "../Press";
import { IndexStatus } from "../RunStatus";

type Props = { runner: IndexRunner; isJustSaved: boolean; isMain: boolean; onLostFocus: () => HTMLElement | null; onClose: () => void };

export function Rebuild({ runner, isJustSaved, isMain, onLostFocus, onClose }: Props) {
  const isDone = runner.state.phase === "done" && runner.state.reindex;
  const next = useRef<HTMLDivElement>(null);
  const hadFocus = next.current?.contains(document.activeElement);
  useLayoutEffect(() => {
    if (isDone && hadFocus) onLostFocus()?.focus({ preventScroll: true });
  }, [isDone]);
  if (isDone) {
    return (
      <Notice title="The index is built again" testid="settings-notice" onClose={onClose}>
        <p>Searches work again, with the new settings.</p>
      </Notice>
    );
  }
  return (
    <Notice kind="review" title={isJustSaved ? "Saved. Now the index must be built again" : "The index must be built again"} testid="settings-notice" onClose={onClose}>
      <p>rhebok cannot read the index with the new settings. Until a full re-index is done, searches fail and your prompts get no notes. You can also run <code>rhebok index --reindex</code>.</p>
      <div className="settings-next" ref={next}><Press isOff={runner.isBusy} onPress={() => runner.start(true)} look={isMain ? "main" : "plain"}>Start full re-index</Press></div>
      <IndexStatus runner={runner} />
    </Notice>
  );
}
