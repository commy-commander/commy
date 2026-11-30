import { chromium } from "playwright";

export const BROWSER_CHANNEL = process.env.UI_BROWSER_CHANNEL || null;

const channel = () => (BROWSER_CHANNEL ? { channel: BROWSER_CHANNEL } : {});

export function launchBrowser(options = {}) {
  return chromium.launch({ ...channel(), ...options });
}

export function launchProfile(folder, options = {}) {
  return chromium.launchPersistentContext(folder, { ...channel(), ...options });
}
