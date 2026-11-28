import assert from "node:assert/strict";
import test from "node:test";
import { signInStart } from "../pages/src/loaders.js";

const query = (text) => new URLSearchParams(text);

test("an app's forgot password link opens the reset form with the typed email", () => {
  assert.deepEqual(signInStart(query("mode=forgot&email=ana%40example.test"), { passwordReset: true }), { startMode: "forgot", startEmail: "ana@example.test" });
});

test("without reset emails the page signs in as usual", () => {
  assert.equal(signInStart(query("mode=forgot"), { passwordReset: false }).startMode, "signin");
  assert.equal(signInStart(query(""), { passwordReset: true }).startMode, "signin");
});

test("only something shaped like an email is filled in", () => {
  assert.equal(signInStart(query("email=nobody"), { passwordReset: true }).startEmail, "");
  assert.equal(signInStart(query(`email=${"a".repeat(250)}%40b.cd`), { passwordReset: true }).startEmail, "");
});
