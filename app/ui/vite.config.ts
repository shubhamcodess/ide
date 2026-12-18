import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { defineConfig, type Plugin } from "vite";
import solid from "vite-plugin-solid";

/**
 * Development only: answers GET /__daemon with the daemon's endpoint from
 * `<DAEMON_HOME>/run/api.json` (default: the repository's `.dev-home`), and
 * only to loopback callers. The desktop shell injects the endpoint itself;
 * nothing here is part of a build.
 */
function daemonEndpoint(): Plugin {
  const home = process.env.DAEMON_HOME ?? resolve(import.meta.dirname, "../../.dev-home");
  return {
    name: "daemon-endpoint",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use("/__daemon", async (req, res) => {
        const ip = req.socket.remoteAddress ?? "";
        if (!["127.0.0.1", "::1", "::ffff:127.0.0.1"].includes(ip)) {
          res.statusCode = 403;
          res.end();
          return;
        }
        try {
          const ep = JSON.parse(await readFile(resolve(home, "run/api.json"), "utf8"));
          res.setHeader("content-type", "application/json");
          res.setHeader("cache-control", "no-store");
          res.end(JSON.stringify({ url: ep.url, token: ep.token }));
        } catch {
          res.statusCode = 503;
          res.end();
        }
      });
    },
  };
}

export default defineConfig({
  plugins: [solid(), daemonEndpoint()],
  server: { port: 5174, strictPort: true },
  build: { target: "es2022", cssMinify: true },
});
