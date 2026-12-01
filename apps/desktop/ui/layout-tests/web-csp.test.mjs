import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { contentSecurityPolicy } from "../../../web/shell.mjs";

test("the web client's page policy lets a picked picture be read for upload", async () => {
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage();
    await page.setContent(`<!doctype html><html><head><meta http-equiv="Content-Security-Policy" content="${contentSecurityPolicy(["https://relay.commy.chat:8443"])}"></head><body></body></html>`);
    const read = await page.evaluate(async () => {
      try {
        const blob = await (await fetch("data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")).blob();
        return blob.size;
      } catch (error) {
        return String(error);
      }
    });
    assert.equal(read, 70);
  } finally {
    await browser.close();
  }
});
