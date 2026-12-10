const CHUNK_HEADER_BYTES = 21;
const H264_PROBE_CODEC = "avc1.640034";
const H264_SPS = 7;
const MAX_DECODE_QUEUE = 30;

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

function h264CodecOf(data) {
  const sps = annexBUnits(data).find(unit => unit.length >= 4 && (unit[0] & 0x1f) === H264_SPS);
  return sps ? `avc1.${hexByte(sps[1])}${hexByte(sps[2])}${hexByte(sps[3])}` : null;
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

function encodedFrameSource(take, askKeyframe) {
  return { encoded: true, take, askKeyframe };
}

function createVideoDecodePainter(canvas, { Decoder = globalThis.VideoDecoder, Chunk = globalThis.EncodedVideoChunk, onPaint = () => {} } = {}) {
  let decoder = null;
  let codec = null;
  let lastSeq = null;
  let waitingForKeyframe = true;
  let asked = false;
  let askKeyframe = () => {};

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
    waitForKeyframe();
  }

  function decoderFor(chunk) {
    const wanted = h264CodecOf(chunk.data);
    if (decoder && decoder.state === "closed") closeDecoder();
    if (!wanted || wanted === codec) return decoder;
    closeDecoder();
    decoder = new Decoder({ output: draw, error: decoderBroke });
    decoder.configure({ codec: wanted, optimizeForLatency: true });
    codec = wanted;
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
    const target = chunk.keyframe ? decoderFor(chunk) : decoder;
    if (!target) {
      waitForKeyframe();
      return;
    }
    if (!chunk.keyframe && target.decodeQueueSize > MAX_DECODE_QUEUE) {
      waitForKeyframe();
      return;
    }
    target.decode(new Chunk({ type: chunk.keyframe ? "key" : "delta", timestamp: chunk.seq, data: chunk.data }));
    lastSeq = chunk.seq;
    if (chunk.keyframe) {
      waitingForKeyframe = false;
      asked = false;
    }
  }

  return {
    paint(chunks, ask) {
      if (ask) askKeyframe = ask;
      for (const chunk of chunks) feed(chunk);
    },
    reset() {
      closeDecoder();
      lastSeq = null;
      waitingForKeyframe = true;
      asked = false;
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
    h264CodecOf,
    supportedVideoDecoders,
    encodedFrameSource,
    createVideoDecodePainter,
  };
}
