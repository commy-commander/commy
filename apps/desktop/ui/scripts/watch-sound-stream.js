const WATCH_STREAM_RATE = 48000;
const WATCH_STREAM_LEAD_MS = 160;
const WATCH_STREAM_EARLY_SECS = 0.08;
const WATCH_STREAM_KEEP_SECS = 8;
const WATCH_STREAM_AHEAD_SECS = 3;
const WATCH_STREAM_BEHIND_SECS = 5;
const WATCH_STREAM_WARM_UP_SECS = 0.1;
const WATCH_STREAM_JUMP_SECS = 0.5;
const WATCH_STREAM_JOIN_SAMPLES = 2;
const WATCH_STREAM_FOLLOW_EVERY = 12;
const WATCH_STREAM_PROBLEMS_MAX = 3;
const WATCH_STREAM_PROBLEM_CHARS = 60;
const WATCH_ANCHOR_READINGS = 9;
const WATCH_ANCHOR_SLACK_SECS = 0.03;
const MP4_AAC_RATES = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
const MP4_AAC_PLAIN = 2;
const MP4_AAC_DOUBLING = [5, 29];
const MP4_SOUND_ENTRY_HEAD = 28;
const MP4_WIDE = 4294967296;

function mp4View(bytes) {
  return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

function mp4Boxes(bytes, start = 0, end = bytes.length) {
  const view = mp4View(bytes);
  const boxes = [];
  let at = start;
  while (at + 8 <= end) {
    let size = view.getUint32(at);
    let head = 8;
    if (size === 1) {
      if (at + 16 > end) break;
      size = view.getUint32(at + 8) * MP4_WIDE + view.getUint32(at + 12);
      head = 16;
    } else if (size === 0) {
      size = end - at;
    }
    if (size < head || at + size > end) break;
    boxes.push({ type: String.fromCharCode(bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]), start: at, from: at + head, to: at + size });
    at += size;
  }
  return boxes;
}

function mp4Inside(bytes, box, type) {
  return box ? mp4Boxes(bytes, box.from, box.to).filter(inner => inner.type === type) : [];
}

function mp4Path(bytes, box, path) {
  return path.reduce((found, type) => mp4Inside(bytes, found, type)[0], box);
}

function mp4Described(bytes, at, end) {
  let size = 0;
  let next = at + 1;
  while (next < end) {
    const part = bytes[next++];
    size = size * 128 + (part & 0x7f);
    if (!(part & 0x80)) break;
  }
  return { tag: bytes[at], from: next, to: Math.min(end, next + size) };
}

function mp4AacSetup(bytes, esds) {
  const stream = mp4Described(bytes, esds.from + 4, esds.to);
  if (stream.tag !== 0x03) return null;
  const flags = bytes[stream.from + 2];
  let at = stream.from + 3;
  if (flags & 0x80) at += 2;
  if (flags & 0x40) at += 1 + bytes[at];
  if (flags & 0x20) at += 2;
  const decoder = mp4Described(bytes, at, stream.to);
  if (decoder.tag !== 0x04) return null;
  const setup = mp4Described(bytes, decoder.from + 13, decoder.to);
  if (setup.tag !== 0x05 || setup.to - setup.from < 2) return null;
  return bytes.slice(setup.from, setup.to);
}

function mp4AacTrack(setup) {
  const kind = setup[0] >> 3;
  const index = ((setup[0] & 0x07) << 1) | (setup[1] >> 7);
  const rate = MP4_AAC_RATES[index];
  const channels = (setup[1] >> 3) & 0x0f;
  if (!kind || kind === 31 || !rate || !channels) return null;
  const doubles = MP4_AAC_DOUBLING.includes(kind) && setup.length > 2;
  const plain = doubles && (((setup[1] & 0x07) << 1) | (setup[2] >> 7)) === index;
  if (!plain) return { codec: `mp4a.40.${kind}`, rate, channels, setup };
  return { codec: `mp4a.40.${MP4_AAC_PLAIN}`, rate, channels, setup: Uint8Array.from([(MP4_AAC_PLAIN << 3) | (index >> 1), ((index & 1) << 7) | (channels << 3)]) };
}

function mp4SoundEntry(bytes, entry) {
  const view = mp4View(bytes);
  const channels = view.getUint16(entry.from + 16);
  const rate = view.getUint16(entry.from + 24);
  const inner = { from: entry.from + MP4_SOUND_ENTRY_HEAD, to: entry.to };
  if (entry.type === "mp4a") {
    const esds = mp4Inside(bytes, inner, "esds")[0];
    const setup = esds && mp4AacSetup(bytes, esds);
    return setup ? mp4AacTrack(setup) : null;
  }
  if (entry.type === "Opus") return { codec: "opus", rate, channels, setup: null };
  return null;
}

function mp4AudioTrack(bytes) {
  const moov = mp4Boxes(bytes).find(box => box.type === "moov");
  const view = mp4View(bytes);
  for (const trak of mp4Inside(bytes, moov, "trak")) {
    const handler = mp4Path(bytes, trak, ["mdia", "hdlr"]);
    const header = mp4Inside(bytes, trak, "tkhd")[0];
    const clock = mp4Path(bytes, trak, ["mdia", "mdhd"]);
    const described = mp4Path(bytes, trak, ["mdia", "minf", "stbl", "stsd"]);
    if (!handler || !header || !clock || !described) continue;
    if (String.fromCharCode(...bytes.subarray(handler.from + 8, handler.from + 12)) !== "soun") continue;
    const entry = mp4Boxes(bytes, described.from + 8, described.to)[0];
    const sound = entry && entry.to - entry.from >= MP4_SOUND_ENTRY_HEAD ? mp4SoundEntry(bytes, entry) : null;
    const timescale = view.getUint32(clock.from + (bytes[clock.from] === 1 ? 20 : 12));
    if (!sound || !timescale) continue;
    return { id: view.getUint32(header.from + (bytes[header.from] === 1 ? 20 : 12)), timescale, ...sound };
  }
  return null;
}

function mp4RunStart(bytes, moof, traf) {
  const view = mp4View(bytes);
  const header = mp4Inside(bytes, traf, "tfhd")[0];
  if (!header) return null;
  const flags = view.getUint32(header.from) & 0xffffff;
  let at = header.from + 8;
  let base = moof.start;
  if (flags & 0x01) {
    base = view.getUint32(at) * MP4_WIDE + view.getUint32(at + 4);
    at += 8;
  }
  if (flags & 0x02) at += 4;
  const duration = flags & 0x08 ? view.getUint32(at) : 0;
  if (flags & 0x08) at += 4;
  const size = flags & 0x10 ? view.getUint32(at) : 0;
  const placed = mp4Inside(bytes, traf, "tfdt")[0];
  const wide = placed && bytes[placed.from] === 1;
  const ticks = !placed ? 0 : wide ? view.getUint32(placed.from + 4) * MP4_WIDE + view.getUint32(placed.from + 8) : view.getUint32(placed.from + 4);
  return { id: view.getUint32(header.from + 4), base, duration, size, ticks };
}

function mp4AudioSamples(bytes, track) {
  const view = mp4View(bytes);
  const samples = [];
  for (const moof of mp4Boxes(bytes).filter(box => box.type === "moof")) {
    for (const traf of mp4Inside(bytes, moof, "traf")) {
      const start = mp4RunStart(bytes, moof, traf);
      if (!start || start.id !== track.id) continue;
      let ticks = start.ticks;
      let data = moof.to + 8;
      for (const run of mp4Inside(bytes, traf, "trun")) {
        const flags = view.getUint32(run.from) & 0xffffff;
        const count = view.getUint32(run.from + 4);
        let at = run.from + 8;
        if (flags & 0x01) {
          data = start.base + view.getInt32(at);
          at += 4;
        }
        if (flags & 0x04) at += 4;
        for (let i = 0; i < count; i++) {
          const duration = flags & 0x100 ? view.getUint32(at) : start.duration;
          if (flags & 0x100) at += 4;
          const size = flags & 0x200 ? view.getUint32(at) : start.size;
          if (flags & 0x200) at += 4;
          if (flags & 0x400) at += 4;
          if (flags & 0x800) at += 4;
          if (at > run.to || data + size > bytes.length) return samples;
          samples.push({ at: ticks / track.timescale, secs: duration / track.timescale, bytes: bytes.slice(data, data + size) });
          ticks += duration;
          data += size;
        }
      }
    }
  }
  return samples;
}

function watchFramesAdd(frames, frame) {
  const last = frames[frames.length - 1];
  if (!last || frame.at >= last.at + last.secs / 2) {
    frames.push(frame);
    return;
  }
  let low = 0;
  let high = frames.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (frames[mid].at < frame.at - frame.secs / 2) low = mid + 1;
    else high = mid;
  }
  const same = frames[low] && Math.abs(frames[low].at - frame.at) < frame.secs / 2;
  frames.splice(low, same ? 1 : 0, frame);
}

function watchFramesFrom(frames, at) {
  let low = 0;
  let high = frames.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (frames[mid].at < at) low = mid + 1;
    else high = mid;
  }
  return low;
}

function watchSoundRing(seconds = WATCH_STREAM_KEEP_SECS) {
  return { data: new Float32Array(Math.round(seconds * WATCH_STREAM_RATE)), from: 0, to: 0 };
}

function watchRingWrite(ring, at, samples) {
  const room = ring.data.length;
  let start = Math.abs(at - ring.to) <= WATCH_STREAM_JOIN_SAMPLES ? ring.to : at;
  if (start < ring.from || start > ring.to + room) {
    ring.from = start;
    ring.to = start;
  }
  for (let gap = ring.to; gap < start; gap++) ring.data[gap % room] = 0;
  for (let i = 0; i < samples.length; i++) ring.data[(start + i) % room] = samples[i];
  ring.to = Math.max(ring.to, start + samples.length);
  ring.from = Math.max(ring.from, ring.to - room);
}

function watchRingRead(ring, at, count) {
  const room = ring.data.length;
  const samples = new Float32Array(count);
  for (let i = 0; i < count; i++) {
    const place = at + i;
    if (place >= ring.from && place < ring.to) samples[i] = ring.data[place % room];
  }
  return samples;
}

function watchSoundMono(planes) {
  const mono = new Float32Array(planes[0].length);
  for (const plane of planes) {
    for (let i = 0; i < mono.length; i++) mono[i] += plane[i] / planes.length;
  }
  return mono;
}

function watchSoundOnGrid(mono, rate, atSecs) {
  const first = Math.ceil(atSecs * WATCH_STREAM_RATE - 1e-6);
  const count = Math.max(0, Math.ceil((atSecs + mono.length / rate) * WATCH_STREAM_RATE - 1e-6) - first);
  const samples = new Float32Array(count);
  for (let i = 0; i < count; i++) {
    const place = Math.max(0, ((first + i) / WATCH_STREAM_RATE - atSecs) * rate);
    const whole = Math.min(mono.length - 1, Math.floor(place));
    const next = Math.min(mono.length - 1, whole + 1);
    samples[i] = mono[whole] + (mono[next] - mono[whole]) * (place - whole);
  }
  return { at: first, samples };
}

function watchAnchor() {
  return { readings: [], at: null };
}

function watchAnchorAdd(anchor, offset) {
  const readings = [...anchor.readings, offset].slice(-WATCH_ANCHOR_READINGS);
  const sorted = [...readings].sort((a, b) => a - b);
  const middle = sorted[sorted.length >> 1];
  const moved = anchor.at === null || Math.abs(middle - anchor.at) > WATCH_ANCHOR_SLACK_SECS;
  return { readings, at: moved ? middle : anchor.at };
}

function watchStreamPlace(at, rate, anchorAt) {
  const audible = at / rate + WATCH_STREAM_LEAD_MS / 1000;
  return Math.round((audible + anchorAt + WATCH_STREAM_EARLY_SECS) * WATCH_STREAM_RATE);
}

function watchStreamFirst(inApp, userAgent) {
  return Boolean(inApp) && /\bAndroid\b/.test(String(userAgent || ""));
}

function watchStreamCopy(tools = globalThis, first = false) {
  return { tools, first, track: null, frames: [], ring: watchSoundRing(), decoder: null, fedFrom: 0, fedTo: 0, parsed: 0, decoded: 0, problems: 0, problem: "" };
}

function watchStreamReady(copy) {
  return Boolean(copy.track) && copy.decoded > 0 && copy.problems < WATCH_STREAM_PROBLEMS_MAX;
}

function watchStreamTrouble(copy, problem) {
  copy.problems += 1;
  copy.problem = String((problem && problem.message) || problem || "").slice(0, WATCH_STREAM_PROBLEM_CHARS);
  watchStreamClose(copy);
}

function watchStreamClose(copy) {
  const decoder = copy.decoder;
  copy.decoder = null;
  if (decoder && decoder.state !== "closed") {
    try {
      decoder.close();
    } catch {
      copy.problem = copy.problem || "close";
    }
  }
}

function watchStreamHeard(copy, decoder, sound) {
  try {
    if (copy.decoder !== decoder) return;
    const planes = [];
    for (let plane = 0; plane < sound.numberOfChannels; plane++) {
      const samples = new Float32Array(sound.numberOfFrames);
      sound.copyTo(samples, { planeIndex: plane, format: "f32-planar" });
      planes.push(samples);
    }
    const placed = watchSoundOnGrid(watchSoundMono(planes), sound.sampleRate, sound.timestamp / 1e6);
    watchRingWrite(copy.ring, placed.at, placed.samples);
    copy.decoded += 1;
  } catch (problem) {
    watchStreamTrouble(copy, problem);
  } finally {
    sound.close();
  }
}

function watchStreamDecoder(copy) {
  const { AudioDecoder } = copy.tools;
  const track = copy.track;
  const decoder = new AudioDecoder({
    output: sound => watchStreamHeard(copy, decoder, sound),
    error: problem => {
      if (copy.decoder === decoder) watchStreamTrouble(copy, problem);
    },
  });
  const setup = { codec: track.codec, sampleRate: track.rate, numberOfChannels: track.channels };
  decoder.configure(track.setup ? { ...setup, description: track.setup } : setup);
  return decoder;
}

function watchStreamAppend(copy, type, bytes, playingAt) {
  if (type !== "audio" && type !== "audiovideo") return;
  const track = mp4AudioTrack(bytes);
  if (track) {
    copy.track = track;
    watchStreamClose(copy);
  }
  if (!copy.track) return;
  const samples = mp4AudioSamples(bytes, copy.track);
  for (const sample of samples) watchFramesAdd(copy.frames, sample);
  copy.parsed += samples.length;
  copy.frames.splice(0, watchFramesFrom(copy.frames, playingAt - WATCH_STREAM_BEHIND_SECS));
}

function watchStreamFollow(copy, playingAt) {
  const { AudioDecoder, EncodedAudioChunk } = copy.tools;
  if (!copy.track || copy.problems >= WATCH_STREAM_PROBLEMS_MAX || typeof AudioDecoder !== "function") return;
  try {
    const kept = Math.max(copy.fedFrom - WATCH_STREAM_WARM_UP_SECS, copy.fedTo - WATCH_STREAM_KEEP_SECS + WATCH_STREAM_JUMP_SECS);
    const jumped = playingAt < kept || playingAt > copy.fedTo + WATCH_STREAM_JUMP_SECS;
    const lost = jumped && watchFramesFrom(copy.frames, playingAt - WATCH_STREAM_WARM_UP_SECS) < copy.frames.length;
    if (!copy.decoder || lost) {
      watchStreamClose(copy);
      copy.decoder = watchStreamDecoder(copy);
      copy.fedFrom = playingAt - WATCH_STREAM_WARM_UP_SECS;
      copy.fedTo = copy.fedFrom;
    }
    for (let next = watchFramesFrom(copy.frames, copy.fedTo - 1e-4); copy.decoder && next < copy.frames.length; next++) {
      const frame = copy.frames[next];
      if (frame.at >= playingAt + WATCH_STREAM_AHEAD_SECS) break;
      copy.decoder.decode(new EncodedAudioChunk({ type: "key", timestamp: Math.round(frame.at * 1e6), duration: Math.round(frame.secs * 1e6), data: frame.bytes }));
      copy.fedTo = frame.at + frame.secs;
    }
  } catch (problem) {
    watchStreamTrouble(copy, problem);
  }
}

function watchStreamPiece(copy, at, rate, anchorAt, count) {
  return watchRingRead(copy.ring, watchStreamPlace(at, rate, anchorAt), count);
}

function watchStreamWords(copy, anchor, used) {
  if (!copy) return [];
  const track = copy.track ? `${copy.track.codec} ${copy.track.rate}` : "no sound track";
  const line = anchor && anchor.at !== null ? `${Math.round(anchor.at * 1000)} ms` : "none";
  const problem = copy.problem ? ` problem ${copy.problem}` : "";
  return [`stream copy ${used ? "used" : "idle"} ${track} frames ${copy.parsed} decoded ${copy.decoded} line-up ${line}${problem}`];
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    WATCH_STREAM_RATE, WATCH_STREAM_LEAD_MS, WATCH_STREAM_EARLY_SECS, WATCH_STREAM_FOLLOW_EVERY, WATCH_ANCHOR_READINGS, WATCH_ANCHOR_SLACK_SECS,
    mp4Boxes, mp4AacTrack, mp4AudioTrack, mp4AudioSamples, watchFramesAdd, watchFramesFrom,
    watchSoundRing, watchRingWrite, watchRingRead, watchSoundMono, watchSoundOnGrid, watchAnchor, watchAnchorAdd, watchStreamPlace,
    watchStreamFirst, watchStreamCopy, watchStreamReady, watchStreamAppend, watchStreamFollow, watchStreamPiece, watchStreamClose, watchStreamWords,
  };
}
