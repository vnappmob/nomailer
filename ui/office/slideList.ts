/**
 * Says that the package's column of small slides is a list box of slides: one Tab stop, the current
 * slide selected. The package draws plain buttons, and only those near the view.
 */
export function listSlides(root: HTMLElement, count: number) {
  const list = root.querySelector<HTMLElement>("[data-testid='slides-thumbs'] .sdv-thumb-list");
  if (!list) return;
  const set = (el: HTMLElement, name: string, value: string) => el.getAttribute(name) !== value && el.setAttribute(name, value);
  set(list, "role", "listbox");
  set(list, "aria-label", "Slides");
  for (const slide of list.querySelectorAll<HTMLElement>(".sdv-thumb")) {
    const on = slide.getAttribute("aria-current") === "true";
    set(slide, "role", "option");
    set(slide, "aria-selected", String(on));
    set(slide, "aria-setsize", String(count));
    set(slide, "aria-posinset", String(Number(slide.dataset.slide) + 1));
    set(slide, "tabindex", on ? "0" : "-1");
    // Not for an option.
    slide.removeAttribute("aria-pressed");
  }
}
