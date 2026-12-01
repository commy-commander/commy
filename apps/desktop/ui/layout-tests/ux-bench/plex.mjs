const PLEX_PAGE = /(^|\.)plex\.tv$/;

function plexPageOf(context) {
  return context.pages().find(page => {
    try {
      return PLEX_PAGE.test(new URL(page.url()).hostname);
    } catch {
      return false;
    }
  });
}

async function firstShown(page, selectors, within) {
  const until = Date.now() + within;
  for (;;) {
    for (const frame of page.frames()) {
      for (const selector of selectors) {
        const found = frame.locator(selector).first();
        if (await found.isVisible().catch(() => false)) return found;
      }
    }
    if (Date.now() > until) return null;
    await page.waitForTimeout(500);
  }
}

export function plexAccount(env = process.env) {
  return env.PLEX_EMAIL && env.PLEX_PASSWORD ? { email: env.PLEX_EMAIL, password: env.PLEX_PASSWORD } : null;
}

export async function signInOnPlexPage(context, account, within = 30000) {
  if (!account) return "no Plex account for the bench (PLEX_EMAIL and PLEX_PASSWORD)";
  const until = Date.now() + within;
  let plex = plexPageOf(context);
  while (!plex && Date.now() < until) {
    await new Promise(done => setTimeout(done, 500));
    plex = plexPageOf(context);
  }
  if (!plex) return "the Plex sign-in page never opened";
  await plex.waitForLoadState("domcontentloaded").catch(() => {});
  const withEmail = await firstShown(plex, ['button:has-text("Continue with Email")', 'a:has-text("Continue with Email")'], 8000);
  if (withEmail) await withEmail.click();
  const email = await firstShown(plex, ['input[type="email"]', 'input[name="email"]', "#email"], 15000);
  if (!email) return "the Plex sign-in page had no email field";
  await email.fill(account.email);
  let password = await firstShown(plex, ['input[type="password"]', "#password"], 3000);
  if (!password) {
    const next = await firstShown(plex, ['button:has-text("Continue")', 'button[type="submit"]'], 3000);
    if (next) await next.click();
    password = await firstShown(plex, ['input[type="password"]', "#password"], 10000);
  }
  if (!password) return "the Plex sign-in page had no password field";
  await password.fill(account.password);
  const submit = await firstShown(plex, ['button[type="submit"]', 'button:has-text("Sign In")'], 5000);
  if (!submit) return "the Plex sign-in page had no Sign In button";
  await submit.click();
  await plex.waitForTimeout(4000);
  if (!plex.isClosed()) await plex.close().catch(() => {});
  return null;
}

export async function videoPlaying(page, within = 60000) {
  return page.waitForFunction(() => [...document.querySelectorAll("video")].some(video => video.getClientRects().length && !video.paused && video.currentTime > 2 && video.readyState >= 2), null, { timeout: within, polling: 1000 }).then(() => true, () => false);
}
