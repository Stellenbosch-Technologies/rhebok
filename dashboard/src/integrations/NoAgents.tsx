import { EMPTY } from "../drawings";

export function NoAgents({ heading: Heading = "h2", children }: { heading?: "h2" | "h3"; children: string }) {
  return (
    <div className="base-empty agent-none">
      <div className="base-empty-art" aria-hidden="true" dangerouslySetInnerHTML={EMPTY} />
      <div className="base-empty-words">
        <Heading className="base-part">No coding agent was found on this computer</Heading>
        <p>{children}</p>
      </div>
    </div>
  );
}
