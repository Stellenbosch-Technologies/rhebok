export const STEPS = ["Pick folders", "Connect agents", "Index"] as const;

export function Steps({ step }: { step: number }) {
  return (
    <ol className="setup-steps" data-testid="setup-steps">
      {STEPS.map((name, i) => (
        <li key={name} aria-current={i === step ? "step" : undefined}>
          <span className="setup-number">{i + 1}</span>
          <span>{name}</span>
        </li>
      ))}
    </ol>
  );
}
