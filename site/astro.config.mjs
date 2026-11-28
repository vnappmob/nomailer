// The website: the home page (src/pages/index.astro) and the docs (Starlight, under /docs/).
// Built by `npm run build` here; Cloudflare runs it through wrangler.jsonc's build command.
import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";

export default defineConfig({
  site: "https://nomailer.vnappmob.com",
  // Pages load when a link is hovered, so moving around the docs feels instant.
  // The page "Moving from Outlook" became "Migrating to nomailer" (D60); keep the old address working.
  redirects: { "/docs/moving-from-outlook/": "/docs/migrating/" },
  prefetch: { prefetchAll: true, defaultStrategy: "hover" },
  integrations: [
    starlight({
      title: "nomailer",
      description: "Docs for nomailer, an open-standards, open-source client for mail, calendar and contacts.",
      logo: { src: "./src/assets/icon.svg", alt: "nomailer" },
      favicon: "/favicon.png",
      social: [{ icon: "github", label: "GitHub", href: "https://github.com/vnappmob/nomailer" }],
      editLink: { baseUrl: "https://github.com/vnappmob/nomailer/edit/main/site/" },
      components: { Footer: "./src/components/DocsFooter.astro" },
      customCss: ["./src/styles/docs.css"],
      // The site has its own 404 page (public/404.html).
      disable404Route: true,
      sidebar: [{ label: "Docs", items: [{ autogenerate: { directory: "docs" } }] }],
      head: [{ tag: "meta", attrs: { property: "og:image", content: "https://nomailer.vnappmob.com/og.png" } }],
    }),
  ],
});
