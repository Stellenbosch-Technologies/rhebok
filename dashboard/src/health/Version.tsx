import { useEffect, useState } from "react";
import { describeError, getVersion, reasonOf, startRestart, startUpdate, type UpdateStatus, type VersionInfo } from "../api";
import { Command, Confirm, Part, Status } from "../components";
import { ago } from "../dates";
import { Notice } from "../Notice";
import { Press } from "../Press";

const RESTART_WAIT_MS = 30_000;

const STEP: Record<string, string> = {
  starting: "The update starts.",
  checking: "rhebok looks for the newest version.",
  downloading: "rhebok downloads it.",
  verifying: "rhebok checks what it downloaded.",
  extracting: "rhebok unpacks it.",
  upgrading: "Homebrew installs it.",
  installing: "rhebok installs it.",
};

type Doing = "looking" | "starting the update" | "asking to restart" | "restarting" | null;
type Failure = { title: string; words: string; command?: string };

const NOT_BACK = { title: "The dashboard did not come back", words: "The file db.log beside the index says why. You can start it in your terminal:", command: "rhebok dashboard" };
const NOT_GONE = { title: "The dashboard did not restart", words: "The old one still answers. The file db.log beside the index says why. You can also restart it in your terminal:", command: "rhebok restart" };

function whatIsNewest(v: VersionInfo): string {
  if (v.update_available) return `rhebok ${v.update_available} is out. You have ${v.installed}.`;
  if (v.no_release) return `You have rhebok ${v.installed}. No version is published yet.`;
  if (v.error || !v.checked_at) return `You have rhebok ${v.installed}.`;
  return `You have rhebok ${v.installed}, the newest version.`;
}

function whenChecked(v: VersionInfo): string {
  if (!v.checked_at) return "rhebok has not looked for a newer version yet.";
  if (v.error) return `rhebok last tried to look for a newer version ${ago(v.checked_at)}.`;
  return `Checked ${ago(v.checked_at)}.`;
}

function UpdateNews({ update, installed }: { update: UpdateStatus; installed: string }) {
  if (!update.done) {
    return (
      <div className="health-going" data-testid="update-running">
        <Status is="running">{update.to ? `Updating to ${update.to}` : "Updating"}</Status>
        <p>{STEP[update.phase] ?? update.phase}{update.message && <> <code>{update.message}</code></>}</p>
      </div>
    );
  }
  if (update.ok === false) {
    return (
      <Notice title="The update failed" kind="blocked" testid="update-failed">
        <p>{update.message}</p>
        <p>You still have {installed}. The file <code>db.log</code> beside the index says more.</p>
      </Notice>
    );
  }
  if (!update.ok || !update.to) return null;
  return (
    <Notice title={`rhebok is updated to ${update.to}`} testid="update-done">
      <p>Restart this dashboard, so that it uses the new version. Restart Claude Code too.</p>
    </Notice>
  );
}

export function Version({ active, indexing, root, canBeMain }: { active: boolean; indexing: boolean; root: string | null; canBeMain: boolean }) {
  const [v, setV] = useState<VersionInfo | null>(null);
  const [isUnread, setIsUnread] = useState(false);
  const [doing, setDoing] = useState<Doing>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [isAsking, setIsAsking] = useState(false);

  useEffect(() => {
    if (!active) return;
    const tick = () => getVersion().then((now) => { setV(now); setIsUnread(false); }).catch(() => setIsUnread(true));
    tick();
    const t = setInterval(tick, 2000);
    return () => clearInterval(t);
  }, [active]);

  useEffect(() => {
    if (!indexing) setIsAsking(false);
  }, [indexing]);

  const begin = (what: Doing) => {
    setDoing(what);
    setFailure(null);
  };

  const check = () => {
    begin("looking");
    getVersion(true).then(setV).catch((e) => setFailure({ title: "rhebok could not look for a newer version", words: describeError(e) })).finally(() => setDoing(null));
  };

  const update = () => {
    begin("starting the update");
    startUpdate().then(() => getVersion().then(setV).catch(() => {})).catch((e) => setFailure({ title: "The update did not start", words: reasonOf(e) })).finally(() => setDoing(null));
  };

  const restart = () => {
    setIsAsking(false);
    begin("asking to restart");
    startRestart()
      .then(({ dashboard_pid }) => {
        setDoing("restarting");
        const deadline = Date.now() + RESTART_WAIT_MS;
        const retry = (failure: Failure) => {
          if (Date.now() < deadline) return void setTimeout(wait, 500);
          setDoing(null);
          setFailure(failure);
        };
        const wait = () =>
          getVersion()
            .then((now) => (now.pid !== dashboard_pid ? window.location.reload() : retry(NOT_GONE)))
            .catch(() => retry(NOT_BACK));
        wait();
      })
      .catch((e) => {
        setFailure({ title: "The dashboard did not restart", words: reasonOf(e) });
        setDoing(null);
      });
  };

  if (!v) return <Part title="Version" testid="version-card"><p className="base-quiet">{isUnread ? "rhebok could not read its version. It tries again by itself." : "Loading…"}</p></Part>;

  const isUpdating = v.update !== null && !v.update.done;
  const isUpdated = v.update?.done && v.update.ok && v.update.to !== null;
  const canUpdate = !isUpdated && !isUpdating && (v.update_available !== null || (v.update?.done && v.update.ok === false));
  const isBusy = doing !== null;
  const isRestarting = doing === "asking to restart" || doing === "restarting";
  const buttons = (
    <>
      {!isUpdated && !isUpdating && <Press isOff={isBusy || isAsking} onPress={check}>{doing === "looking" ? "Looking…" : "Check again"}<span className="unseen"> for a newer version</span></Press>}
      {!isUpdating && <Press look={isUpdated && canBeMain ? "main" : "plain"} isOff={isBusy || isAsking} onPress={() => (indexing ? setIsAsking(true) : restart())}>{isRestarting ? "Restarting…" : "Restart"}</Press>}
      {canUpdate && <Press look={canBeMain ? "main" : "plain"} isOff={isBusy || isAsking || indexing} onPress={update}>Update</Press>}
    </>
  );

  return (
    <Part title="Version" testid="version-card" aside={buttons}>
      {isAsking && (
        <Confirm title="Stop the index run and restart?" yes="Stop it and restart" no="Keep it running" onYes={restart} onNo={() => setIsAsking(false)}>
          The run starts again after the restart. What it has not saved yet is lost. What rhebok can find now stays as it is.
        </Confirm>
      )}
      <div role="alert">
        {failure && <Notice title={failure.title} kind="blocked"><p>{failure.words}</p>{failure.command && <Command name="the command that restarts rhebok">{failure.command}</Command>}</Notice>}
      </div>
      <div role="status">
        {doing === "restarting" && <div className="health-going"><Status is="running">Restarting</Status><p>{indexing && "The index run starts again too. "}This page loads again when the new dashboard answers.</p></div>}
        {v.update && doing !== "restarting" && <UpdateNews update={v.update} installed={v.installed} />}
        {v.error && !isUpdating && !isUpdated && <Notice title="rhebok could not look for a newer version" kind="review"><p>{v.error}</p></Notice>}
      </div>
      {!isUpdated && !isUpdating && <p>{whatIsNewest(v)}{v.update_available && v.url && <> <a className="text-button" href={v.url} target="_blank" rel="noreferrer">What is new in {v.update_available}</a></>}</p>}
      {isUpdating && <p>You have rhebok {v.installed}.</p>}
      {isUpdated && <p>This dashboard still runs rhebok {v.installed}.</p>}
      {indexing && !isUpdating && !isRestarting && !isAsking && <p className="base-note base-quiet">An index run is going on. {canUpdate ? "You can update when it is finished. " : ""}A restart stops it and starts it again.</p>}
      <p className="base-note base-quiet">{!isUpdated && !isUpdating && whenChecked(v)}{root && <> The folder of rhebok is <code>{root}</code>.</>}</p>
    </Part>
  );
}
