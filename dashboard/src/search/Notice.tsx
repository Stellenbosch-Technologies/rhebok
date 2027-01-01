import type { ReactNode } from "react";

type Props = { title: string; kind?: "review" | "blocked"; testid?: string; children: ReactNode };

const ICON = { review: "review", blocked: "blocked", done: "done" } as const;

export function Notice({ title, kind, testid, children }: Props) {
  return (
    <div className="base-notice" data-kind={kind} data-status={ICON[kind ?? "done"]} data-testid={testid}>
      <span className="base-icon" aria-hidden="true" />
      <div>
        <b>{title}</b>
        {children}
      </div>
    </div>
  );
}
