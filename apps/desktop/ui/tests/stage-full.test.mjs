import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8");
const capability = JSON.parse(read("../../src-tauri/capabilities/default.json"));
const app = read("../scripts/app.js");
const css = read("../styles/studio.css");
const DESK = 'html[data-look="studio"]:not([data-fit="slim"])';

test("the desktop window follows the page into full screen, so a stream or video fills the monitor on Windows", () => {
  assert.ok(capability.permissions.includes("core:window:allow-set-fullscreen"));
  assert.match(app, /setFullscreen\(Boolean\(document\.fullscreenElement\)\)/);
  assert.match(app, /if \(WINDOW_FOLLOWS_FULLSCREEN\) document\.addEventListener\("fullscreenchange", windowFollowsFullscreen\);/);
});

test("a stream you watch in the voice room has a full screen key beside Back to the grid", () => {
  assert.match(app, /voiceRoomTileKey\("sq vr-fill", t\("ui\.full-screen"\), "maximize", "", \(\) => \(stageFullOn\(\) \? leaveStageFull\(\) : enterStageFull\(\)\)\),\n    voiceRoomTileKey\("sq vr-big"/);
  assert.match(app, /function closeStage\(\{ keepFocus = false \} = \{\}\) \{\n  state\.stageMode = null;\n  leaveStageFull\(\);/);
  assert.match(app, /function stripVoiceRoomStage\(\) \{\n  leaveStageFull\(\);/);
});

test("the full screen stream fills the screen and the voice bar rises when the pointer nears the bottom", () => {
  assert.ok(css.includes(`${DESK} #app.stage-full .vr-grid .stage {\n  position: fixed;\n  inset: 0 !important;`));
  assert.ok(css.includes(`${DESK} #app.stage-full.stage-dock-up .vr-grid .stage { padding-bottom: 112px; }`));
  assert.ok(css.includes(`${DESK} #app.stage-full .vr-grid .stage-view .stage-frame { width: 100%; height: 100%; }`));
  assert.ok(css.includes(`${DESK} #app.stage-full:not(.stage-dock-up) .voice-panel { opacity: 0; transform: translateY(24px); pointer-events: none; }`));
  assert.match(app, /liftDock\(onKeys \|\| activityDockWanted\(event\), stageFull, "stage-dock-up"\);/);
  assert.match(app, /if \(activityFullOn\(\)\) liftDock\(activityDockWanted\(event\), activityUi\.full, "activity-dock-up"\);/);
});
