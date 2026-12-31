import type { InstallCheck, InstallState } from "../api";
import { Command, Part } from "../components";
import { Press } from "../Press";
import { WithCode } from "../WithCode";
import { CheckRow, Detail } from "./CheckRow";
import { byRepair, embedState, failingOf, nameOf, whatIsWrong } from "./checks";
import { Embeddings } from "./Embeddings";
import type { Checks } from "./useChecks";

function RepairOf({ check, isRepairedAbove, isConnecting, onConnect }: { check: InstallCheck; isRepairedAbove: boolean; isConnecting: boolean; onConnect: () => void }) {
  const { fix } = check;
  if (!fix) return null;
  if (isRepairedAbove) return <p className="base-note base-quiet">{fix.kind === "connect" ? "The button above repairs this too." : "The command above repairs this too."}</p>;
  if (fix.kind === "connect") return <Press look="main" isOff={isConnecting} onPress={onConnect}>{isConnecting ? "Connecting…" : "Connect Claude Code"}</Press>;
  if (fix.kind === "manual") return <p>{fix.text[0].toUpperCase()}{fix.text.slice(1)}.</p>;
  return <Command name={`the command that repairs “${nameOf(check)}”`}>{fix.command}</Command>;
}

export function Repair({ checks, install, onOpenSetting }: { checks: Checks; install: InstallState; onOpenSetting: (key: string) => void }) {
  const failing = byRepair(failingOf(install));
  const faults = install.config.errors;
  const embedFails = embedState(checks) === "failed";
  const isAnotherProgram = failing.some(({ check }) => check.name === "binary");
  if (failing.length + faults.length === 0 && !embedFails) return null;
  return (
    <Part title="What to repair" testid="install-card">
      <ul className="rows">
        {failing.map(({ check, isRepairedAbove }) => (
          <CheckRow
            key={check.name}
            is="review"
            word="Needs repair"
            name={nameOf(check)}
            data-check={check.name}
            repair={<RepairOf check={check} isRepairedAbove={isRepairedAbove} isConnecting={checks.isConnecting} onConnect={checks.connect} />}
          >
            <p>{whatIsWrong(check)}</p>
            <Detail install={install}>{check.detail}</Detail>
          </CheckRow>
        ))}
        {faults.map((fault) => (
          <CheckRow
            key={`${fault.path}:${fault.message}`}
            is="review"
            word="Needs repair"
            name={fault.line === null ? "Settings file" : `Settings file, line ${fault.line}`}
            data-config-error={fault.path}
            repair={<Press onPress={() => onOpenSetting(fault.path)}>Open<span className="unseen"> {fault.path || "the file"}</span> in Settings</Press>}
          >
            <p>{fault.path ? <>The setting <code>{fault.path}</code> is not right: </> : <>rhebok cannot read <code>config.toml</code>: </>}<WithCode>{fault.message}</WithCode></p>
          </CheckRow>
        ))}
        {embedFails && <Embeddings checks={checks} install={install} onOpenSetting={onOpenSetting} />}
      </ul>
      {isAnotherProgram && (
        <p className="base-note base-quiet">
          The checks of the program, the plugin and the terminal look at what <code>rhebok install</code> sets up. When you run this page from a build that is not installed, they fail, and that is normal.
        </p>
      )}
    </Part>
  );
}
