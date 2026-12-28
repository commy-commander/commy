import test from "node:test";
import assert from "node:assert/strict";
import { accountFor, journeyArgs, journeyDetail, masksFor, parseSignIns, smokeOf, summary } from "./devices/journeys.mjs";

const stored = parseSignIns([
  "# phone test sign-ins",
  "TABLET_EMAIL=tablet@example.test",
  "TABLET_PASSWORD='p@ss word'",
  "export IPHONE_EMAIL=\"iphone@example.test\"",
  "IPHONE_PASSWORD=secret",
  "IPHONE_TOTP_SECRET=AAAAAAAAAAAAAAAA",
  "FRIEND=Dee",
].join("\n"));

test("stored phone sign-ins are read per phone and never mixed up", () => {
  assert.deepEqual(accountFor("tablet", stored), { BENCH_SIGNIN_EMAIL: "tablet@example.test", BENCH_SIGNIN_PASSWORD: "p@ss word" });
  assert.equal(accountFor("iphone", stored).BENCH_SIGNIN_TOTP_SECRET, "AAAAAAAAAAAAAAAA");
  assert.deepEqual(accountFor("iphone", {}), {});
});

test("every stored address, password and two-step secret is masked in the log, other values are not", () => {
  const masks = masksFor(stored);
  assert.equal(masks.length, 5);
  assert.ok(masks.includes("::add-mask::p@ss word"));
  assert.ok(!masks.some(line => line.includes("Dee")));
});

test("the tablet runs through adb and the iPhone through Appium on the runner's own ports with the prebuilt test driver", () => {
  const env = { DEVICE_TABLET_SERIAL: "R83", DEVICE_IPHONE_UDID: "0000", APPIUM_PORT: "4727", WDA_PORT: "8110", WDA_DERIVED_DATA: "/w", MJPEG_PORT: "9110" };
  const tablet = journeyArgs("tablet", { out: "/o", stored, env, androidPackage: "chat.commy.mobile.beta", newSince: "v1.2.5", budget: 50 });
  assert.deepEqual(tablet.slice(0, 5), ["--android", "--serial", "R83", "--package", "chat.commy.mobile.beta"]);
  assert.ok(tablet.join(" ").includes("--current auto --friend Dee --sign-in --out /o --new-since v1.2.5 --budget 50"));
  const iphone = journeyArgs("iphone", { out: "/o", stored: {}, env, iosBundle: "chat.commy.mobile.beta" }).join(" ");
  assert.match(iphone, /^--ios --real --appium http:\/\/127\.0\.0\.1:4727 --udid 0000 --bundle chat\.commy\.mobile\.beta --wda-port 8110 --wda-dir \/w --wda-bundle chat\.commy\.devices\.WebDriverAgentRunner --mjpeg-port 9110/);
  assert.ok(!iphone.includes("--new-since"));
});

test("a phone that failed its smoke check skips its journeys", () => {
  const smoke = { results: [{ device: "iphone", result: "pass" }, { device: "tablet", result: "fail" }] };
  assert.equal(smokeOf(smoke, "iphone"), "pass");
  assert.equal(smokeOf(smoke, "tablet"), "fail");
  assert.equal(smokeOf({}, "tablet"), "not run");
});

test("a missing sign-in is a warning of its own and only failed journeys fail the job", () => {
  const signIn = summary([{ device: "iphone", outcome: "sign-in needed", detail: "no stored sign-in for this phone" }, { device: "tablet", outcome: "passed", detail: "20 passed" }]);
  assert.equal(signIn.exitCode, 0);
  assert.ok(signIn.annotations[0].startsWith("::warning::sign-in needed: iphone"));
  assert.match(signIn.table, /\| tablet \| 20 passed \| passed \|/);
  assert.equal(summary([{ device: "tablet", outcome: "failed", detail: "1 failed" }], true).exitCode, 1);
  const reported = summary([{ device: "tablet", outcome: "failed", detail: "1 failed" }]);
  assert.equal(reported.exitCode, 0);
  assert.ok(reported.annotations.some(line => line.startsWith("::warning::tablet journeys failed")));
  assert.equal(summary([{ device: "tablet", outcome: "unreachable", detail: "absent" }]).exitCode, 0);
});

test("feature PRs no phone journey covers are listed once as a warning", () => {
  const report = summary([{ device: "iphone", outcome: "passed", detail: "9 passed", missing: [1031, 1012] }, { device: "tablet", outcome: "passed", detail: "13 passed", missing: [1012] }]);
  const warnings = report.annotations.filter(line => line.includes("walk them by hand"));
  assert.deepEqual(warnings, ["::warning::no phone journey covers these feature PRs, so walk them by hand: #1012, #1031"]);
  assert.equal(report.exitCode, 0);
  assert.equal(summary([{ device: "tablet", outcome: "passed", detail: "13 passed", missing: [] }]).annotations.length, 0);
});

test("a run that widened to every journey says so in its result", () => {
  assert.equal(journeyDetail({ verdict: "13 passed, 0 failed, 0 skipped", widened: true }, 0), "13 passed, 0 failed, 0 skipped (no journey for this release's PRs, so every journey ran)");
  assert.equal(journeyDetail({ verdict: "", widened: false }, 2), "exit 2");
});
