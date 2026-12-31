export function Failure({ reason, onRetry }: { reason: string | null; onRetry: () => void }) {
  return (
    <div role="status">
      {reason && (
        <>
          <p className="base-note">{reason}</p>
          <button type="button" className="text-button" onClick={onRetry}>Try again</button>
        </>
      )}
    </div>
  );
}
