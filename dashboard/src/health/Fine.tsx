import { useState } from "react";
import type { InstallState } from "../api";
import { Part } from "../components";
import { CheckRow, Detail } from "./CheckRow";
import { embedState, nameOf } from "./checks";
import { Embeddings } from "./Embeddings";
import { Press } from "../Press";
import type { Checks } from "./useChecks";

export function Fine({ checks, install, onOpenSetting }: { checks: Checks; install: InstallState; onOpenSetting: (key: string) => void }) {
  const [isOpen, setIsOpen] = useState(false);
  const hasEmbeddings = embedState(checks) !== "failed";
  const passed = install.checks.filter((check) => check.ok);
  const isConfigFine = install.config.errors.length === 0;
  const n = passed.length + (isConfigFine ? 1 : 0);
  const other = hasEmbeddings ? "other " : "";
  if (n === 0 && !hasEmbeddings) return null;
  return (
    <Part title="Checks" testid="fine-checks">
      {hasEmbeddings && <ul className="rows"><Embeddings checks={checks} install={install} onOpenSetting={onOpenSetting} /></ul>}
      {n > 0 && (
        <Press look="text" aria-expanded={isOpen} onPress={() => setIsOpen(!isOpen)}>
          {isOpen ? "Hide" : "Show"} the {n === 1 ? `${other}check that is` : `${n} ${other}checks that are`} fine
        </Press>
      )}
      {isOpen && (
        <ul className="rows">
          {passed.map((check) => (
            <CheckRow key={check.name} is="done" word="Fine" name={nameOf(check)}><Detail install={install}>{check.detail}</Detail></CheckRow>
          ))}
          {isConfigFine && <CheckRow is="done" word="Fine" name="Settings file"><Detail install={install}>{install.config.path}</Detail></CheckRow>}
        </ul>
      )}
    </Part>
  );
}
