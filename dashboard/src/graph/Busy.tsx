import { useEffect, useState } from "react";

const LONG_MS = 500;

export function Busy({ children }: { children: string }) {
  const [isLong, setIsLong] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setIsLong(true), LONG_MS);
    return () => clearTimeout(timer);
  }, []);
  return isLong ? <span className="base-note base-quiet">{children}</span> : null;
}
