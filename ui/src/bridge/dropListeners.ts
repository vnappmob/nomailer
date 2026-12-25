/**
 * The desktop shell's file-drop events for the three things a window does with
 * them: open a message file (main window), place pictures (composer) and
 * attach files (composer). They are functions of injected `listen` and
 * `invoke` so that the window scoping and the attach path can be tested
 * without a webview; `native.ts` passes the current window's own listener.
 * Paths go only to the shell's commands; the page receives messages, `File`
 * objects or the draft's attachments, never a path (invariant 4).
 */
import { textLinksOn } from "../lib/prefs.ts";
import { dropPoint, pictureType } from "../lib/pictureDrop.ts";
import type { AttachmentDropEvent, DraftAttachment, EmlFile, FileDropEvent, PictureDropEvent } from "./types";

/** Listens to one event of the calling window only. */
export type WindowListen = <T>(event: string, handler: (event: { payload: T }) => void) => Promise<() => void>;

export interface DropDeps {
  listen: WindowListen;
  /** A command that rejects with whatever the shell sends. */
  invoke<T>(command: string, args: Record<string, unknown>): Promise<T>;
  /** A command that rejects with a `BridgeError`. */
  invokeChecked<T>(command: string, args: Record<string, unknown>): Promise<T>;
  mac(): boolean;
  scale(): number;
}

type Position = { x: number; y: number };
type Paths = { paths?: string[]; position?: Position };

function stopAll(stops: Array<() => void>): () => void {
  return () => {
    for (const stop of stops) stop();
  };
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * The attaching of dropped files, one group after another: a drop can hold
 * files for both composer listeners, and each answer is the draft's whole
 * list, so the last one shown must be the last one read.
 */
let attaching: Promise<void> = Promise.resolve();

/** Attaches dropped files to a draft and reports the draft's list and the refusals. */
function attachPaths(
  deps: DropDeps,
  draftId: number,
  paths: string[],
  handler: (event: Extract<AttachmentDropEvent, { type: "attached" }>) => void,
): Promise<void> {
  const run = async () => {
    let attachments: DraftAttachment[] | null = null;
    const failed: string[] = [];
    for (const path of paths) {
      try {
        attachments = await deps.invoke<DraftAttachment[]>("attach_dropped_file", { draftId, path });
      } catch (e) {
        failed.push(message(e));
      }
    }
    handler({ type: "attached", attachments: attachments ?? [], failed });
  };
  attaching = attaching.then(run, run);
  return attaching;
}

/**
 * Message files dropped on the main window. A message file is opened, any
 * other file is named in an error.
 */
export async function fileDrops(deps: DropDeps, handler: (event: FileDropEvent) => void): Promise<() => void> {
  const stops = await Promise.all([
    deps.listen("tauri://drag-enter", () => handler({ type: "over" })),
    deps.listen("tauri://drag-leave", () => handler({ type: "leave" })),
    deps.listen<Paths>("tauri://drag-drop", async (event) => {
      handler({ type: "leave" });
      const paths = event.payload.paths ?? [];
      // One file at a time; a message file is opened, the rest are named.
      const path = paths.find((p) => /\.eml$/i.test(p));
      if (!path) {
        if (paths.length > 0) {
          handler({ type: "error", message: "NoMailer opens message files with the extension .eml." });
        }
        return;
      }
      try {
        handler({ type: "opened", file: await deps.invokeChecked<EmlFile>("eml_open_path", { path, textLinks: textLinksOn() }) });
      } catch (e) {
        handler({ type: "error", message: message(e) });
      }
    }),
  ]);
  return stopAll(stops);
}

/**
 * Pictures dropped on a composer. Paths go to `read_dropped_picture`, which
 * reads only files that start like a picture; the page receives `File` objects.
 * A file it refuses (another format under a picture's name, or too large) is
 * attached to the draft like any other file (card ux-135).
 */
export async function pictureDrops(
  deps: DropDeps,
  handler: (event: PictureDropEvent) => void,
  draftId: () => number,
): Promise<() => void> {
  const point = (p: Position) => dropPoint(p, deps.mac(), deps.scale());
  // Only a drag that carries a picture is followed (the over event has no paths).
  let carrying = false;
  const stops = await Promise.all([
    deps.listen<Paths>("tauri://drag-enter", (event) => {
      carrying = (event.payload.paths ?? []).some((p) => pictureType(p) !== null);
      if (carrying && event.payload.position) handler({ type: "over", ...point(event.payload.position) });
    }),
    deps.listen<{ position: Position }>("tauri://drag-over", (event) => {
      if (carrying) handler({ type: "over", ...point(event.payload.position) });
    }),
    deps.listen("tauri://drag-leave", () => {
      carrying = false;
      handler({ type: "leave" });
    }),
    deps.listen<Paths>("tauri://drag-drop", async (event) => {
      carrying = false;
      const paths = (event.payload.paths ?? []).filter((p) => pictureType(p) !== null);
      if (paths.length === 0 || !event.payload.position) {
        handler({ type: "leave" });
        return;
      }
      const files: File[] = [];
      const refused: string[] = [];
      for (const path of paths) {
        try {
          const bytes = await deps.invoke<ArrayBuffer>("read_dropped_picture", { path });
          // Windows separates folders with a backslash, which macOS allows in a name.
          const name = path.slice(Math.max(path.lastIndexOf("/"), deps.mac() ? -1 : path.lastIndexOf("\\")) + 1);
          files.push(new File([bytes], name, { type: pictureType(path) ?? "" }));
        } catch {
          refused.push(path);
        }
      }
      handler(files.length > 0 ? { type: "dropped", ...point(event.payload.position), files } : { type: "leave" });
      if (refused.length > 0) await attachPaths(deps, draftId(), refused, handler);
    }),
  ]);
  return stopAll(stops);
}

/**
 * Files other than pictures dropped on a composer (card ux-92). Each path goes
 * to `attach_dropped_file`, which attaches the file to the draft itself, with
 * the checks of the Attach button, and reads only a path of this window's own
 * drop; every dropped file is tried, and the page receives the draft's
 * attachments and the reason for each file refused.
 */
export async function attachmentDrops(
  deps: DropDeps,
  handler: (event: AttachmentDropEvent) => void,
  draftId: () => number,
): Promise<() => void> {
  const stops = await Promise.all([
    deps.listen<Paths>("tauri://drag-enter", (event) => {
      if ((event.payload.paths ?? []).some((p) => pictureType(p) === null)) handler({ type: "over" });
    }),
    deps.listen("tauri://drag-leave", () => handler({ type: "leave" })),
    deps.listen<Paths>("tauri://drag-drop", async (event) => {
      const paths = (event.payload.paths ?? []).filter((p) => pictureType(p) === null);
      if (paths.length === 0) {
        handler({ type: "leave" });
        return;
      }
      await attachPaths(deps, draftId(), paths, handler);
    }),
  ]);
  return stopAll(stops);
}
