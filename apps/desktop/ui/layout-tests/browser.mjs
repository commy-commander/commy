import { chromium } from "playwright";

export function launchBrowser(options = {}) {
  return chromium.launch(options);
}

export function launchProfile(folder, options = {}) {
  return chromium.launchPersistentContext(folder, options);
}
