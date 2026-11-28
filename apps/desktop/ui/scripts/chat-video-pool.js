"use strict";

function videoPool(release) {
  const live = new Map();
  let claimed = new Set();
  const drop = video => {
    const att = live.get(video);
    if (!live.delete(video)) return;
    release(video, att);
  };
  return {
    add(video, att) {
      live.set(video, att);
    },
    size() {
      return live.size;
    },
    has(video) {
      return live.has(video);
    },
    detached(blob) {
      for (const [video, att] of live) {
        if (att.blob !== blob || video.isConnected || claimed.has(video)) continue;
        claimed.add(video);
        return video;
      }
      return null;
    },
    started(video) {
      for (const other of [...live.keys()]) if (other !== video && other.paused) drop(other);
    },
    hidden(video) {
      if (video.paused) drop(video);
    },
    sweep() {
      claimed = new Set();
      for (const video of [...live.keys()]) if (!video.isConnected) drop(video);
    },
  };
}

function oneAtATime() {
  let last = Promise.resolve();
  return job => {
    const run = last.then(job);
    last = run.catch(() => null);
    return run;
  };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { videoPool, oneAtATime };
}
