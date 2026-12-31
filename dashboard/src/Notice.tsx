import type { ReactNode } from "react";
import { WithCode } from "./WithCode";

type Props = { title?: string; kind?: "review" | "blocked"; testid?: string; onClose?: () => void; children?: ReactNode };

const ICON = { review: "review", blocked: "blocked", done: "done" } as const;

export function Notice({ title, kind, testid, onClose, children }: Props) {
  return (
    <div className="base-notice" data-kind={kind} data-status={ICON[kind ?? "done"]} data-testid={testid}>
      <span className="base-icon" aria-hidden="true" />
      <div>
        {title && <b>{title}</b>}
        {children}
        {onClose && <button type="button" className="text-button notice-close" onClick={onClose}>Close this message</button>}
      </div>
    </div>
  );
}

export function LoadFailure({ what, reason, onRetry }: { what: string; reason: string; onRetry: () => void }) {
  return (
    <div role="alert">
      <Notice kind="blocked" title={`rhebok could not read ${what}`}>
        <p><WithCode>{reason}</WithCode></p>
        <button type="button" className="base-button" onClick={onRetry}>Try again</button>
      </Notice>
    </div>
  );
}
