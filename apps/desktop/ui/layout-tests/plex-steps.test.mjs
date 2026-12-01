import test from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { plexAccount, signInOnPlexPage, videoPlaying } from "./ux-bench/plex.mjs";
import { FEATURES, runsOn } from "./ux-bench/features.mjs";
import { LAYOUTS } from "./ux-bench/layouts.mjs";

test("the Plex journeys run only with a real web client and the bench Plex account", () => {
  for (const id of ["plex-play", "plex-join-midway", "plex-sign-in-sync"]) {
    const feature = FEATURES.find(item => item.id === id);
    assert.ok(feature && !feature.manual, id);
    assert.equal(runsOn(feature, "desktop", LAYOUTS.desktop, ["web", "twin", "friend", "shared"]), false, id);
  }
  assert.equal(runsOn(FEATURES.find(item => item.id === "plex-play"), "desktop", LAYOUTS.desktop, ["web", "plex"]), true);
  assert.equal(plexAccount({}), null);
  assert.deepEqual(plexAccount({ PLEX_EMAIL: "a@b.c", PLEX_PASSWORD: "x" }), { email: "a@b.c", password: "x" });
});

test("the Plex sign-in step says what went wrong without a Plex page or account", async () => {
  const browser = await launchBrowser();
  try {
    const context = await browser.newContext();
    await context.newPage();
    assert.equal(await signInOnPlexPage(context, null), "no Plex account for the bench (PLEX_EMAIL and PLEX_PASSWORD)");
    assert.equal(await signInOnPlexPage(context, { email: "a@b.c", password: "x" }, 1000), "the Plex sign-in page never opened");
  } finally {
    await browser.close();
  }
});

test("the Plex sign-in step finds the form inside Plex's sign-in frame", async () => {
  const browser = await launchBrowser();
  try {
    const context = await browser.newContext();
    const signedIn = [];
    await context.route("https://app.plex.tv/auth/**", route => route.fulfill({ contentType: "text/html", body: '<!doctype html><title>Plex</title><iframe src="https://app.plex.tv/auth-form/" style="width:400px;height:400px;border:0"></iframe>' }));
    await context.route("https://app.plex.tv/auth-form/**", route => route.fulfill({ contentType: "text/html", body: `<!doctype html><button id="go">Continue with Email</button><form id="form" hidden><input type="email" name="email"><input type="password" name="password"><button type="submit">Sign In</button></form><script>
      go.onclick = () => { go.hidden = true; form.hidden = false; };
      form.onsubmit = e => { e.preventDefault(); parent.postMessage("signed-in:" + form.email.value, "*"); };
    </script>` }));
    const plex = await context.newPage();
    await plex.exposeFunction("sawSignIn", value => signedIn.push(value));
    await plex.addInitScript(() => window.addEventListener("message", e => window.sawSignIn && window.sawSignIn(String(e.data))));
    await plex.goto("https://app.plex.tv/auth/#?code=bench");
    assert.equal(await signInOnPlexPage(context, { email: "bench@example.com", password: "x" }, 5000), null);
    assert.deepEqual(signedIn, ["signed-in:bench@example.com"]);
  } finally {
    await browser.close();
  }
});

test("a video counts as playing only once it has moved past two seconds", async () => {
  const browser = await launchBrowser();
  try {
    const page = await browser.newPage();
    await page.setContent('<video muted></video>');
    assert.equal(await videoPlaying(page, 1500), false);
    await page.evaluate(() => {
      const video = document.querySelector("video");
      Object.defineProperty(video, "paused", { get: () => false });
      Object.defineProperty(video, "currentTime", { get: () => 3 });
      Object.defineProperty(video, "readyState", { get: () => 4 });
      video.style.cssText = "display:block;width:10px;height:10px";
    });
    assert.equal(await videoPlaying(page, 3000), true);
  } finally {
    await browser.close();
  }
});
