import type { InstallCheck, InstallState, LocalEmbed } from "../api";
import { count } from "../components";
import type { Checks } from "./useChecks";

const NAME: Record<string, string> = {
  binary: "Installed program",
  path: "rhebok in your terminal",
  plugin: "Plugin files",
  marketplace: "Place of the plugin",
  registration: "Plugin in Claude Code",
  claude: "Claude Code",
};

const WRONG: Record<string, string> = {
  binary: "rhebok is not installed, or this page runs from another copy than the installed one.",
  path: "Your terminal does not find the installed rhebok when you type its name.",
  plugin: "The files of the plugin for Claude Code are missing, or they belong to another version.",
  marketplace: "Claude Code does not know in which folder the plugin is.",
  registration: "Claude Code does not have the plugin of rhebok, or it has one too many.",
  claude: "rhebok does not find Claude Code on this computer.",
};

const IN_A_SENTENCE: Record<string, string> = {
  binary: "the installed program",
  path: "rhebok in your terminal",
  plugin: "the plugin files",
  marketplace: "the place of the plugin",
  registration: "the plugin in Claude Code",
};

const NAMED_IN_FULL = 3;
const all = new Intl.ListFormat("en-GB");

export const nameOf = (check: InstallCheck): string => NAME[check.name] ?? check.name;

export const whatIsWrong = (check: InstallCheck): string | undefined => WRONG[check.name];

const repairOf = ({ fix }: InstallCheck): string => (fix?.kind === "command" ? fix.command : fix?.kind === "manual" ? fix.text : fix?.kind ?? "");

export function byRepair(checks: InstallCheck[]): { check: InstallCheck; isRepairedAbove: boolean }[] {
  const repairs = [...new Set(checks.map(repairOf))];
  return repairs.flatMap((repair) =>
    checks.filter((check) => repairOf(check) === repair).map((check, i) => ({ check, isRepairedAbove: i > 0 && repair !== "" })),
  );
}

const cannotStart = (local: LocalEmbed): boolean =>
  local.server === null && (local.load_failure !== null || local.files !== "ok" || local.runtime === null || local.socket_too_long);

export function embedState({ install, local, embed }: Checks): "running" | "failed" | "done" {
  if (!embed.result && !embed.failure) return "running";
  if (!embed.result?.ok) return "failed";
  return install?.embed.backend === "local" && local && cannotStart(local) ? "failed" : "done";
}

export const failingOf = (install: InstallState) => install.checks.filter((check) => !check.ok);

function namesOfProblems(checks: Checks, isIndexUnread: boolean): string[] {
  const names = isIndexUnread ? ["the index"] : [];
  if (!checks.install) return names;
  names.push(...byRepair(failingOf(checks.install)).map(({ check }) => IN_A_SENTENCE[check.name] ?? nameOf(check)));
  names.push(...checks.install.config.errors.map((fault) => (fault.path ? `the setting ${fault.path}` : "the file config.toml")));
  if (embedState(checks) === "failed") names.push("the embeddings");
  return names;
}

function inOneSentence(names: string[]): string {
  const rest = names.length - NAMED_IN_FULL;
  const named = rest > 1 ? [...names.slice(0, NAMED_IN_FULL), `${rest} more`] : names;
  return `Something is wrong with ${all.format(named)}.`;
}

const needs = (n: number): string => `${count(n, "thing")} ${n === 1 ? "needs" : "need"} your attention`;

export const isTested = ({ embed }: Checks): boolean => embed.result !== null || embed.failure !== null;

const checksOf = (install: InstallState): number => install.checks.length + 2;

const SILENT = {
  title: "The dashboard does not answer",
  words: "What stands below can be old. This page tries again by itself. To start the dashboard, type “rhebok dashboard” in your terminal.",
};

export function answer(checks: Checks, index: "loading" | "failed" | "read", isSilent: boolean): { title: string; words: string } {
  if (isSilent) return SILENT;
  const { install, failure, isAgain } = checks;
  if (failure) return { title: "The checks could not run", words: isAgain ? "Checking again…" : "So this page cannot say if rhebok works." };
  const problems = namesOfProblems(checks, index === "failed");
  const isKnown = install !== null && index !== "loading" && isTested(checks);
  if (!problems.length && !isKnown) return { title: "Checking rhebok…", words: "This takes some seconds." };
  const title = problems.length ? needs(problems.length) : "rhebok works";
  if (isAgain) return { title, words: "Checking again…" };
  return { title, words: problems.length ? inOneSentence(problems) : `All ${checksOf(install!)} checks are fine.` };
}
