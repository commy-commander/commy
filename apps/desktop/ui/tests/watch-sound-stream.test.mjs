import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { clicksAac, clicksOpus } from "./watch-sound-clips.mjs";

const require = createRequire(import.meta.url);
const {
  WATCH_STREAM_RATE, WATCH_STREAM_LEAD_MS, WATCH_STREAM_EARLY_SECS, WATCH_ANCHOR_READINGS, watchStreamFirst, watchStreamReady,
  mp4Boxes, mp4AacTrack, mp4AudioTrack, mp4AudioSamples, watchFramesAdd, watchFramesFrom,
  watchSoundRing, watchRingWrite, watchRingRead, watchSoundMono, watchSoundOnGrid, watchAnchor, watchAnchorAdd, watchStreamPlace,
  watchStreamCopy, watchStreamAppend, watchStreamFollow, watchStreamPiece, watchStreamClose, watchStreamWords,
} = require("../scripts/watch-sound-stream.js");

const FRAME_SECS = 1024 / 48000;

function pieces(bytes) {
  const boxes = mp4Boxes(bytes);
  const firstPart = boxes.find(box => box.type === "moof").start;
  const parts = [bytes.slice(0, firstPart)];
  for (const box of boxes.filter(box => box.type === "moof")) {
    const data = boxes.find(other => other.type === "mdat" && other.start === box.to);
    parts.push(bytes.slice(box.start, data.to));
  }
  return parts;
}

function fakeTools(level = 0.5) {
  const made = [];
  class AudioDecoder {
    constructor(calls) {
      this.calls = calls;
      this.state = "unconfigured";
      this.fed = [];
      made.push(this);
    }

    configure(setup) {
      this.setup = setup;
      this.state = "configured";
    }

    decode(chunk) {
      this.fed.push(chunk.timestamp);
      if (this.breaks) {
        this.calls.error(new Error("cannot decode this"));
        return;
      }
      this.calls.output({
        numberOfChannels: 2,
        numberOfFrames: 1024,
        sampleRate: 48000,
        timestamp: chunk.timestamp,
        copyTo: (samples, { planeIndex }) => samples.fill(planeIndex ? level / 2 : level * 1.5),
        close: () => {},
      });
    }

    close() {
      this.state = "closed";
    }
  }
  class EncodedAudioChunk {
    constructor(given) {
      Object.assign(this, given);
    }
  }
  return { AudioDecoder, EncodedAudioChunk, made };
}

function filled(copy) {
  for (const part of pieces(clicksAac())) watchStreamAppend(copy, "audio", part, 0);
  return copy;
}

test("the sound track of a stream piece is found with its clock and decoder setup", () => {
  const aac = mp4AudioTrack(clicksAac());
  assert.deepEqual({ ...aac, setup: Array.from(aac.setup).slice(0, 2) }, { id: 1, timescale: 48000, codec: "mp4a.40.2", rate: 48000, channels: 2, setup: [0x11, 0x90] });
  assert.deepEqual(mp4AudioTrack(clicksOpus()), { id: 1, timescale: 48000, codec: "opus", rate: 48000, channels: 2, setup: null });
  assert.equal(mp4AudioTrack(new Uint8Array(40)), null);
  assert.equal(mp4AudioTrack(pieces(clicksAac())[1]), null);
});

test("plain sound that the player labels as the doubled kind is decoded as plain", () => {
  const labelled = mp4AacTrack(Uint8Array.from([0x29, 0x91, 0x88, 0x00]));
  assert.deepEqual({ ...labelled, setup: Array.from(labelled.setup) }, { codec: "mp4a.40.2", rate: 48000, channels: 2, setup: [0x11, 0x90] });
  const doubled = mp4AacTrack(Uint8Array.from([0x2b, 0x11, 0x88, 0x00]));
  assert.deepEqual({ ...doubled, setup: Array.from(doubled.setup) }, { codec: "mp4a.40.5", rate: 24000, channels: 2, setup: [0x2b, 0x11, 0x88, 0x00] });
  assert.equal(mp4AacTrack(Uint8Array.from([0xf8, 0x00])), null);
});

test("every sound frame of a stream piece is read with its place in the video", () => {
  const bytes = clicksAac();
  const frames = mp4AudioSamples(bytes, mp4AudioTrack(bytes));
  const carried = mp4Boxes(bytes).filter(box => box.type === "mdat").reduce((sum, box) => sum + box.to - box.from, 0);
  assert.equal(frames.length, 142);
  assert.equal(frames.reduce((sum, frame) => sum + frame.bytes.length, 0), carried);
  assert.ok(frames.every((frame, index) => Math.abs(frame.at - index * FRAME_SECS) < 1e-9));
  assert.ok(frames.slice(0, -1).every(frame => Math.abs(frame.secs - FRAME_SECS) < 1e-9));
  assert.deepEqual(mp4AudioSamples(bytes, { id: 7, timescale: 48000 }), []);
  const cut = mp4AudioSamples(bytes.slice(0, 2000), mp4AudioTrack(bytes));
  assert.ok(cut.length > 0 && cut.length < 142, "a piece that was cut short gives the frames it still holds");
});

test("frames arrive piece by piece, and a piece sent again replaces its frames", () => {
  const copy = filled(watchStreamCopy(fakeTools()));
  assert.equal(copy.track.codec, "mp4a.40.2");
  assert.equal(copy.frames.length, 142);
  const again = pieces(clicksAac())[2];
  watchStreamAppend(copy, "audio", again, 0);
  watchStreamAppend(copy, "video", again, 0);
  assert.equal(copy.frames.length, 142);
  assert.ok(copy.frames.every((frame, index) => index === 0 || frame.at > copy.frames[index - 1].at));
  watchStreamAppend(copy, "audio", again, 7);
  assert.ok(copy.frames.length < 60 && copy.frames[0].at >= 2 - FRAME_SECS, "frames far behind the video are let go");
});

test("frames keep their order whichever way they come", () => {
  const frames = [];
  for (const at of [0, 0.02, 0.06, 0.04, 0.0201, 0.08]) watchFramesAdd(frames, { at, secs: 0.02 });
  assert.deepEqual(frames.map(frame => frame.at), [0, 0.0201, 0.04, 0.06, 0.08]);
  assert.equal(watchFramesFrom(frames, 0.05), 3);
  assert.equal(watchFramesFrom(frames, 9), 5);
});

test("decoded sound is kept by its place in the video and read back in pieces", () => {
  const ring = watchSoundRing(1);
  watchRingWrite(ring, 1000, Float32Array.from([1, 2, 3]));
  watchRingWrite(ring, 1004, Float32Array.from([5, 6]));
  assert.deepEqual(Array.from(watchRingRead(ring, 999, 8)), [0, 1, 2, 3, 5, 6, 0, 0]);
  watchRingWrite(ring, 1010, Float32Array.from([9]));
  assert.deepEqual(Array.from(watchRingRead(ring, 1003, 8)), [5, 6, 0, 0, 0, 0, 0, 9]);
  watchRingWrite(ring, 1002, Float32Array.from([7, 7]));
  assert.deepEqual(Array.from(watchRingRead(ring, 1000, 5)), [1, 2, 7, 7, 6]);
  watchRingWrite(ring, 1011, new Float32Array(WATCH_STREAM_RATE).fill(4));
  assert.equal(ring.to - ring.from, WATCH_STREAM_RATE);
  assert.deepEqual(Array.from(watchRingRead(ring, 1009, 3)), [0, 0, 4]);
  watchRingWrite(ring, 10, Float32Array.from([8]));
  assert.deepEqual([ring.from, ring.to, watchRingRead(ring, 10, 1)[0]], [10, 11, 8]);
});

test("decoded sound becomes mono on the voice clock", () => {
  assert.deepEqual(Array.from(watchSoundMono([Float32Array.from([1, 0]), Float32Array.from([0, 0.5])])), [0.5, 0.25]);
  const same = watchSoundOnGrid(Float32Array.from([1, 2, 3, 4]), 48000, 1024 / 48000);
  assert.deepEqual([same.at, Array.from(same.samples)], [1024, [1, 2, 3, 4]]);
  const ramp = Float32Array.from({ length: 441 }, (_, index) => index);
  const slower = watchSoundOnGrid(ramp, 44100, 1);
  assert.equal(slower.at, 48000);
  assert.equal(slower.samples.length, 480);
  assert.ok(Math.abs(slower.samples[240] - 220.5) < 1e-3);
});

test("the line-up between the video clock and the sound clock holds still until it is clearly off", () => {
  let anchor = watchAnchorAdd(watchAnchor(), 5.0);
  assert.equal(anchor.at, 5.0);
  for (const offset of [5.004, 4.997, 5.02, 4.99, 5.01]) anchor = watchAnchorAdd(anchor, offset);
  assert.equal(anchor.at, 5.0);
  anchor = watchAnchorAdd(anchor, 9);
  assert.equal(anchor.at, 5.0, "one stray reading changes nothing");
  for (let i = 0; i < WATCH_ANCHOR_READINGS; i++) anchor = watchAnchorAdd(anchor, 5.2);
  assert.equal(anchor.at, 5.2);
  assert.equal(anchor.readings.length, WATCH_ANCHOR_READINGS);
});

test("a piece for the echo remover holds what the speaker plays a little later", () => {
  const leadSecs = WATCH_STREAM_LEAD_MS / 1000;
  assert.equal(watchStreamPlace(48000, 48000, 10), Math.round((1 + leadSecs + 10 + WATCH_STREAM_EARLY_SECS) * WATCH_STREAM_RATE));
  assert.equal(watchStreamPlace(96000, 96000, -0.5), Math.round((1 + leadSecs - 0.5 + WATCH_STREAM_EARLY_SECS) * WATCH_STREAM_RATE));
});

test("only the sound around the playing place is decoded, and a jump starts again there", () => {
  const tools = fakeTools();
  const copy = filled(watchStreamCopy(tools));
  watchStreamFollow(copy, 0);
  assert.equal(tools.made.length, 1);
  assert.deepEqual(tools.made[0].setup, { codec: "mp4a.40.2", sampleRate: 48000, numberOfChannels: 2, description: copy.track.setup });
  assert.equal(tools.made[0].fed.length, 141, "the clip is shorter than the look-ahead, so nearly all of it is fed");
  watchStreamFollow(copy, 0.3);
  assert.equal(tools.made[0].fed.length, 142);
  assert.equal(copy.decoded, 142);
  const heard = watchStreamPiece(copy, 0, 48000, 1 - WATCH_STREAM_LEAD_MS / 1000 - WATCH_STREAM_EARLY_SECS, 960);
  assert.ok(heard.every(sample => Math.abs(sample - 0.5) < 1e-6), "both channels are mixed down");
  const late = filled(watchStreamCopy(tools));
  watchStreamFollow(late, 2.5);
  assert.equal(tools.made.length, 2);
  assert.ok(tools.made[1].fed[0] >= 2.4e6 - FRAME_SECS * 1e6 && tools.made[1].fed[0] <= 2.4e6 + FRAME_SECS * 1e6);
  watchStreamFollow(late, 0.5);
  assert.equal(tools.made.length, 3, "a jump back starts a fresh decoder");
  assert.equal(tools.made[1].state, "closed");
  watchStreamFollow(late, 0.6);
  assert.equal(tools.made.length, 3);
  watchStreamClose(late);
  assert.equal(late.decoder, null);
});

test("a stream whose sound cannot be decoded is given up on after a few tries", () => {
  const tools = fakeTools();
  const copy = filled(watchStreamCopy(tools));
  const failing = tools.AudioDecoder.prototype;
  failing.breaks = true;
  for (let turn = 0; turn < 6; turn++) watchStreamFollow(copy, 0);
  assert.equal(tools.made.length, 3);
  assert.equal(copy.problem, "cannot decode this");
  assert.deepEqual(watchStreamWords(copy, watchAnchor(), true), ["stream copy used mp4a.40.2 48000 frames 142 decoded 0 line-up none problem cannot decode this"]);
});

test("the report tells whether the stream's own copy is in use", () => {
  assert.deepEqual(watchStreamWords(null, null, false), []);
  const copy = watchStreamCopy(fakeTools());
  assert.deepEqual(watchStreamWords(copy, null, false), ["stream copy idle no sound track frames 0 decoded 0 line-up none"]);
  filled(copy);
  watchStreamFollow(copy, 0);
  assert.deepEqual(watchStreamWords(copy, { readings: [], at: 12.3456 }, true), ["stream copy used mp4a.40.2 48000 frames 142 decoded 141 line-up 12346 ms"]);
});

test("a device without a sound decoder leaves the stream copy alone", () => {
  const copy = filled(watchStreamCopy({}));
  watchStreamFollow(copy, 0);
  assert.equal(copy.decoder, null);
  assert.equal(copy.problems, 0);
});

const TABLET = "Mozilla/5.0 (Linux; Android 16; SM-X110 Build/BP2A.250605.031.A3; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/158.0.8127.92 Safari/537.36";
const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";

test("the Android app copies from the stream first, because its copy of the player's sound reaches the echo remover too late", () => {
  assert.equal(watchStreamFirst(true, TABLET), true);
  assert.equal(watchStreamFirst(false, TABLET), false);
  assert.equal(watchStreamFirst(true, IPHONE), false);
  assert.equal(watchStreamFirst(true, undefined), false);
  assert.equal(watchStreamCopy(fakeTools()).first, false);
  assert.equal(watchStreamCopy(fakeTools(), true).first, true);
});

test("the stream copy is ready once it has decoded sound and has not given up", () => {
  const copy = watchStreamCopy(fakeTools());
  assert.equal(watchStreamReady(copy), false);
  filled(copy);
  assert.equal(watchStreamReady(copy), false);
  watchStreamFollow(copy, 0);
  assert.equal(watchStreamReady(copy), true);
  copy.problems = 3;
  assert.equal(watchStreamReady(copy), false);
});
