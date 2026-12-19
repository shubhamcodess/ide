import { defineConfig, devices } from "@playwright/test";

/** Smoke tests against browser mode: the dev server on its own port. */
export default defineConfig({
  testDir: "e2e",
  timeout: 30_000,
  use: { baseURL: "http://localhost:5179", ...devices["Desktop Chrome"], viewport: { width: 1400, height: 860 } },
  webServer: {
    command: "npx vite --port 5179 --strictPort --bypass-lock",
    url: "http://localhost:5179",
    reuseExistingServer: false,
    timeout: 60_000,
  },
});
