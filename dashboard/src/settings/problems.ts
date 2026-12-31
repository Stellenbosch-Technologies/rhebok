import type { FieldError } from "../api";
import { nameOf } from "./names";

const PLACES: Record<string, string> = {
  s3: "Amazon S3 is chosen, but it has no settings yet. Fill in the bucket and the region below.",
  drive: "Google Drive is chosen, but it has no settings yet. Fill in the client secret file below.",
};

const PLAIN: [RegExp, (found: string) => string][] = [
  [/^invalid (?:type|value): .*, expected f(?:32|64)$/, () => "must be a number, for example 0.5"],
  [/^invalid value: integer `\d+`/, () => "is too large a number"],
  [/^invalid (?:type|value): .*, expected (?:u|i)(?:8|16|32|64|size)$/, () => "must be a whole number, 0 or more"],
  [/^lists "(s3|drive)" but there is no/, (place) => PLACES[place]],
  [/^backup is enabled but lists no targets/, () => "Backups are on, but no place is chosen. So nothing is backed up."],
];

export function plain(error: FieldError): FieldError {
  const missing = error.message.match(/^missing field `(\w+)`$/)?.[1];
  if (missing && error.path) {
    const path = `${error.path}.${missing}`;
    if (nameOf(path)) return { ...error, path, message: "must not be empty" };
  }
  for (const [pattern, say] of PLAIN) {
    const found = error.message.match(pattern);
    if (found) return { ...error, message: say(found[1]) };
  }
  return error;
}
