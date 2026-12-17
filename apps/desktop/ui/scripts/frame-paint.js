function base64Bytes(base64) {
  const raw = atob(base64);
  const bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  return bytes;
}

async function frameBytes(source) {
  if (typeof source === "function") return new Uint8Array(await source());
  if (typeof source === "string") return base64Bytes(source);
  return new Uint8Array(source);
}

function createLatestOnly(run) {
  let busy = false;
  let waiting = null;
  let dropped = 0;
  async function drain(item) {
    busy = true;
    let next = item;
    while (next !== null) {
      waiting = null;
      try {
        await run(next);
      } catch {}
      next = waiting;
    }
    busy = false;
  }
  return {
    push(item) {
      if (busy) {
        if (waiting !== null) dropped++;
        waiting = item;
        return;
      }
      drain(item);
    },
    clear() {
      waiting = null;
    },
    get busy() {
      return busy;
    },
    get dropped() {
      return dropped;
    },
  };
}

function defaultVideoPainter(canvas, onPaint) {
  const make = typeof createVideoDecodePainter === "function" ? createVideoDecodePainter : require("./video-decode.js").createVideoDecodePainter;
  return make(canvas, { onPaint });
}

function chunksIn(bytes) {
  return (typeof readChunks === "function" ? readChunks : require("./video-decode.js").readChunks)(bytes);
}

function createFramePainter(
  canvas,
  {
    decode = bytes => createImageBitmap(new Blob([bytes], { type: "image/jpeg" })),
    onPaint = () => {},
    videoPainter = () => defaultVideoPainter(canvas, onPaint),
  } = {},
) {
  let generation = 0;
  let video = null;
  const queue = createLatestOnly(async ({ source, at }) => {
    if (source && source.encoded) {
      const bytes = await frameBytes(source.take);
      if (at !== generation || !bytes.length) return;
      video = video || videoPainter();
      video.paint(chunksIn(bytes), source.askKeyframe, source.unplayable);
      return;
    }
    const bytes = await frameBytes(source);
    if (at !== generation || !bytes.length) return;
    const bitmap = await decode(bytes);
    try {
      if (at !== generation) return;
      if (canvas.width !== bitmap.width || canvas.height !== bitmap.height) {
        canvas.width = bitmap.width;
        canvas.height = bitmap.height;
      }
      canvas.getContext("2d").drawImage(bitmap, 0, 0);
      canvas.classList.remove("blank");
      onPaint(bitmap.width, bitmap.height);
    } finally {
      if (bitmap.close) bitmap.close();
    }
  });
  return {
    paint(source) {
      queue.push({ source, at: generation });
    },
    clear() {
      generation++;
      queue.clear();
      if (video) video.reset();
      canvas.width = 0;
      canvas.height = 0;
      canvas.classList.add("blank");
    },
    get dropped() {
      return queue.dropped;
    },
  };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { base64Bytes, frameBytes, createLatestOnly, createFramePainter };
}
