/**
 * What the window of an Office file asks of the shell (card ux-142, D120): its own file, and only
 * reads.
 *
 * The window has a bridge of its own, because the app's (`src/bridge`) would pull the rest of the
 * UI into it, and its capability (`capabilities/office.json`) allows none of those commands.
 */
import type { MessageLink } from "../../src/bridge/types";

export type Format = "xlsx" | "docx" | "pptx";

/** What the shell says of a file it could open. */
export interface Opened {
  name: string;
  format: Format;
  /** The file holds macros. They never run here. */
  macros: boolean;
  /** Parts of the file are drawn simplified or left out. */
  simplified: boolean;
}

/** The rest of a large sheet was read, or `error` says why not. */
export interface SheetRead {
  /** Among all the sheets of the workbook. */
  sheetIndex: number;
  fileVersion: string;
  error: string | null;
}

export interface OfficeLink extends MessageLink {
  /** Nothing of the text it is shown with can be seen. */
  blank: boolean;
}

export interface OfficeShell {
  /** The name of the file, before anything of it was read. */
  name(): Promise<string>;
  /** Reads and checks the file; asked again by Try again. */
  open(): Promise<Opened>;
  /** A part of the file, from its reader process. */
  read(method: string, args?: Record<string, unknown>): Promise<unknown>;
  /** Saves the file where the user chooses, or with `open` opens it in the default application. */
  save(open: boolean): Promise<void>;
  /** What the core says of a web link and the text it is shown with; null for any other address. */
  link(url: string, text: string): Promise<OfficeLink | null>;
  openLink(url: string): Promise<void>;
  close(): Promise<void>;
  onSheetComplete(done: (e: SheetRead) => void): Promise<() => void>;
}
