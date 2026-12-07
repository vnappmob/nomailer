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

/** The natural size of a loaded picture; its shown size until it has loaded. */
export function naturalSize(img: HTMLImageElement): PictureSize {
  return img.naturalWidth > 0 ? { width: img.naturalWidth, height: img.naturalHeight } : { width: img.clientWidth, height: img.clientHeight };
}

export const ResizablePicture = Picture.extend({
  addNodeView() {
    return ({ node: initial, getPos, editor }) => {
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
        // Only data: pictures enter the editor (the node's parse rule); nothing is ever fetched.
        if (DATA_PICTURE.test(src)) img.src = src;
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
          if (next.type !== node.type) return false;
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
