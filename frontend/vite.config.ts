// Ergon v0.50 frontend build: React + Tailwind 4 + House Frontend v2.0 (8/8 libraries).
// Emits a slim embedded shell at ../assets/index.html plus lazy-loaded /chunks/* assets;
// VITE_WEB_STANDALONE=1 inlines everything into dist/ergon-web.html.
import fs from "node:fs";
import path from "node:path";
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const root = import.meta.dirname;
const isStandaloneWeb = process.env.VITE_WEB_STANDALONE === "1";

function ergonBoot(): Plugin {
  const VIRTUAL_BOOT = "\0ergon-boot";
  return {
    name: "ergon-boot",
    enforce: "pre",
    resolveId(id) {
      if (id === "virtual:ergon-boot") return VIRTUAL_BOOT;
      return null;
    },
    load(id) {
      if (id !== VIRTUAL_BOOT) return null;
      if (isStandaloneWeb) {
        return `export { installBrowserEngine } from "@/lib/webEngine";`;
      }
      return `export async function installBrowserEngine() {}`;
    },
  };
}

function singleFile(): Plugin {
  return {
    name: "single-file",
    enforce: "post",
    closeBundle() {
      const dist = path.resolve(root, "dist");
      let html = fs.readFileSync(path.join(dist, "index.html"), "utf8");
      html = html.replace(/<script[^>]*src="([^"]+)"[^>]*><\/script>/g, (_m, src) => {
        const rel = src.replace(/^\/?\.?\//, "");
        const js = fs
          .readFileSync(path.join(dist, rel), "utf8")
          .replace(/(["'])(?:\.\.?\/)+chunks\//g, "$1/chunks/")
          .replace(/<\/script/gi, "<\\/script");
        return `<script type="module">${js}</script>`;
      });
      html = html.replace(/<link[^>]*rel="stylesheet"[^>]*href="([^"]+)"[^>]*>/g, (_m, href) => {
        const rel = href.replace(/^\/?\.?\//, "");
        const css = fs.readFileSync(path.join(dist, rel), "utf8");
        return `<style>${css}</style>`;
      });
      html = html
        .replace(/--tw-ring-offset-color:#fff/g, "--tw-ring-offset-color:var(--surface)")
        .replace(/(-apple-system|BlinkMacSystemFont|"Segoe UI"|Roboto|"Helvetica Neue"|"Noto Sans"),\s*/gi, "");
      const webOut = process.env.ERGON_WEB_OUT || (isStandaloneWeb ? path.resolve(root, "dist/ergon-web.html") : "");
      if (webOut) {
        fs.mkdirSync(path.dirname(webOut), { recursive: true });
        fs.writeFileSync(webOut, html);
        console.log(`standalone web app: ${webOut} (${(html.length / 1024).toFixed(0)} kB)`);
      } else {
        const out = path.resolve(root, "../assets/index.html");
        const chunksSrc = path.join(dist, "chunks");
        const chunksDest = path.resolve(root, "../assets/chunks");
        fs.rmSync(chunksDest, { recursive: true, force: true });
        fs.mkdirSync(chunksDest, { recursive: true });
        let chunkCount = 0;
        if (fs.existsSync(chunksSrc)) {
          for (const name of fs.readdirSync(chunksSrc)) {
            const srcPath = path.join(chunksSrc, name);
            if (name.endsWith(".js")) {
              const code = fs.readFileSync(srcPath, "utf8");
              if (/index-[A-Za-z0-9_-]+\.js|"\.\.\/index-|'\.\.\/index-/.test(code)) {
                throw new Error(`Chunk ${name} back-imports the inlined entry script; extract shared modules into chunks/shared.`);
              }
            }
            fs.copyFileSync(srcPath, path.join(chunksDest, name));
            chunkCount += 1;
          }
        }
        fs.writeFileSync(out, html);
        console.log(`single shell: ${out} (${(html.length / 1024).toFixed(0)} kB) + ${chunkCount} embedded chunks`);
      }
    },
  };
}

type ModuleInfoOf = (id: string) => { isEntry: boolean; importers: readonly string[] } | null;
const SHARED_DIRS = ["/node_modules/", "/src/components/", "/src/cards/", "/src/lib/", "/src/utils/", "/src/hooks/", "/src/chrome/", "/src/state/"];
const SHARED_FILES = ["/src/parts.tsx", "/src/motion.ts", "/src/shell/ErgonLogo.tsx"];

function memoWalk(test: (id: string, info: ModuleInfoOf, walk: (i: string) => boolean) => boolean) {
  const memo = new Map<string, boolean>();
  return function walk(id: string, info: ModuleInfoOf, path = new Set<string>()): boolean {
    const known = memo.get(id);
    if (known !== undefined) return known;
    if (path.has(id)) return false;
    path.add(id);
    const result = test(id, info, (i) => walk(i, info, path));
    path.delete(id);
    if (path.size === 0 || result) memo.set(id, result);
    return result;
  };
}

/** Reached from the entry through static imports only. */
const staticallyLoaded = memoWalk((id, info, walk) => {
  const m = info(id);
  return !!m && (m.isEntry || m.importers.some(walk));
});

/** The shared chunk may not import the inlined entry, so anything that it or
 *  a lazy chunk imports goes into it too. */
const inSharedChunk = memoWalk((id, info, walk) => {
  const m = info(id);
  if (!m || m.isEntry) return false;
  const n = id.replaceAll("\\", "/");
  if (SHARED_DIRS.some((d) => n.includes(d)) || SHARED_FILES.some((f) => n.endsWith(f))) return true;
  return m.importers.some((i) => !staticallyLoaded(i, info) || walk(i));
});

export default defineConfig({
  plugins: [ergonBoot(), react(), tailwindcss(), singleFile()],
  resolve: {
    alias: {
      "@": path.resolve(root, "src"),
    },
  },
  base: isStandaloneWeb ? "./" : "/",
  build: {
    target: "es2023",
    assetsInlineLimit: isStandaloneWeb ? 100_000_000 : 0,
    cssCodeSplit: false,
    chunkSizeWarningLimit: 4000,
    modulePreload: false,
    rollupOptions: isStandaloneWeb
      ? { output: { codeSplitting: false } }
      : {
          output: {
            entryFileNames: "index-[hash].js",
            chunkFileNames: "chunks/[name]-[hash].js",
            assetFileNames: "chunks/[name]-[hash][extname]",
            manualChunks(id, { getModuleInfo }) {
              // Code only lazy views use stays in their own chunks.
              if (!staticallyLoaded(id, getModuleInfo)) return undefined;
              if (inSharedChunk(id, getModuleInfo)) return "shared";
            },
          },
        },
  },
  server: {
    fs: { allow: [path.resolve(root, "..")] },
    proxy: process.env.API_PORT
      ? {
          "/api": {
            target: `http://127.0.0.1:${process.env.API_PORT}`,
            changeOrigin: true,
            headers: { Origin: `http://127.0.0.1:${process.env.API_PORT}` },
          },
        }
      : undefined,
  },
});
