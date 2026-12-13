// Performance results (D106), read at build time from docs/performance/results.json, which
// scripts/perf-record.mjs writes. Nothing here measures or changes a number; it only picks and formats.
import results from "../../docs/performance/results.json";

export interface Step {
  label: string;
  median: number;
  min: number;
  max: number;
  budget?: number;
}

export interface Entry {
  version: string;
  label: string;
  release: boolean;
  commit: string;
  commitDate: string;
  measured: string;
  machine: { cpu: string; ramGB: number; os: string; cores: number };
  rustc: string;
  status: "ok" | "skipped";
  reason?: string;
  runs?: number;
  load?: number[];
  steps: Record<string, Step>;
}

export const names = results.steps as Record<string, { name: string; group: string }>;
export const history = results.history as { key: string; name: string }[];
export const entries = results.entries as Entry[];
export const measured = entries.filter((e) => e.status === "ok");
export const skipped = entries.filter((e) => e.status === "skipped");
export const current = measured.at(-1);

/** The perf-01 comparison: the last release before the newest entry, when that entry is not a release. */
export const after = current && !current.release ? current : undefined;
export const before = after ? measured.filter((e) => e.release && e.commitDate <= after.commitDate).at(-1) : undefined;

export function ms(n: number | undefined): string {
  if (n === undefined) return "–";
  if (n >= 1000) return `${(n / 1000).toFixed(1)} s`;
  return `${n} ms`;
}

export const short = (e: Entry) => e.commit.slice(0, 7);

export function machine(e: Entry): string {
  return `${e.machine.cpu}, ${e.machine.ramGB} GB of memory, ${e.machine.os}`;
}

export const repo = "https://github.com/vnappmob/nomailer";
