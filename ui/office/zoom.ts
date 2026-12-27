/** The size of a page or slide: it follows the window until the user picks one. */
import { onBeforeUnmount, onMounted, ref, watch } from "vue";
import { clampZoom } from "./view";

export interface Sized {
  /** The scrolling element of the package that holds the pages. */
  body: () => HTMLElement | null;
  /** The opening size in the package's percent, for a body this wide and high; null before the layout is known. */
  opening: (width: number, height: number) => number | null;
  /** What the package draws at now, in its percent, and how to change it. */
  now: () => number;
  set: (percent: number) => void;
  /** Percent shown for the package's percent, and back: a slide is at 100 % when it fits. */
  relative: boolean;
  /** The largest percent of the package. */
  most?: () => number;
}

/** CSS pixels of a point at 100 %, and the space the package leaves around a page. */
export const PX_PER_PT = 96 / 72;
export const PAD = 24;

export function useOpeningSize(o: Sized) {
  /** Until a zoom button, key or pinch changed the size. */
  const follows = ref(true);
  const size = ref({ width: 0, height: 0 });
  let mine: number | null = null;
  const base = () => o.opening(size.value.width, size.value.height);
  const unit = () => (o.relative ? (base() ?? 100) / 100 : 1);
  const put = (percent: number) => {
    mine = percent;
    o.set(percent);
  };
  const reset = () => {
    follows.value = true;
    const to = base();
    if (to) put(to);
  };

  watch(base, () => follows.value && reset(), { flush: "sync" });
  watch(o.now, (now) => {
    // A pinch or ⌘ with the wheel: the package changed the size itself.
    if (mine !== null && Math.abs(now - mine) > 1) follows.value = false;
    const most = o.most?.();
    if (most && now > most + 1) put(most);
  });
  let observer: ResizeObserver | null = null;
  onMounted(() => {
    const body = o.body();
    if (!body) return;
    const measure = () => (size.value = { width: body.clientWidth, height: body.clientHeight });
    observer = new ResizeObserver(measure);
    observer.observe(body);
    measure();
  });
  onBeforeUnmount(() => observer?.disconnect());

  return {
    percent: () => Math.round(o.now() / unit()),
    reset,
    to(percent: number) {
      follows.value = false;
      put(clampZoom(percent, o.most?.()) * unit());
    },
  };
}
