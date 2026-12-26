import { defineConfig, type ProxyOptions } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import vue from "@vitejs/plugin-vue";

// The config runs in Node.js; the UI's type settings do not include Node's
// globals, so the environment is read through `globalThis`.
const env = (globalThis as unknown as { process: { env: Record<string, string | undefined> } })
  .process.env;

/**
 * Development proxy for the web build (architecture document, "P4: web shell
 * foundation"): the JMAP paths of the server named by NOMAILER_WEB_PROXY are
 * served from the page's own origin, so the browser needs no CORS. With
 * NOMAILER_WEB_PROXY_USER and NOMAILER_WEB_PROXY_PASSWORD set, the proxy sets
 * the Authorization header itself, so no real password is typed into the
 * browser during automated checks. Nothing here is used by a build.
 */
function jmapProxy(): Record<string, ProxyOptions> | undefined {
  const target = env.NOMAILER_WEB_PROXY;
  if (!target) return undefined;
  const user = env.NOMAILER_WEB_PROXY_USER;
  const password = env.NOMAILER_WEB_PROXY_PASSWORD;
  const options: ProxyOptions = {
    target,
    changeOrigin: true,
    // Redirects from the server point back at the page's origin.
    autoRewrite: true,
    protocolRewrite: "http",
    headers: user && password ? { authorization: `Basic ${btoa(`${user}:${password}`)}` } : {},
  };
  // The sign-in endpoints go through the same proxy, without the test
  // account's Authorization header, so the page needs no CORS for them.
  const open: ProxyOptions = { ...options, headers: {} };
  return {
    "/.well-known/jmap": options,
    "/jmap": options,
    "/.well-known/oauth-authorization-server": open,
    "/auth": open,
  };
}

// `--mode web` builds the browser shell; the default mode builds the UI for
// the desktop shell. `$shell` picks the bridge, so each bundle contains one.
// `--mode e2e` is the desktop UI with the stub bridge, for the end-to-end
// tests in `e2e/` ("Test automation" in docs/02-architecture.md).
export default defineConfig(({ mode }) => {
  const web = mode === "web";
  const e2e = mode === "e2e";
  return {
    // Vue only for the window of Office files (`office/`, card ux-142): its
    // packages are Vue components. The other pages never load it.
    plugins: [svelte(), vue()],
    // The server whose sign-in page the web build uses: in development the
    // one behind the proxy, in production (empty) the one serving the page.
    define: {
      __NOMAILER_OAUTH_ISSUER__: JSON.stringify(web ? (env.NOMAILER_WEB_PROXY ?? "") : ""),
      __NOMAILER_OAUTH_CLIENT_ID__: JSON.stringify(env.NOMAILER_OAUTH_CLIENT_ID ?? "nomailer-web"),
    },
    resolve: {
      // Paths starting with "/" are relative to the UI's root folder.
      alias: {
        $shell: web ? "/src/bridge/web.ts" : e2e ? "/src/bridge/stub.ts" : "/src/bridge/native.ts",
        // The bridge of the window of Office files, which has one of its own.
        $office: e2e ? "/office/shell/stub.ts" : "/office/shell/native.ts",
        // Produced by scripts/build-web.sh; not committed.
        "nomailer-wasm": "/wasm-pkg/nomailer_wasm.js",
      },
    },
    // This package ships its sources; bundled beforehand, some of its modules
    // would exist twice in the development server.
    optimizeDeps: { exclude: ["amba-office-vue"] },
    // The desktop shell loads the UI from a fixed port in development; the
    // server listens on the loopback interface only.
    server: {
      port: 5173,
      strictPort: true,
      // OAuth servers accept http redirects only to a loopback address, not to
      // "localhost", so the web build is opened at http://127.0.0.1:5173.
      host: web ? "127.0.0.1" : "localhost",
      proxy: web ? jmapProxy() : undefined,
    },
    build: {
      target: "es2022",
      outDir: web ? "dist-web" : e2e ? "dist-e2e" : "dist",
      // The web client has no reader for Office files.
      rollupOptions: web ? {} : { input: ["index.html", "office.html"] },
    },
  };
});
