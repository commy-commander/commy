import { chromium } from "playwright";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

export const BROWSER_CHANNEL = process.env.UI_BROWSER_CHANNEL || null;

export const NO_PASSWORD_MANAGER = {
  credentials_enable_service: false,
  credentials_enable_autosignin: false,
  profile: { password_manager_enabled: false, password_manager_leak_detection: false },
  autofill: { enabled: false, profile_enabled: false, credit_card_enabled: false },
};

const channel = () => (BROWSER_CHANNEL ? { channel: BROWSER_CHANNEL } : {});

function mergeInto(target, extra) {
  for (const [key, value] of Object.entries(extra)) {
    if (value && typeof value === "object") target[key] = mergeInto(target[key] && typeof target[key] === "object" ? target[key] : {}, value);
    else target[key] = value;
  }
  return target;
}

export function turnOffPasswordManager(folder) {
  const file = join(folder, "Default", "Preferences");
  const prefs = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : {};
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, JSON.stringify(mergeInto(prefs, NO_PASSWORD_MANAGER)));
  return folder;
}

export function launchProfile(folder, options = {}) {
  return chromium.launchPersistentContext(turnOffPasswordManager(folder), { ...channel(), ...options });
}

export function launchWithOwnProfiles(launchOptions = {}) {
  const open = new Set();
  const newContext = async (contextOptions = {}) => {
    const folder = mkdtempSync(join(tmpdir(), "commy-ui-profile-"));
    const context = await launchProfile(folder, { ...launchOptions, ...contextOptions });
    const closeBrowser = context.close.bind(context);
    context.close = async options => {
      open.delete(context);
      await closeBrowser(options);
      rmSync(folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    };
    open.add(context);
    return context;
  };
  return {
    newContext,
    newPage: async (options = {}) => (await newContext(options)).newPage(),
    close: async () => { await Promise.all([...open].map(context => context.close().catch(() => {}))); },
  };
}

export function launchBrowser(options = {}) {
  return BROWSER_CHANNEL ? launchWithOwnProfiles(options) : chromium.launch(options);
}
