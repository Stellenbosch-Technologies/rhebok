import type { Memory } from "../api";

export type Draft = { id: string | null; kind: string; text: string; scope: string; global: boolean; confidence: string };

export const NEW_DRAFT: Draft = { id: null, kind: "lesson", text: "", scope: "", global: true, confidence: "100" };

export function draftFrom(m: Memory): Draft {
  return {
    id: m.id,
    kind: m.facts.kind,
    text: m.text,
    scope: m.facts.project ?? "",
    global: m.facts.project == null,
    confidence: String(m.facts.confidence),
  };
}

const lineBreaksAsTyped = (text: string): string => text.replace(/\r\n?/g, "\n");

export const sameText = (a: Draft, b: Draft): boolean => lineBreaksAsTyped(a.text) === lineBreaksAsTyped(b.text);

export const sameDraft = (a: Draft, b: Draft): boolean =>
  a.kind === b.kind && sameText(a, b) && a.global === b.global && (a.global || a.scope === b.scope) && a.confidence === b.confidence;

export function refusal(d: Draft): string | null {
  if (!d.global && d.scope.trim() === "") return "Name the folder of the project, or choose “Every project”.";
  if (!/^\d+$/.test(d.confidence) || Number(d.confidence) > 100) return "Confidence must be a whole number from 0 to 100.";
  return null;
}
