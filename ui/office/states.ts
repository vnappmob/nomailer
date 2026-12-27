/** The words of the window (screens `office-states`, `office-simplified` of the Design Reference). */
import type { Failure } from "./host";

export const NOTICES = {
  macros: "This file contains macros. They never run here, but may run if you open the file in another app.",
  simplified: "Some items are simplified here, such as charts, SmartArt or tracked changes. Open the file in your default app to see everything.",
  cut: "Only the first part of this file is shown. Open it in your default app to see everything.",
};

/** `retry`: the file may open the next time. */
export interface State {
  icon: "lock" | "broken" | "big" | "clock";
  title: string;
  text: string;
  retry: boolean;
}

const OUTSIDE = "Open it in your default app, or save it.";
const DAMAGED: State = { icon: "broken", title: "This file can’t be shown", text: "It may be damaged. Try your default app, or ask the sender to send it again.", retry: false };
const LARGE: State = { icon: "big", title: "This file is too large to show here", text: OUTSIDE, retry: false };
const STATES: Partial<Record<string, State>> = {
  password: { icon: "lock", title: "This file is password-protected", text: `NoMailer can’t open files with a password. ${OUTSIDE}`, retry: false },
  too_large: LARGE,
  memory: LARGE,
  timeout: { icon: "clock", title: "Opening the file took too long", text: "Try again, or open it in your default app.", retry: true },
};

/** What the window shows instead of the file. */
export function stateOf(why: Pick<Failure, "code" | "message">): State {
  // Not on this computer yet: the shell's own words, as when any attachment is opened.
  if (why.code === "not_loaded") return { icon: "broken", title: "This file can’t be shown", text: why.message, retry: true };
  return STATES[why.code] ?? DAMAGED;
}
