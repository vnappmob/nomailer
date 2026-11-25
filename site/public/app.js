// Picks the right installer for the visitor's system from the latest *published* GitHub release,
// by file extension. Drafts and pre-releases are not returned by this API, so an unfinished
// release never shows up here. Also: the version in the hero badge.
// If the repository is renamed, update REPO (and docs: "Website" in the release notes).
const REPO = "vnappmob/nomailer";
const RELEASES = `https://github.com/${REPO}/releases/latest`;

// Windows and Linux builds are previews: they are built and packaged, but less tested than macOS.
const OSES = {
  mac: { name: "macOS", preview: false, patterns: [/universal\.dmg$/i, /aarch64\.dmg$/i, /\.dmg$/i] },
  windows: { name: "Windows", preview: true, patterns: [/-setup\.exe$/i, /\.msi$/i] },
  linux: { name: "Linux", preview: true, patterns: [/\.AppImage$/i, /\.deb$/i, /\.rpm$/i] },
};

function detectOS() {
  const p = (navigator.userAgentData?.platform || navigator.platform || navigator.userAgent).toLowerCase();
  if (p.includes("mac")) return "mac";
  if (p.includes("win")) return "windows";
  if (p.includes("linux") || p.includes("x11")) return "linux";
  return null;
}

const pick = (assets, os) => {
  for (const re of OSES[os].patterns) {
    const a = assets.find((x) => re.test(x.name));
    if (a) return a;
  }
  return null;
};
const mb = (n) => `${(n / 1048576).toFixed(0)} MB`;
const label = (os) => (OSES[os].preview ? `${OSES[os].name} (preview)` : OSES[os].name);

function link(href, text) {
  const a = document.createElement("a");
  a.href = href;
  a.textContent = text;
  return a;
}

async function main() {
  const os = detectOS();
  const button = document.getElementById("dl-main");
  const title = document.getElementById("dl-label");
  const meta = document.getElementById("dl-meta");
  const other = document.getElementById("dl-other");
  if (!button) return;
  if (os) title.textContent = `Download for ${label(os)}`;

  let release;
  try {
    const r = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
      headers: { Accept: "application/vnd.github+json" },
    });
    if (!r.ok) throw new Error(String(r.status));
    release = await r.json();
  } catch {
    // No published release yet, or rate-limited: keep the button pointing at the Releases page.
    meta.textContent = "See all releases on GitHub";
    return;
  }

  const badge = document.getElementById("ver-badge");
  if (badge && release.tag_name) {
    const v = document.createElement("span");
    v.className = "ver";
    v.textContent = ` · ${release.tag_name}`;
    badge.append(v);
  }

  const assets = release.assets || [];
  const mine = os && pick(assets, os);
  if (mine) {
    button.href = mine.browser_download_url;
    meta.textContent = `${release.tag_name} · ${mine.name.split(".").pop().toUpperCase()} · ${mb(mine.size)}`;
  } else {
    button.href = RELEASES;
    meta.textContent = `${release.tag_name} · all platforms`;
  }

  const links = Object.keys(OSES)
    .filter((k) => k !== os)
    .map((k) => {
      const a = pick(assets, k);
      return a ? link(a.browser_download_url, label(k)) : null;
    })
    .filter(Boolean);
  other.replaceChildren();
  if (links.length) {
    other.append("Also for ");
    links.forEach((a, i) => other.append(...(i ? [" · ", a] : [a])));
    other.append(" · ");
  }
  other.append(link(RELEASES, "All downloads"));
}

main();
