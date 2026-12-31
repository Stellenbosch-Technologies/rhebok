import { useEffect, useRef } from "react";
import type { Stats } from "../api";
import { PageHead } from "../components";
import { answer, failingOf } from "../health/checks";
import { Fine } from "../health/Fine";
import { Finds } from "../health/Finds";
import { Indexed } from "../health/Indexed";
import { Repair } from "../health/Repair";
import { Saved } from "../health/Saved";
import { Skipped } from "../health/Skipped";
import { useChecks } from "../health/useChecks";
import { Version } from "../health/Version";
import { useIndexRunner } from "../indexRun";
import { ChangeReport } from "../integrations/ChangeReport";
import { LoadFailure } from "../Notice";
import { Press } from "../Press";

type Props = {
  stats: Stats | null;
  err: string | null;
  active: boolean;
  onOpenSetting: (key: string) => void;
  onOpenMemories: () => void;
  onStatsChanged: () => void;
  onAgentsChanged: () => void;
};

/// `stats` is owned by `App`, which already fetches it for the counts. Fetching
/// it here as well meant two `/api/stats` calls — two store opens — on every
/// page load for one payload, and two places deciding what a failed load looks
/// like. `err` is App's fetch failure, passed down.
export default function HealthTab({ stats, err, active, onOpenSetting, onOpenMemories, onStatsChanged, onAgentsChanged }: Props) {
  const checks = useChecks(active, onAgentsChanged);
  const runner = useIndexRunner();
  const isNearlyDone = active && runner.state.phase === "running" && runner.progress.idle;
  useEffect(() => {
    if (!isNearlyDone) return;
    const t = setInterval(onStatsChanged, 2000);
    return () => clearInterval(t);
  }, [isNearlyDone]);
  const { install } = checks;
  const { title, words } = answer(checks, err !== null ? "failed" : stats ? "read" : "loading", runner.isUnreachable);
  const checkAgain = () => {
    checks.checkAgain();
    if (err !== null) onStatsChanged();
  };
  const readEverythingAgain = () => {
    checks.checkAgain();
    onStatsChanged();
  };
  const wasUnreachable = useRef(false);
  useEffect(() => {
    if (wasUnreachable.current && !runner.isUnreachable && active) readEverythingAgain();
    wasUnreachable.current = runner.isUnreachable;
  }, [runner.isUnreachable]);
  const offersConnect = install !== null && failingOf(install).some((check) => check.fix?.kind === "connect");

  return (
    <div className="page health">
      <PageHead title={title} aside={<Press isOff={checks.isRunning} onPress={checkAgain}>{checks.isRunning ? "Checking…" : "Check again"}</Press>}>
        <p role="status">{words}</p>
      </PageHead>
      {checks.failure && <LoadFailure what="the checks" reason={checks.failure} onRetry={checkAgain} />}
      {err !== null && <LoadFailure what="what is indexed" reason={err} onRetry={checkAgain} />}
      <ChangeReport outcome={checks.connected} name="Claude Code" onClose={checks.closeConnected} />
      {install && <Repair checks={checks} install={install} onOpenSetting={onOpenSetting} />}
      {install && <Fine checks={checks} install={install} onOpenSetting={onOpenSetting} />}
      <Version active={active} indexing={!runner.progress.idle} root={install?.root ?? null} canBeMain={!offersConnect} />
      {!stats && err === null && <p className="base-quiet">Loading what is indexed…</p>}
      {stats && err === null && (
        <>
          <div className="health-pair">
            <Indexed stats={stats} runner={runner} />
            <Saved stats={stats} onOpenMemories={onOpenMemories} />
          </div>
          <Finds stats={stats} onOpenSetting={onOpenSetting} />
          <Skipped isIndexed={stats.documents > 0} skipped={stats.skipped} hidden={stats.skipped_ignored ?? 0} ocrPending={stats.ocr_pending ?? []} onChanged={onStatsChanged} onOpenSetting={onOpenSetting} />
        </>
      )}
    </div>
  );
}
