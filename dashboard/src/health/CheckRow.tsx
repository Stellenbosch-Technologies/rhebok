import type { ReactNode } from "react";
import type { InstallState } from "../api";
import { Status } from "../components";
import { WithCode } from "../WithCode";

type Props = { is: string; word: string; name: string; repair?: ReactNode; children?: ReactNode; "data-check"?: string; "data-config-error"?: string; "data-testid"?: string };

export function CheckRow({ is, word, name, repair, children, ...marks }: Props) {
  return (
    <li className="health-check" {...marks}>
      <Status is={is}>{word}</Status>
      <div className="health-words">
        <h3 className="field-name">{name}</h3>
        {children}
      </div>
      {repair && <div className="health-repair">{repair}</div>}
    </li>
  );
}

function withPathsMarked(detail: string, paths: string[]): string {
  if (detail.startsWith("/") && !detail.includes("`")) return `\`${detail}\``;
  return [...new Set(paths)].reduce((text, path) => text.replaceAll(path, `\`${path}\``), detail);
}

export function Detail({ install, children }: { install: InstallState; children: string }) {
  const paths = [install.exe, install.binary, `${install.root}/plugin`];
  return (
    <p className="base-note base-quiet">
      <WithCode>{withPathsMarked(children, paths)}</WithCode>
    </p>
  );
}
