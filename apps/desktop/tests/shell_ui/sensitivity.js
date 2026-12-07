// The Sensitivity bar of the reading pane (card ux-97, D96): its text and
// background as WebKit computes them, in the light and the dark theme, and
// their WCAG 2 contrast. `color-mix()` computes to `color(srgb r g b)`.
const channels = (c) => {
  const scale = c.startsWith("color(") ? 1 : 255;
  return (c.replace(/^color\(srgb/, "").match(/[\d.]+/g) || []).slice(0, 3).map((v) => Number(v) / scale);
};
const lum = (c) => {
  const [r, g, b] = channels(c).map((s) => (s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return Math.round(((hi + 0.05) / (lo + 0.05)) * 100) / 100;
};
const root = document.documentElement;
const before = root.getAttribute("data-theme");
const out = {};
const levels = [["personal", "Personal"], ["private", "Private"], ["confidential", "Confidential"]];
for (let i = 0; i < levels.length; i++) {
  const [level, name] = levels[i];
  window.__nomailerStubSensitivity = level;
  (await qa.wait(() => qa.all("button.row")[i], `row ${i}`)).click();
  const bar = await qa.wait(
    () => qa.q(`[role="note"][aria-label="Sensitivity: ${name}"]`),
    `the ${name} bar`,
  );
  for (const theme of ["light", "dark"]) {
    root.setAttribute("data-theme", theme);
    const s = getComputedStyle(bar);
    const tag = getComputedStyle(bar.querySelector(".level"));
    const r = ratio(s.color, s.backgroundColor);
    out[`${level}-${theme}`] = { text: r, tag: ratio(tag.color, tag.backgroundColor === "rgba(0, 0, 0, 0)" ? s.backgroundColor : tag.backgroundColor) };
    qa.expect(r >= 4.5, `${name} in ${theme}: ${s.color} on ${s.backgroundColor} is ${r}:1`);
    qa.expect(s.borderTopWidth === "0px" && s.borderLeftWidth === "4px", `${name} border ${s.borderTopWidth}/${s.borderLeftWidth}`);
  }
  if (before === null) root.removeAttribute("data-theme");
  else root.setAttribute("data-theme", before);
}
return out;
