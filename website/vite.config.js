import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const INSTALL_SH_PATH = path.resolve(__dirname, "../install.sh");

const isolationHeaders = {
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Embedder-Policy": "require-corp",
};

function installScriptPlugin() {
  const handleInstall = (req, res, next) => {
    const pathname = (req.url || "").split("?")[0];
    if (pathname === "/install" || pathname === "/install.sh") {
      const script = fs.readFileSync(INSTALL_SH_PATH, "utf8");
      res.statusCode = 200;
      res.setHeader("Content-Type", "text/plain; charset=utf-8");
      res.setHeader("Cache-Control", "no-cache");
      res.end(script);
      return;
    }
    next();
  };

  return {
    name: "flyline-install-script",
    configureServer(server) {
      server.middlewares.use(handleInstall);
    },
    configurePreviewServer(server) {
      server.middlewares.use(handleInstall);
    },
    generateBundle() {
      const source = fs.readFileSync(INSTALL_SH_PATH, "utf8");
      this.emitFile({
        type: "asset",
        fileName: "install",
        source,
      });
    },
  };
}

export default defineConfig({
  plugins: [installScriptPlugin()],
  optimizeDeps: {
    exclude: ["unkernel"],
  },
  server: {
    port: 5173,
    headers: isolationHeaders,
  },
  preview: {
    port: 4173,
    headers: isolationHeaders,
  },
  build: {
    target: "esnext",
  },
});
