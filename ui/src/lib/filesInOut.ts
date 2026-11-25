// Small pure helpers of files in and out (card p4-20); see "P4: files in and
// out" in docs/02-architecture.md.

import type { ExportProgress } from "../bridge";

const plural = (n: number, one: string, many: string) => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;

/** The line shown while a mail export runs, and when it ends. */
export function exportProgressText(p: Pick<ExportProgress, "state" | "done" | "total" | "skipped" | "name" | "error">, folder: string): string {
  const skipped = p.skipped > 0 ? ` ${plural(p.skipped, "message was", "messages were")} not readable and left out.` : "";
  switch (p.state) {
    case "running":
      return p.total > 0
        ? `Exporting ${folder}… ${p.done.toLocaleString("en-US")} of ${p.total.toLocaleString("en-US")}`
        : `Exporting ${folder}… ${p.done.toLocaleString("en-US")}`;
    case "done":
      return `Exported ${plural(p.done, "message", "messages")} from ${folder}${p.name ? ` to ${p.name}` : ""}.${skipped}`;
    case "cancelled":
      return `Export of ${folder} cancelled. No file was kept.`;
    case "failed":
      return p.error ?? `The export of ${folder} failed.`;
  }
}

/** What a finished contacts or calendar export tells the user. */
export function exportedText(what: "contacts" | "events", file: { name: string; count: number }): string {
  const noun = what === "contacts" ? ["contact", "contacts"] : ["event", "events"];
  return `Exported ${plural(file.count, noun[0] ?? "", noun[1] ?? "")} to ${file.name}.`;
}
