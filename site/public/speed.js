// Plays the search recording of the home page's speed section over its picture (the last frame).
// It starts when the section is on screen, plays twice and stops on the results; the button always
// pauses and plays it. With reduced motion it waits for the button. The video is fetched only when
// the section is near, one file per visitor: phone or desktop, light or dark.
const PLAYS = 2;

function speed() {
  const video = document.querySelector(".speed-frame video");
  const button = document.querySelector(".speed-play");
  if (!video || !button) return;
  const dark = matchMedia("(prefers-color-scheme: dark)");
  const phone = matchMedia("(max-width: 720px)");
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  let plays = 0;
  let held = still.matches; // The visitor paused it, or asked for less motion.
  let near = false;
  let visible = false;

  const label = () => {
    button.textContent = !video.paused ? "Pause" : plays >= PLAYS ? "Play again" : "Play";
  };
  const load = () => {
    const file = `/speed/${phone.matches ? "phone" : "list"}-${dark.matches ? "dark" : "light"}.mp4`;
    if (video.getAttribute("src") !== file) video.src = file;
  };
  // A browser that refuses to start it leaves the picture and "Play".
  const play = () => {
    load();
    video.play().catch(label);
  };
  const resume = () => {
    if (visible && !held && plays < PLAYS) play();
  };

  video.addEventListener("play", label);
  video.addEventListener("pause", label);
  video.addEventListener("ended", () => {
    plays++;
    if (plays < PLAYS && !held) play();
    label();
  });
  button.addEventListener("click", () => {
    held = !video.paused;
    if (held) {
      video.pause();
      return;
    }
    if (plays >= PLAYS) plays = 0;
    play();
  });

  new IntersectionObserver(
    ([entry]) => {
      near = entry.isIntersecting;
      if (near && !held) {
        video.preload = "auto";
        load();
      }
    },
    { rootMargin: "300px" },
  ).observe(video);
  new IntersectionObserver(
    ([entry]) => {
      visible = entry.isIntersecting;
      if (visible) resume();
      else video.pause();
    },
    { threshold: 0.4 },
  ).observe(video);

  // Another window width or colour scheme has a recording of its own.
  const changed = () => {
    if (!video.hasAttribute("src")) return;
    video.pause();
    video.removeAttribute("src");
    video.load();
    if (near && !held) load();
    resume();
    label();
  };
  dark.addEventListener("change", changed);
  phone.addEventListener("change", changed);
  still.addEventListener("change", () => {
    if (!still.matches) return;
    held = true;
    video.pause();
  });

  label();
  button.hidden = false;
}

speed();
