import type { UpdateChannel, UpdateProgress } from "../bridge";

export const CHANNELS: { value: UpdateChannel; label: string }[] = [
  { value: "stable", label: "Stable" },
  { value: "beta", label: "Beta" },
];

/** Same wording as `fileSize` in `lib/format`, which tests cannot import without a `.ts` suffix. */
function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
}

/** One line for the download in progress: "Downloading… 3.2 MB of 12 MB (27%)". */
export function progressText(p: UpdateProgress | null): string {
  if (!p || p.downloaded === 0) return "Downloading…";
  if (!p.total) return `Downloading… ${size(p.downloaded)}`;
  const percent = Math.min(100, Math.floor((p.downloaded / p.total) * 100));
  return `Downloading… ${size(p.downloaded)} of ${size(p.total)} (${percent}%)`;
}

/** What the channel setting means, for the line below it. */
export function channelNote(channel: UpdateChannel): string {
  return channel === "beta"
    ? "Beta builds come before stable releases and may have rough edges."
    : "Stable releases are the ones ready for everyone.";
}
