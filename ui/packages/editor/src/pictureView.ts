/**
 * The composer's picture with resize handles (card ux-94, D93; screen
 * `cmp-picture-size`). A node view over the shared `Picture` node: selecting
 * the picture shows eight handles and a size label; dragging a handle sets the
 * `width` and `height` attributes, keeping the proportions. The signature
 * editor keeps the plain picture.
 */

import { NodeSelection } from "@tiptap/pm/state";
import { dragSize, HANDLES, pictureLabel, type Handle, type PictureSize } from "./composerFormat.ts";
import { DATA_PICTURE, Picture } from "./extensions.ts";
import { originalAddress } from "./originalPictures.ts";

/** The natural size of a loaded picture; its shown size until it has loaded. */
export function naturalSize(img: HTMLImageElement): PictureSize {
  return img.naturalWidth > 0 ? { width: img.naturalWidth, height: img.naturalHeight } : { width: img.clientWidth, height: img.clientHeight };
}

/**
 * The box in place of a remote picture of the original that may not be loaded
 * (card ux-134, D115): the size the picture declares, no resize handles.
 */
function blockedBox(attrs: Record<string, unknown>): HTMLElement {
  const box = document.createElement("span");
  box.className = "nm-picture-blocked";
  const size = (key: string) => (typeof attrs[key] === "number" ? (attrs[key] as number) : null);
  const width = size("width");
  const height = size("height");
  if (width !== null) box.style.width = `${width}px`;
  if (height !== null) box.style.height = `${height}px`;
  else if (width !== null && width < 34) box.style.height = `${width}px`;
  // The words do not fit a box this small; its label still says them.
  if ((width ?? 132) >= 80 && (height ?? 34) >= 16) box.textContent = "image blocked";
  const alt = typeof attrs["alt"] === "string" ? attrs["alt"].trim() : "";
  box.setAttribute("role", "img");
  box.setAttribute("aria-label", alt === "" ? "Image blocked" : `Image blocked: ${alt}`);
  if (alt !== "") box.title = alt;
  return box;
}

export interface ResizablePictureOptions {
  /** Load the remote pictures of the original; otherwise a box shows and nothing is requested. */
  remotePictures: boolean;
}

export const ResizablePicture = Picture.extend<ResizablePictureOptions>({
  addOptions() {
    return { remotePictures: false };
  },
  addNodeView() {
    const remotePictures = this.options.remotePictures;
    return ({ node: initial, getPos, editor }) => {
      if (initial.attrs["original"] && !remotePictures) {
        let node = initial;
        const dom = document.createElement("span");
        dom.className = "nm-picture";
        dom.append(blockedBox(node.attrs));
        return {
          dom,
          update(next) {
            if (next.type !== node.type || !next.attrs["original"]) return false;
            node = next;
            dom.replaceChildren(blockedBox(node.attrs));
            return true;
          },
          selectNode: () => dom.classList.add("selected"),
          deselectNode: () => dom.classList.remove("selected"),
          ignoreMutation: () => true,
        };
      }
      let node = initial;
      const dom = document.createElement("span");
      dom.className = "nm-picture";
      const img = document.createElement("img");
      img.draggable = false;
      const label = document.createElement("span");
      label.className = "nm-picture-size";
      label.setAttribute("aria-hidden", "true");
      dom.append(img, label);

      const shown = (): PictureSize => ({ width: Math.round(img.clientWidth), height: Math.round(img.clientHeight) });
      const showLabel = (size: PictureSize = shown()) => {
        label.textContent = pictureLabel(size, naturalSize(img));
      };

      function render() {
        const src = String(node.attrs["src"] ?? "");
        const original = remotePictures ? originalAddress((node.attrs["original"] as string | null) ?? null) : null;
        // Only data: pictures and the original's own enter the editor (the
        // node's parse rules); the latter are fetched only when allowed (D115).
        if (DATA_PICTURE.test(src)) img.src = src;
        else if (original) {
          img.referrerPolicy = "no-referrer";
          if (img.getAttribute("src") !== original) img.src = original;
        }
        else img.removeAttribute("src");
        const alt = node.attrs["alt"];
        if (typeof alt === "string") img.alt = alt;
        else img.removeAttribute("alt");
        for (const key of ["width", "height"] as const) {
          const value = node.attrs[key];
          if (typeof value === "number") img.setAttribute(key, String(value));
          else img.removeAttribute(key);
        }
        img.style.width = "";
        img.style.height = "";
      }
      render();
      img.addEventListener("load", () => {
        if (dom.classList.contains("selected")) showLabel();
      });

      for (const handle of HANDLES) {
        const el = document.createElement("span");
        el.className = "nm-picture-handle";
        el.dataset["handle"] = handle;
        el.setAttribute("aria-hidden", "true");
        el.addEventListener("pointerdown", (e) => startDrag(e, handle, el));
        dom.append(el);
      }

      function startDrag(e: PointerEvent, handle: Handle, el: HTMLElement) {
        if (e.button !== 0 || !editor.isEditable) return;
        e.preventDefault();
        e.stopPropagation();
        const start = shown();
        const natural = naturalSize(img);
        const x0 = e.clientX;
        const y0 = e.clientY;
        let size = start;
        el.setPointerCapture(e.pointerId);
        dom.classList.add("resizing");
        const move = (m: PointerEvent) => {
          size = dragSize(handle, start, natural, m.clientX - x0, m.clientY - y0);
          img.style.width = `${size.width}px`;
          img.style.height = `${size.height}px`;
          showLabel(size);
        };
        const end = () => {
          el.removeEventListener("pointermove", move);
          el.removeEventListener("pointerup", end);
          el.removeEventListener("pointercancel", end);
          dom.classList.remove("resizing");
          const pos = getPos();
          if (typeof pos !== "number") return;
          if (size.width === start.width && size.height === start.height) return;
          const tr = editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, width: size.width, height: size.height });
          tr.setSelection(NodeSelection.create(tr.doc, pos));
          editor.view.dispatch(tr);
        };
        el.addEventListener("pointermove", move);
        el.addEventListener("pointerup", end);
        el.addEventListener("pointercancel", end);
      }

      return {
        dom,
        update(next) {
          if (next.type !== node.type || (next.attrs["original"] && !remotePictures)) return false;
          node = next;
          render();
          if (dom.classList.contains("selected")) showLabel();
          return true;
        },
        selectNode() {
          dom.classList.add("selected");
          showLabel();
        },
        deselectNode() {
          dom.classList.remove("selected");
        },
        // The handles take their own pointer events; the editor must not start a selection or a drag from them.
        stopEvent(event) {
          return event.target instanceof HTMLElement && event.target.classList.contains("nm-picture-handle");
        },
        ignoreMutation() {
          return true;
        },
      };
    };
  },
});
