const STILL_PICTURES_KEPT = 300;
const MOVING_START = /^data:[^,]*;base64,(?:R0lG|UklG|iVBOR|AAAA)/;
const MOVING_NAME = /\.(?:gif|webp|apng)(?:$|[?#&])/i;
const PICTURE_HOLDER = "button, a, [role='button'], [role='option'], [role='menuitem'], .avatar, .image-embed";
const PLAYS_ON_FOCUS = "button, a, [role='button'], [role='option'], [role='menuitem'], [data-reach], .msg, img";
const TAGGED_SPOTS = ".msg .chat-image, .msg .sticker-img, .image-embed img, .link-card-image img, .gif-item img";
const TAG_ROOM = { width: 64, height: 40 };
const PLAYS_ALWAYS = "#lightbox-img, #avatar-crop-img";

const stillPictures = {
  on: false,
  made: new Map(),
  held: new WeakMap(),
  shown: [],
  settling: new WeakSet(),
  playing: { hover: new Set(), focus: new Set(), tap: new Set() },
  touch: false,
};

function pictureText(bytes, at, length) {
  return String.fromCharCode(...bytes.subarray(at, at + length));
}

function skipGifBlocks(bytes, start) {
  let at = start;
  while (at < bytes.length && bytes[at] !== 0) at += bytes[at] + 1;
  return at + 1;
}

function gifColours(flags) {
  return flags & 0x80 ? 3 * 2 ** ((flags & 7) + 1) : 0;
}

function movingGif(bytes) {
  let at = 13 + gifColours(bytes[10]);
  let frames = 0;
  while (at < bytes.length) {
    if (bytes[at] === 0x21) {
      at = skipGifBlocks(bytes, at + 2);
    } else if (bytes[at] === 0x2c) {
      frames += 1;
      if (frames > 1) return true;
      at = skipGifBlocks(bytes, at + 11 + gifColours(bytes[at + 9]));
    } else {
      return false;
    }
  }
  return false;
}

function movingPng(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let at = 8;
  while (at + 8 <= bytes.length) {
    const kind = pictureText(bytes, at + 4, 4);
    if (kind === "acTL") return true;
    if (kind === "IDAT") return false;
    at += view.getUint32(at) + 12;
  }
  return false;
}

function pictureMoves(bytes) {
  const start = pictureText(bytes, 0, 12);
  if (start.startsWith("GIF8")) return movingGif(bytes);
  if (start.startsWith("\x89PNG")) return movingPng(bytes);
  if (start.startsWith("RIFF") && start.endsWith("WEBP")) return pictureText(bytes, 12, 4) === "VP8X" && Boolean(bytes[20] & 2);
  return start.slice(4) === "ftypavis";
}

function pictureSource(src) {
  if (src.startsWith("data:")) return MOVING_START.test(src) ? "readable" : "still";
  if (src.startsWith("blob:")) return "readable";
  let address;
  try {
    address = decodeURIComponent(src);
  } catch {
    address = src;
  }
  if (!MOVING_NAME.test(address)) return "still";
  return /^(?:commy-media:|http:\/\/commy-media\.localhost\/)/.test(src) ? "readable" : "sealed";
}

function forgetOldStills() {
  stillPictures.shown = stillPictures.shown.filter(ref => stillPictures.held.has(ref.deref()));
  for (const [src, still] of stillPictures.made) {
    if (stillPictures.made.size <= STILL_PICTURES_KEPT) return;
    if (still && document.querySelector(`img[srcset="${still}"]`)) continue;
    stillPictures.made.delete(src);
    if (still) URL.revokeObjectURL(still);
  }
}

async function firstFrame(src) {
  const blob = await (await fetch(src)).blob();
  if (!pictureMoves(new Uint8Array(await blob.arrayBuffer()))) return null;
  const frame = await createImageBitmap(blob);
  const canvas = document.createElement("canvas");
  canvas.width = frame.width;
  canvas.height = frame.height;
  canvas.getContext("2d").drawImage(frame, 0, 0);
  frame.close();
  const still = await new Promise(done => canvas.toBlob(done, "image/png"));
  return still && URL.createObjectURL(still);
}

function stillPicture(src) {
  if (!stillPictures.made.has(src)) {
    stillPictures.made.set(src, firstFrame(src).catch(() => null).then(still => {
      stillPictures.made.set(src, still);
      forgetOldStills();
      return still;
    }));
  }
  return stillPictures.made.get(src);
}

function picturePlays(img) {
  return Object.values(stillPictures.playing).some(set => set.has(img));
}

function pictureDrawn(img) {
  return img.complete && img.naturalWidth > 0;
}

function stillTag(img) {
  const next = (stillCover(img) || img).nextElementSibling;
  return next && next.classList.contains("still-tag") ? next : null;
}

function tagPicture(img) {
  if (stillTag(img) || !img.isConnected) return;
  const tag = document.createElement("span");
  tag.className = "still-tag";
  tag.textContent = t("ui.gif");
  tag.setAttribute("aria-hidden", "true");
  (stillCover(img) || img).after(tag);
}

function tagWhereItFits(entries) {
  for (const { target, contentRect } of entries) {
    const img = target.matches(".still-cover") ? target.previousElementSibling : target;
    if (img && contentRect.width >= TAG_ROOM.width && contentRect.height >= TAG_ROOM.height) tagPicture(img);
  }
}

const pictureRoom = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(tagWhereItFits);

function watchTagRoom(img) {
  if (img.matches(TAGGED_SPOTS)) pictureRoom.observe(stillCover(img) || img);
}

function untagPicture(img) {
  pictureRoom.unobserve(img);
  if (stillCover(img)) pictureRoom.unobserve(stillCover(img));
  stillTag(img)?.remove();
}

function showStill(img, still) {
  if (img.getAttribute("srcset") === still) return;
  if (pictureDrawn(img)) stillPictures.settling.add(img);
  stillPictures.held.set(img, img.src);
  stillPictures.shown.push(new WeakRef(img));
  img.srcset = still;
  watchTagRoom(img);
}

function stillCover(img) {
  const next = img.nextElementSibling;
  return next && next.classList.contains("still-cover") ? next : null;
}

function coverPicture(img) {
  if (!pictureDrawn(img) || stillCover(img)) return;
  const cover = document.createElement("canvas");
  cover.width = img.naturalWidth;
  cover.height = img.naturalHeight;
  cover.className = `${img.className} still-cover`;
  cover.classList.remove("waiting");
  if (img.alt) {
    cover.setAttribute("role", "img");
    cover.setAttribute("aria-label", img.alt);
  } else {
    cover.setAttribute("aria-hidden", "true");
  }
  cover.getContext("2d").drawImage(img, 0, 0);
  cover.onclick = () => img.click();
  img.after(cover);
  watchTagRoom(img);
}

function playPicture(img) {
  untagPicture(img);
  stillCover(img)?.remove();
  if (!stillPictures.held.has(img)) return;
  if (stillPictures.held.get(img) === img.src && pictureDrawn(img)) stillPictures.settling.add(img);
  else stillPictures.settling.delete(img);
  stillPictures.held.delete(img);
  img.removeAttribute("srcset");
}

function holdPicture(img) {
  if (img.nodeName !== "IMG") return;
  const src = img.src;
  if (stillPictures.held.has(img) && stillPictures.held.get(img) !== src) playPicture(img);
  if (!stillPictures.on || !src || picturePlays(img) || img.matches(PLAYS_ALWAYS)) return;
  const source = pictureSource(src);
  if (source === "still") return;
  if (source === "sealed") return coverPicture(img);
  if (!/^(?:data|blob):/.test(src) && !pictureDrawn(img)) return;
  const still = stillPicture(src);
  if (typeof still === "string") return showStill(img, still);
  still?.then(made => {
    if (made && stillPictures.on && img.src === src && !picturePlays(img)) showStill(img, made);
  });
}

function setPlaying(reason, pictures) {
  const { playing } = stillPictures;
  const before = [...playing[reason]];
  playing[reason] = new Set(pictures);
  for (const img of pictures) playPicture(img);
  for (const img of before) if (!picturePlays(img)) holdPicture(img);
}

function pictureUnder(target) {
  const cover = target.closest(".still-cover");
  return cover ? cover.previousElementSibling : target.closest("img");
}

function picturesAt(target) {
  if (!(target instanceof Element)) return [];
  const holder = target.closest(PICTURE_HOLDER);
  if (holder && !holder.matches(".msg")) return [...holder.querySelectorAll("img")];
  return [pictureUnder(target)].filter(Boolean);
}

function picturesIn(node) {
  if (!(node instanceof Element)) return [];
  return node.matches("img") ? [node] : [...node.querySelectorAll("img")];
}

function dropLeftovers(parent) {
  for (const extra of parent.querySelectorAll(":scope > .still-cover, :scope > .still-tag")) {
    if (!extra.previousElementSibling?.matches("img, .still-cover")) extra.remove();
  }
}

function pictureChanges(records) {
  for (const record of records) {
    if (record.type === "attributes") holdPicture(record.target);
    for (const node of record.addedNodes) {
      picturesIn(node).forEach(holdPicture);
    }
    if ([...record.removedNodes].some(node => node.nodeName === "IMG")) dropLeftovers(record.target);
  }
}

const pictureWatch = typeof MutationObserver === "undefined" ? null : new MutationObserver(pictureChanges);

function pictureSettled(e) {
  const img = e.target;
  if (img?.nodeName !== "IMG") return;
  if (stillPictures.settling.delete(img)) {
    e.stopImmediatePropagation();
    if (e.type === "error" && stillPictures.held.has(img)) {
      stillPictures.made.set(img.src, null);
      playPicture(img);
    }
    return;
  }
  if (e.type === "load") holdPicture(img);
}

function wirePicturePlay() {
  document.addEventListener("load", pictureSettled, true);
  document.addEventListener("error", pictureSettled, true);
  document.addEventListener("pointerdown", e => { stillPictures.touch = e.pointerType === "touch"; }, true);
  document.addEventListener("pointerover", e => {
    if (stillPictures.on && e.pointerType !== "touch") setPlaying("hover", picturesAt(e.target));
  }, true);
  document.addEventListener("pointerout", e => {
    if (stillPictures.on && !e.relatedTarget) setPlaying("hover", []);
  }, true);
  document.addEventListener("focusin", e => {
    if (!stillPictures.on) return;
    const seen = e.target.matches(":focus-visible") && e.target.matches(PLAYS_ON_FOCUS);
    setPlaying("focus", seen ? picturesIn(e.target) : []);
  }, true);
  document.addEventListener("focusout", () => {
    if (stillPictures.on) setPlaying("focus", []);
  }, true);
  document.addEventListener("click", e => {
    if (!stillPictures.on || !stillPictures.touch || !e.isTrusted) return;
    const tapped = picturesAt(e.target);
    setPlaying("tap", tapped.some(img => stillPictures.playing.tap.has(img)) ? [] : tapped);
  }, true);
}

function syncStillPictures() {
  const on = lessMotion();
  if (on === stillPictures.on) return;
  stillPictures.on = on;
  if (on) {
    pictureWatch.observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["src"] });
    document.querySelectorAll("img").forEach(holdPicture);
    return;
  }
  pictureWatch.disconnect();
  for (const reason of Object.keys(stillPictures.playing)) stillPictures.playing[reason] = new Set();
  for (const ref of stillPictures.shown) if (ref.deref()) playPicture(ref.deref());
  stillPictures.shown = [];
  document.querySelectorAll(".still-cover, .still-tag").forEach(extra => extra.remove());
}

if (typeof document !== "undefined") wirePicturePlay();

if (typeof module !== "undefined" && module.exports) {
  module.exports = { pictureMoves, pictureSource };
}
