import { Fragment } from "react";

export function Path({ children }: { children: string }) {
  return <>{children.split("/").map((part, i) => <Fragment key={i}>{i > 0 && "/"}{part && <bdi>{part}</bdi>}</Fragment>)}</>;
}
