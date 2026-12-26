// A hidden window draws no frames, so WebKit runs neither animation frames nor resize observers.
// The page of an Office file draws in the first and measures in the second: both on a timer here.
window.requestAnimationFrame = (draw) => setTimeout(() => draw(performance.now()), 16);
window.cancelAnimationFrame = (id) => clearTimeout(id);
window.ResizeObserver = class {
  #seen = new Map();
  #timer = 0;
  #tell;
  constructor(tell) {
    this.#tell = tell;
  }
  observe(el) {
    this.#seen.set(el, "");
    this.#timer ||= setInterval(() => this.#look(), 30);
  }
  unobserve(el) {
    this.#seen.delete(el);
  }
  disconnect() {
    this.#seen.clear();
    clearInterval(this.#timer);
    this.#timer = 0;
  }
  #look() {
    const changed = [];
    for (const [target, was] of this.#seen) {
      const contentRect = target.getBoundingClientRect();
      const now = `${contentRect.width}/${contentRect.height}`;
      if (now === was) continue;
      this.#seen.set(target, now);
      changed.push({ target, contentRect });
    }
    if (changed.length) this.#tell(changed, this);
  }
};
// The recorded answers are for this language.
Object.defineProperty(navigator, "language", { value: "en-US" });
