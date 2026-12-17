const CHUNK_HEADER_BYTES = 21;
const H264_PROBE_CODEC = "avc1.640034";
const H264_SPS = 7;
const H264_PPS = 8;
const MAX_DECODE_QUEUE = 30;
const FAILURES_BEFORE_GIVING_UP = 2;

function readChunks(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const chunks = [];
  let at = 0;
  while (at + CHUNK_HEADER_BYTES <= bytes.length) {
    const end = at + CHUNK_HEADER_BYTES + view.getUint32(at + 17, true);
    if (end > bytes.length) break;
    chunks.push({
      keyframe: bytes[at] === 1,
      seq: Number(view.getBigUint64(at + 1, true)),
      width: view.getUint32(at + 9, true),
      height: view.getUint32(at + 13, true),
      data: bytes.subarray(at + CHUNK_HEADER_BYTES, end),
    });
    at = end;
  }
  return chunks;
}

function startCodeLength(data, at) {
  if (data[at] !== 0 || data[at + 1] !== 0) return 0;
  if (data[at + 2] === 1) return 3;
  return data[at + 2] === 0 && data[at + 3] === 1 ? 4 : 0;
}

function annexBUnits(data) {
  const starts = [];
  for (let at = 0; at + 3 <= data.length; at++) {
    const length = startCodeLength(data, at);
    if (length) {
      starts.push({ code: at, body: at + length });
      at += length - 1;
    }
  }
  return starts.map((start, i) => data.subarray(start.body, i + 1 < starts.length ? starts[i + 1].code : data.length));
}

function hexByte(value) {
  return value.toString(16).padStart(2, "0").toUpperCase();
}

function nalType(unit) {
  return unit[0] & 0x1f;
}

function avcDescription(units) {
  const sps = units.find(unit => unit.length >= 4 && nalType(unit) === H264_SPS);
  const pps = units.find(unit => unit.length >= 1 && nalType(unit) === H264_PPS);
  if (!sps || !pps) return null;
  const out = new Uint8Array(11 + sps.length + pps.length);
  out.set([1, sps[1], sps[2], sps[3], 0xff, 0xe1, sps.length >> 8, sps.length & 0xff]);
  out.set(sps, 8);
  out.set([1, pps.length >> 8, pps.length & 0xff], 8 + sps.length);
  out.set(pps, 11 + sps.length);
  return out;
}

function lengthPrefixed(units) {
  const out = new Uint8Array(units.reduce((total, unit) => total + 4 + unit.length, 0));
  const view = new DataView(out.buffer);
  let at = 0;
  for (const unit of units) {
    view.setUint32(at, unit.length);
    out.set(unit, at + 4);
    at += 4 + unit.length;
  }
  return out;
}

function sameBytes(a, b) {
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

async function supportedVideoDecoders(Decoder = globalThis.VideoDecoder) {
  if (!Decoder || typeof Decoder.isConfigSupported !== "function") return [];
  try {
    const answer = await Decoder.isConfigSupported({ codec: H264_PROBE_CODEC });
    return answer && answer.supported ? ["h264"] : [];
  } catch {
    return [];
  }
}

function encodedFrameSource(take, askKeyframe, unplayable = () => {}) {
  return { encoded: true, take, askKeyframe, unplayable };
}

function createVideoDecodePainter(canvas, { Decoder = globalThis.VideoDecoder, Chunk = globalThis.EncodedVideoChunk, onPaint = () => {} } = {}) {
  let decoder = null;
  let codec = null;
  let description = null;
  let lastSeq = null;
  let waitingForKeyframe = true;
  let asked = false;
  let askKeyframe = () => {};
  let giveUp = () => {};
  let failures = 0;
  let gaveUp = false;

  function draw(frame) {
    try {
      const width = frame.displayWidth;
      const height = frame.displayHeight;
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
      }
      canvas.getContext("2d").drawImage(frame, 0, 0);
      canvas.classList.remove("blank");
      failures = 0;
      onPaint(width, height);
    } finally {
      frame.close();
    }
  }

  function closeDecoder() {
    if (decoder && decoder.state !== "closed") {
      try {
        decoder.close();
      } catch {}
    }
    decoder = null;
    codec = null;
    description = null;
  }

  function waitForKeyframe() {
    waitingForKeyframe = true;
    if (!asked) {
      asked = true;
      askKeyframe();
    }
  }

  function decoderBroke() {
    closeDecoder();
    failures++;
    if (failures >= FAILURES_BEFORE_GIVING_UP && !gaveUp) {
      gaveUp = true;
      giveUp();
      return;
    }
    waitForKeyframe();
  }

  function decoderFor(units) {
    const wanted = avcDescription(units);
    if (decoder && decoder.state === "closed") closeDecoder();
    if (!wanted || sameBytes(wanted, description)) return decoder;
    closeDecoder();
    decoder = new Decoder({ output: draw, error: decoderBroke });
    codec = `avc1.${hexByte(wanted[1])}${hexByte(wanted[2])}${hexByte(wanted[3])}`;
    decoder.configure({ codec, description: wanted, optimizeForLatency: true });
    description = wanted;
    return decoder;
  }

  function follows(chunk) {
    return lastSeq === null || chunk.seq === lastSeq + 1;
  }

  function feed(chunk) {
    if (!chunk.keyframe && (waitingForKeyframe || !follows(chunk))) {
      waitForKeyframe();
      return;
    }
    const units = annexBUnits(chunk.data);
    const target = chunk.keyframe ? decoderFor(units) : decoder;
    if (!target) {
      waitForKeyframe();
      return;
    }
    if (!chunk.keyframe && target.decodeQueueSize > MAX_DECODE_QUEUE) {
      waitForKeyframe();
      return;
    }
    target.decode(new Chunk({ type: chunk.keyframe ? "key" : "delta", timestamp: chunk.seq, data: lengthPrefixed(units) }));
    lastSeq = chunk.seq;
    if (chunk.keyframe) {
      waitingForKeyframe = false;
      asked = false;
    }
  }

  return {
    paint(chunks, ask, unplayable) {
      if (ask) askKeyframe = ask;
      if (unplayable) giveUp = unplayable;
      if (gaveUp) return;
      for (const chunk of chunks) feed(chunk);
    },
    reset() {
      closeDecoder();
      lastSeq = null;
      waitingForKeyframe = true;
      asked = false;
      failures = 0;
      gaveUp = false;
    },
    get codec() {
      return codec;
    },
  };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    CHUNK_HEADER_BYTES,
    readChunks,
    annexBUnits,
    avcDescription,
    lengthPrefixed,
    supportedVideoDecoders,
    encodedFrameSource,
    createVideoDecodePainter,
  };
}
