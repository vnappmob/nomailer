import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { OfficeShell } from "./types";

export const shell: OfficeShell = {
  name: () => invoke("office_name"),
  open: () => invoke("office_open"),
  read: (method, args) => invoke("office_read", { method, args }),
  save: (open) => invoke("office_save", { open }),
  link: (url, text) => invoke("office_link", { url, text }),
  openLink: (url) => invoke("office_open_link", { url }),
  close: () => invoke("office_close"),
  onSheetComplete: (done) => getCurrentWebviewWindow().listen("office-sheet-complete", (e) => done(e.payload as never)),
};
