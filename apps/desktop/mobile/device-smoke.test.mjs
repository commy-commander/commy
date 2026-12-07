import test from "node:test";
import assert from "node:assert/strict";
import { verdict, healthOf } from "./devices/smoke.mjs";

test("an unreachable phone is its own result and does not fail the run", () => {
  const { lines, exitCode } = verdict([
    { device: "iphone", result: "pass" },
    { device: "tablet", result: "unreachable", reason: "absent" },
  ]);
  assert.equal(exitCode, 0);
  assert.ok(lines.includes("::warning::tablet unreachable, so it was not tested: absent"));
});

test("a phone whose app does not stay open fails the run", () => {
  const { exitCode, lines } = verdict([
    { device: "iphone", result: "fail", reason: "chat.commy.mobile.beta was not running 20 s after launch" },
    { device: "tablet", result: "not built" },
  ]);
  assert.equal(exitCode, 1);
  assert.ok(lines.some((line) => line.startsWith("::error::iphone failed")));
});

test("the health check decides which phones are tested", () => {
  const health = {
    devices: [
      { device: "iphone", state: "ok", detail: {} },
      { device: "tablet", state: "unreachable", detail: { serial: "X", adb: "absent", recovery: [] } },
    ],
  };
  assert.deepEqual(healthOf(health, "iphone"), { ok: true });
  assert.deepEqual(healthOf(health, "tablet"), { ok: false, reason: "absent" });
  assert.deepEqual(healthOf({ devices: [] }, "iphone"), { ok: false, reason: "no health check result" });
});
