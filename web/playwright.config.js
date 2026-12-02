import { defineConfig } from "@playwright/test";
export default defineConfig({
  testDir: "tests",
  testMatch: /.*\.spec\.js/,
  timeout: 60_000,
  use: { baseURL: "http://127.0.0.1:8123", acceptDownloads: true },
  webServer: { command: "PORT=8123 node scripts/serve.mjs", url: "http://127.0.0.1:8123/", reuseExistingServer: false },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
});
