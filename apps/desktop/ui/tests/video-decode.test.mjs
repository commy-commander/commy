import "./i18n-global.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { CHUNK_HEADER_BYTES, readChunks, annexBUnits, avcDescription, lengthPrefixed, supportedVideoDecoders, encodedFrameSource, createVideoDecodePainter } = require("../scripts/video-decode.js");
const { createFramePainter } = require("../scripts/frame-paint.js");

const SPS = [0, 0, 0, 1, 0x67, 0x64, 0x00, 0x34, 0xac];
const PPS = [0, 0, 0, 1, 0x68, 0xee, 0x3c];
const IDR = [0, 0, 1, 0x65, 0x88, 0x84];
const SLICE = [0, 0, 1, 0x41, 0x9a];

function chunkBytes(chunks) {
  const size = chunks.reduce((sum, c) => sum + CHUNK_HEADER_BYTES + c.data.length, 0);
  const bytes = new Uint8Array(size);
  const view = new DataView(bytes.buffer);
  let at = 0;
  for (const c of chunks) {
    bytes[at] = c.keyframe ? 1 : 0;
    view.setBigUint64(at + 1, BigInt(c.seq), true);
    view.setUint32(at + 9, c.width, true);
    view.setUint32(at + 13, c.height, true);
    view.setUint32(at + 17, c.data.length, true);
    bytes.set(c.data, at + CHUNK_HEADER_BYTES);
    at += CHUNK_HEADER_BYTES + c.data.length;
  }
  return bytes;
}

const key = seq => ({ keyframe: true, seq, width: 3840, height: 2160, data: Uint8Array.from([...SPS, ...PPS, ...IDR]) });
const delta = seq => ({ keyframe: false, seq, width: 3840, height: 2160, data: Uint8Array.from(SLICE) });

function fakeCanvas() {
  const drawn = [];
  const classes = new Set(["blank"]);
  return {
    width: 0,
    height: 0,
    drawn,
    classList: { add: c => classes.add(c), remove: c => classes.delete(c), contains: c => classes.has(c) },
    getContext: () => ({ drawImage: frame => drawn.push(frame.timestamp) }),
  };
}

function fakeDecoderKind() {
  const made = [];
  class FakeDecoder {
    constructor({ output, error }) {
      this.output = output;
      this.error = error;
      this.state = "unconfigured";
      this.decodeQueueSize = 0;
      this.fed = [];
      made.push(this);
    }
    configure(config) {
      this.config = config;
      this.state = "configured";
    }
    decode(chunk) {
      this.fed.push(chunk);
      this.output({ displayWidth: 3840, displayHeight: 2160, timestamp: chunk.timestamp, close() {} });
    }
    close() {
      this.state = "closed";
    }
  }
  class FakeChunk {
    constructor({ type, timestamp, data }) {
      Object.assign(this, { type, timestamp, data });
    }
  }
  return { made, FakeDecoder, FakeChunk };
}

test("chunk bytes from the app read back as frames in order", () => {
  const chunks = readChunks(chunkBytes([key(7), delta(8)]));
  assert.deepEqual(chunks.map(c => [c.seq, c.keyframe, c.width, c.height]), [[7, true, 3840, 2160], [8, false, 3840, 2160]]);
  assert.deepEqual([...chunks[1].data], SLICE);
  assert.deepEqual(readChunks(new Uint8Array(0)), []);
  assert.equal(readChunks(chunkBytes([key(1)]).subarray(0, 30)).length, 0, "a cut chunk is left out");
});

test("the decoder setting is built from the keyframe's own SPS and PPS", () => {
  const units = annexBUnits(Uint8Array.from([...SPS, ...PPS, ...IDR]));
  assert.equal(units.length, 3);
  assert.deepEqual([...avcDescription(units)], [1, 0x64, 0x00, 0x34, 0xff, 0xe1, 0, 5, 0x67, 0x64, 0x00, 0x34, 0xac, 1, 0, 3, 0x68, 0xee, 0x3c]);
  assert.equal(avcDescription(annexBUnits(Uint8Array.from(SLICE))), null);
});

test("each chunk is handed to the decoder as length-prefixed units", () => {
  const units = annexBUnits(Uint8Array.from([...PPS, ...SLICE]));
  assert.deepEqual([...lengthPrefixed(units)], [0, 0, 0, 3, 0x68, 0xee, 0x3c, 0, 0, 0, 2, 0x41, 0x9a]);
  assert.equal(lengthPrefixed([]).length, 0);
});

test("H.264 is offered only when the page can decode it", async () => {
  assert.deepEqual(await supportedVideoDecoders(undefined), []);
  assert.deepEqual(await supportedVideoDecoders({ isConfigSupported: async () => ({ supported: true }) }), ["h264"]);
  assert.deepEqual(await supportedVideoDecoders({ isConfigSupported: async () => ({ supported: false }) }), []);
  assert.deepEqual(await supportedVideoDecoders({ isConfigSupported: async () => { throw new Error("no"); } }), []);
});

test("frames are drawn from the first keyframe on and a gap waits for the next keyframe", () => {
  const { made, FakeDecoder, FakeChunk } = fakeDecoderKind();
  const canvas = fakeCanvas();
  const painted = [];
  const painter = createVideoDecodePainter(canvas, { Decoder: FakeDecoder, Chunk: FakeChunk, onPaint: (w, h) => painted.push([w, h]) });
  let asks = 0;
  const ask = () => asks++;
  painter.paint([delta(1)], ask);
  assert.equal(asks, 1, "a stream joined mid-way asks for a keyframe");
  painter.paint([delta(2)], ask);
  assert.equal(asks, 1, "one ask until the keyframe comes");
  painter.paint([key(3), delta(4), delta(5)], ask);
  assert.deepEqual(canvas.drawn, [3, 4, 5]);
  assert.equal(made.length, 1);
  assert.equal(made[0].config.codec, "avc1.640034");
  assert.equal(made[0].config.description[0], 1, "WebKitGTK only plays H.264 handed over with an avcC description");
  assert.equal(made[0].config.optimizeForLatency, true);
  assert.deepEqual([...made[0].fed[1].data], [0, 0, 0, 2, 0x41, 0x9a]);
  assert.deepEqual(made[0].fed.map(c => c.type), ["key", "delta", "delta"]);
  assert.deepEqual(painted.at(-1), [3840, 2160]);
  assert.equal(canvas.width, 3840);
  assert.equal(canvas.classList.contains("blank"), false);

  painter.paint([delta(7)], ask);
  assert.equal(asks, 2, "a missing frame breaks the picture, so it asks again");
  painter.paint([delta(8)], ask);
  assert.deepEqual(canvas.drawn, [3, 4, 5]);
  painter.paint([key(9), delta(10)], ask);
  assert.deepEqual(canvas.drawn, [3, 4, 5, 9, 10]);
  assert.equal(made.length, 1, "the keyframe restarts the same decoder, so frames already decoding still show");
});

test("a decoder error starts a fresh decoder at the next keyframe", () => {
  const { made, FakeDecoder, FakeChunk } = fakeDecoderKind();
  const canvas = fakeCanvas();
  const painter = createVideoDecodePainter(canvas, { Decoder: FakeDecoder, Chunk: FakeChunk });
  let asks = 0;
  painter.paint([key(1)], () => asks++);
  made[0].error(new Error("bad slice"));
  assert.equal(made[0].state, "closed");
  assert.equal(asks, 1);
  painter.paint([delta(2)], () => asks++);
  painter.paint([key(3)], () => asks++);
  assert.equal(made.length, 2);
  assert.deepEqual(canvas.drawn, [1, 3]);
});

test("a stream the decoder cannot play is handed back once instead of retried forever", () => {
  const { made, FakeDecoder, FakeChunk } = fakeDecoderKind();
  class SilentDecoder extends FakeDecoder {
    decode(chunk) {
      this.fed.push(chunk);
    }
  }
  const painter = createVideoDecodePainter(fakeCanvas(), { Decoder: SilentDecoder, Chunk: FakeChunk });
  let unplayable = 0;
  let asks = 0;
  painter.paint([key(1)], () => asks++, () => unplayable++);
  made[0].error(new Error("Decoding error."));
  assert.equal(unplayable, 0, "one failure only asks for a keyframe");
  painter.paint([key(2)], () => asks++, () => unplayable++);
  made[1].error(new Error("Decoding error."));
  assert.equal(unplayable, 1);
  painter.paint([key(3)], () => asks++, () => unplayable++);
  assert.equal(made.length, 2, "no new decoder after giving up");
  painter.reset();
  painter.paint([key(4)], () => asks++, () => unplayable++);
  assert.equal(made.length, 3, "a reset stream tries again");
});

test("a decoder that recovers between errors keeps playing", () => {
  const { made, FakeDecoder, FakeChunk } = fakeDecoderKind();
  const painter = createVideoDecodePainter(fakeCanvas(), { Decoder: FakeDecoder, Chunk: FakeChunk });
  let unplayable = 0;
  for (const seq of [1, 2, 3]) {
    painter.paint([key(seq)], () => {}, () => unplayable++);
    made[made.length - 1].error(new Error("bad slice"));
  }
  assert.equal(unplayable, 0);
});

test("a decoder that falls far behind drops to the next keyframe", () => {
  const { made, FakeDecoder, FakeChunk } = fakeDecoderKind();
  const painter = createVideoDecodePainter(fakeCanvas(), { Decoder: FakeDecoder, Chunk: FakeChunk });
  let asks = 0;
  painter.paint([key(1)], () => asks++);
  made[0].decodeQueueSize = 31;
  painter.paint([delta(2)], () => asks++);
  assert.equal(asks, 1);
  assert.equal(made[0].fed.length, 1, "the late frame is skipped");
});

test("the frame painter routes compressed sources to the video painter and clears it", async () => {
  const handed = [];
  let resets = 0;
  const painter = createFramePainter(fakeCanvas(), {
    decode: () => assert.fail("JPEG path not used"),
    videoPainter: () => ({ paint: (chunks, ask, unplayable) => handed.push([chunks.map(c => c.seq), typeof ask, typeof unplayable]), reset: () => resets++ }),
  });
  painter.paint(encodedFrameSource(async () => chunkBytes([key(1), delta(2)]), () => {}, () => {}));
  await new Promise(r => setTimeout(r, 0));
  assert.deepEqual(handed, [[[1, 2], "function", "function"]]);
  painter.clear();
  assert.equal(resets, 1);
});
