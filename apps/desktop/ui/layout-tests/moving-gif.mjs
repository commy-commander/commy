const RED_THEN_BLUE = [0xff, 0, 0, 0, 0, 0xff];
const WAIT = [0x21, 0xf9, 4, 0, 10, 0, 0, 0];
const FRAME = [0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2];

export function gifOf(frames) {
  const pictures = Array.from({ length: frames }, (_, i) => [...WAIT, ...FRAME, i % 2 ? 0x4c : 0x44, 1, 0]).flat();
  const loop = [0x21, 0xff, 11, ...Buffer.from("NETSCAPE2.0"), 3, 1, 0, 0, 0];
  return Buffer.from([...Buffer.from("GIF89a"), 1, 0, 1, 0, 0x80, 0, 0, ...RED_THEN_BLUE, ...loop, ...pictures, 0x3b]);
}

export const asData = (bytes, mime = "image/gif") => `data:${mime};base64,${bytes.toString("base64")}`;
