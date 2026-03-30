import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { request as httpRequest } from "node:http";
import type { IncomingMessage, ServerResponse } from "node:http";

const host = process.env.TAURI_DEV_HOST;
const EXAM_TARGET = "http://localhost:3000";

export default defineConfig(async () => ({
  plugins: [
    svelte(),
    {
      name: "exam-proxy",
      configureServer(server) {
        // PRE-middleware: runs BEFORE Vite's internal middleware.
        // Proxies everything to the exam server except Vite's own routes.
        server.middlewares.use(
          (req: IncomingMessage, res: ServerResponse, next: () => void) => {
            const url = req.url || "/";

            // Let Vite handle its own routes
            if (
              url === "/" ||
              url === "/index.html" ||
              url.startsWith("/@") ||
              url.startsWith("/src/") ||
              url.startsWith("/node_modules/") ||
              url.startsWith("/__vite")
            ) {
              return next();
            }

            console.log(`[exam-proxy] ${req.method} ${url}`);

            // Build clean headers — look like a normal browser request,
            // strip iframe/sec-fetch headers that may trigger 404 on the target
            const headers: Record<string, string> = {
              host: "localhost:3000",
              accept:
                req.headers.accept ||
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
              "accept-language":
                req.headers["accept-language"] || "fr-FR,fr;q=0.9,en;q=0.5",
              "accept-encoding":
                (req.headers["accept-encoding"] as string) ||
                "gzip, deflate, br",
              "user-agent":
                (req.headers["user-agent"] as string) ||
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
              connection: "keep-alive",
            };
            // Forward cookies & content headers if present
            if (req.headers.cookie)
              headers.cookie = req.headers.cookie as string;
            if (req.headers["content-type"])
              headers["content-type"] = req.headers["content-type"] as string;
            if (req.headers["content-length"])
              headers["content-length"] = req.headers[
                "content-length"
              ] as string;

            const proxyReq = httpRequest(
              `${EXAM_TARGET}${url}`,
              { method: req.method, headers },
              (proxyRes) => {
                console.log(`[exam-proxy] ${proxyRes.statusCode} ${url}`);

                // Copy response headers, strip frame-blocking headers
                const rHeaders = { ...proxyRes.headers };
                delete rHeaders["x-frame-options"];
                delete rHeaders["content-security-policy"];
                delete rHeaders["content-security-policy-report-only"];

                res.writeHead(proxyRes.statusCode || 502, rHeaders);
                proxyRes.pipe(res);
              }
            );
            proxyReq.on("error", (err) => {
              console.log(`[exam-proxy] ERROR ${err.message} for ${url}`);
              next();
            });
            req.pipe(proxyReq);
          }
        );
        // No return → PRE-middleware (before Vite internals)
      },
    },
  ],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));
