import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { writeFileSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";

const repo = join(new URL(".", import.meta.url).pathname, "../..");
const cli = process.env.BYTEJENGA_BIN || join(repo, "target/release/bytejenga");

function watchNetwork(page) {
  const external = [];
  page.on("request", (r) => {
    const u = new URL(r.url());
    if (!["127.0.0.1", "localhost"].includes(u.hostname) && u.protocol !== "blob:" && u.protocol !== "data:") external.push(r.url());
  });
  return external;
}

async function loadTower(page) {
  await page.goto("/");
  await page.getByRole("button", { name: /Jenga Tower challenge/ }).click();
  await expect(page.locator("#status")).toContainText("Baseline verified");
}

test("run search, preview stays identical, export verifies natively", async ({ page }) => {
  const external = watchNetwork(page);
  await loadTower(page);
  await page.selectOption("#speed", "0");
  await page.getByRole("button", { name: "Start pulling" }).click();
  await expect(page.locator("#status")).toContainText("Search completed", { timeout: 30_000 });
  await expect(page.locator("#numbers")).toContainText("31,113 B");
  await expect(page.locator("#preview-note")).toContainText("byte-identical to the original");
  await expect(page.locator("#log li.accepted").first()).toBeVisible();
  await expect(page.locator("#log li.rejected").first()).toBeVisible();

  const [dl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Download PNG" }).click()]);
  const dir = mkdtempSync(join(tmpdir(), "bj-e2e-"));
  const out = join(dir, "c.png");
  await dl.saveAs(out);
  const v = execFileSync(cli, ["verify", "--original", join(repo, "fixtures/jenga-tower-metadata-heavy.png"), "--candidate", out, "--json"], { encoding: "utf8" });
  expect(JSON.parse(v).status).toBe("pass");

  const [rdl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: /Report/ }).click()]);
  const rp = join(dir, "r.jenga.json");
  await rdl.saveAs(rp);
  const rr = execFileSync(cli, ["replay", "--original", join(repo, "fixtures/jenga-tower-metadata-heavy.png"), "--manifest", rp, "--output", join(dir, "re.png"), "--json"], { encoding: "utf8" });
  expect(JSON.parse(rr).replayed).toBe(true);
  expect(external).toEqual([]);
});

test("manual removal of image data is rejected and state kept", async ({ page }) => {
  await loadTower(page);
  await page.getByRole("row", { name: /IDAT #1/ }).click();
  await page.getByRole("button", { name: "Try removing IDAT #1" }).click();
  await expect(page.locator("#status")).toContainText("rejected");
  await expect(page.locator("#numbers")).toContainText("65,662 B");
  // A removable chunk is accepted and becomes a history node; undo returns.
  await page.getByRole("row", { name: /tEXt #3/ }).click();
  await page.getByRole("button", { name: /Try removing tEXt #3/ }).click();
  await expect(page.locator("#status")).toContainText("accepted");
  await expect(page.locator("#history li")).toHaveCount(2);
  await page.keyboard.press("u");
  await expect(page.locator("#history li.head .hid")).toHaveText("#0");
});

test("cancel keeps a verified candidate; keyboard controls work", async ({ page }) => {
  await loadTower(page);
  await page.selectOption("#mode", "pure");
  await expect(page.locator("#status")).toContainText("Baseline verified");
  await page.selectOption("#speed", "25");
  await page.locator("body").press("s");
  await expect(page.locator("#log li")).toHaveCount(1);
  await page.getByRole("button", { name: "Start pulling" }).click();
  await page.waitForTimeout(800);
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.locator("#status")).toContainText("Cancelled");
  await expect(page.locator("#preview-note")).toContainText("byte-identical");
});

test("unsupported input is explained; mobile layout renders", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  await page.locator("#file").setInputFiles({ name: "x.png", mimeType: "image/png", buffer: Buffer.from("not a png at all") });
  await expect(page.locator(".error")).toContainText("strict validation");
  await page.getByRole("button", { name: /Palette/ }).click();
  await expect(page.locator("#status")).toContainText("Baseline verified");
  await expect(page.locator("#preview")).toBeVisible();
});
