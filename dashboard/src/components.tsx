import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Press } from "./Press";

export const written = (n: number): string => n.toLocaleString("en-GB");

export const count = (n: number, one: string, many = `${one}s`): string => `${written(n)} ${n === 1 ? one : many}`;

export function PageHead({ title, aside, children }: { title: string; aside?: ReactNode; children?: ReactNode }) {
  return (
    <header className="page-head">
      <div>
        <h1 className="base-title">{title}</h1>
        {children}
      </div>
      {aside && <div className="acts">{aside}</div>}
    </header>
  );
}

export function Part({ title, aside, testid, children }: { title: string; aside?: ReactNode; testid?: string; children: ReactNode }) {
  return (
    <section className="part" data-testid={testid}>
      <header className="part-head">
        <h2 className="base-part">{title}</h2>
        {aside && <div className="acts">{aside}</div>}
      </header>
      {children}
    </section>
  );
}

export function Status({ is, testid, children }: { is: string; testid?: string; children: ReactNode }) {
  return <span className="base-status" data-status={is} data-testid={testid}>{children}</span>;
}

export function Meter({ percent, label, children }: { percent: number; label: string; children: ReactNode }) {
  const whole = Math.min(100, Math.max(0, Math.round(percent)));
  return (
    <div className="meter">
      <div role="progressbar" aria-label={label} aria-valuenow={whole} aria-valuemin={0} aria-valuemax={100}>
        <span style={{ width: `${whole}%` }} />
      </div>
      <p className="base-note base-tabular">{children}</p>
    </div>
  );
}

export function CopyButton({ text, name, main }: { text: string; name: string; main?: boolean }) {
  const [answer, setAnswer] = useState("");
  const copy = () =>
    navigator.clipboard.writeText(text).then(
      () => setAnswer("Copied."),
      () => setAnswer("The browser refused. Select the text and copy it."),
    );
  return (
    <span className="copy">
      <button type="button" className={main ? "base-button" : "text-button"} onClick={copy}>
        Copy<span className="unseen"> {name}</span>
      </button>
      <span className="base-note" role="status">{answer}</span>
    </span>
  );
}

export function Confirm({ title, yes, no, isBusy, onYes, onNo, children }: {
  title: string;
  yes: string;
  no: string;
  isBusy?: boolean;
  onYes: () => void;
  onNo: () => void;
  children?: ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const safe = useRef<HTMLButtonElement>(null);
  const words = useId();
  useLayoutEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    safe.current?.focus();
    return () => {
      if (box.current?.contains(document.activeElement)) before?.focus();
    };
  }, []);
  return (
    <div className="base-notice confirm" data-kind="review" data-status="review" role="alertdialog" aria-label={title} aria-describedby={children ? words : undefined} ref={box}>
      <span className="base-icon" aria-hidden="true" />
      <div>
        <b>{title}</b>
        {children && <p id={words}>{children}</p>}
        <div className="acts">
          <Press hold={safe} isOff={isBusy} onPress={onNo}>{no}</Press>
          <Press look="danger" isOff={isBusy} onPress={onYes}>{yes}</Press>
        </div>
      </div>
    </div>
  );
}

export function Command({ children, name }: { children: string; name: string }) {
  return (
    <span className="command">
      <code>{children}</code>
      <CopyButton text={children} name={name} />
    </span>
  );
}

/// A labelled dashed rule marking where a cut falls inside a column — the gate
/// in the fused column, the token budget in the injected one. Both are the same
/// statement ("everything below here did not make it"), so they are one shape.
export function Divider({ label }: { label: string }) {
  return (
    <div className="divider"><span>{label}</span></div>
  );
}
