import { useEffect, useState } from "react";

export type Validate = (candidate: string, list: string[]) => Promise<string | null>;

const TYPING_PAUSE_MS = 300;

export function useVerdict(candidate: string, list: string[], validate: Validate | undefined): { isChecking: boolean; problem: string | null } {
  const [verdict, setVerdict] = useState<{ candidate: string; problem: string | null } | null>(null);
  const listKey = list.join("\n");
  useEffect(() => {
    if (!validate || candidate === "") return;
    let current = true;
    const timer = setTimeout(() => {
      validate(candidate, list)
        .then((problem) => current && setVerdict({ candidate, problem }))
        .catch(() => current && setVerdict({ candidate, problem: null }));
    }, TYPING_PAUSE_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [candidate, listKey]);
  const isKnown = verdict?.candidate === candidate;
  return { isChecking: validate !== undefined && candidate !== "" && !isKnown, problem: isKnown ? verdict.problem : null };
}
