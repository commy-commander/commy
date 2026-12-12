import test from "node:test";
import assert from "node:assert/strict";
import { LAYOUTS, withBrowser, openLayout } from "./sweep.mjs";

const RATE = 48000;
const SURROUND = ["left", "right", "center", "low", "back left", "back right"];

function speakersHearing(page, speaker) {
  return page.evaluate(async ({ rate, speaker }) => {
    const context = new OfflineAudioContext(2, rate, rate);
    await context.audioWorklet.addModule(WATCH_SOUND_WORKLET);
    const surround = context.createBuffer(6, rate, rate);
    const line = surround.getChannelData(speaker);
    for (let i = 0; i < line.length; i++) line[i] = 0.5 * Math.sin(2 * Math.PI * 440 * i / rate);
    const source = context.createBufferSource();
    source.buffer = surround;
    source.connect(watchSoundTapNode(context)).connect(context.destination);
    source.start();
    const heard = await context.startRendering();
    return [0, 1].map(channel => {
      const samples = heard.getChannelData(channel);
      let power = 0;
      for (const sample of samples) power += sample * sample;
      return Math.sqrt(power / samples.length);
    });
  }, { rate: RATE, speaker });
}

test("a movie in 5.1 surround keeps its voices, music and back speakers when the sound tap plays it on two speakers", async () => {
  await withBrowser(async (browser, url) => {
    const page = await openLayout(browser, url, LAYOUTS.desktop, "moviechannel");
    for (const [speaker, name] of SURROUND.entries()) {
      if (name === "low") continue;
      const [left, right] = await speakersHearing(page, speaker);
      assert.ok(Math.max(left, right) > 0.1, `the ${name} speaker is heard: left ${left.toFixed(3)} right ${right.toFixed(3)}`);
    }
    assert.deepEqual(page.uiErrors, []);
  });
});
