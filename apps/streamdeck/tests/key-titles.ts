import { actionId, CONTROL_KINDS, keyLook } from "../src/controls.ts";
import type { DeckStatus, VolumeTarget } from "../src/protocol.ts";
import { keyTitle } from "../src/sound-keys.ts";

export type KeyCase = { action: string; state: number; title: string };
export type ManifestAction = { UUID: string; Name: string; States: { Image: string }[] };

const LABELS = [undefined, "Gaming", "Supercalifragilistic Lounge", "🎮 Game night", "Ünïcödé Straße"];
const EMOJI = [undefined, "💥", "👨‍👩‍👧"];
const TARGETS: VolumeTarget[] = ["input", "output"];

const QUIET: DeckStatus = {
  muted: false,
  deafened: false,
  push_to_talk: false,
  voice: null,
  camera: false,
  sharing: false,
  output_volume: 1,
  input_gain: 1,
  input_device: null,
  output_device: null,
  user_volumes: [{ user: "u1", volume: 1 }],
  unread: 0,
  servers: [{ id: "s1", members: 40, online: 12, in_voice: 3 }],
};

const BUSY: DeckStatus = {
  muted: true,
  deafened: true,
  push_to_talk: true,
  voice: { server: "s1", channel: "c1" },
  camera: true,
  sharing: true,
  output_volume: 2,
  input_gain: 2,
  input_device: "Mic",
  output_device: "Mic",
  user_volumes: [{ user: "u1", volume: 2 }],
  unread: 5000,
  servers: [{ id: "s1", members: 99999, online: 12345, in_voice: 900 }],
};

export function everyKeyTitle(): KeyCase[] {
  const cases = new Map<string, KeyCase>();
  const add = (key: KeyCase) => cases.set(`${key.action}|${key.state}|${key.title}`, key);
  for (const kind of CONTROL_KINDS) {
    for (const label of LABELS) {
      for (const target of TARGETS) {
        for (const status of [null, QUIET, BUSY]) {
          const look = keyLook(kind, { server: "s1", channel: "c1", label, target, user: "u1", device: "Mic" }, status);
          add({ action: actionId(kind), state: look.state, title: look.title });
        }
      }
    }
  }
  for (const label of LABELS) {
    for (const emoji of EMOJI) add({ action: "chat.commy.soundboard.play", state: 0, title: keyTitle({ sound: "airhorn", label: label ?? "Airhorn", emoji }) });
  }
  return [...cases.values()];
}

const escape = (text: string) => text.replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c] ?? c);

export function keySheet(cases: KeyCase[], actions: ManifestAction[], image: (path: string) => string): string {
  const keys = cases.map(key => {
    const action = actions.find(item => item.UUID === key.action);
    const picture = action ? image(`${action.States[key.state].Image}.svg`) : "";
    return `<figure><div class="key"><img src="data:image/svg+xml;base64,${Buffer.from(picture).toString("base64")}" alt=""><span>${escape(key.title)}</span></div><figcaption>${escape(action?.Name ?? key.action)}${key.state ? " (on)" : ""}</figcaption></figure>`;
  });
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Stream Deck keys</title><style>
body{margin:0;padding:16px;background:#111;color:#ddd;font:13px/1.4 system-ui,sans-serif}
p{max-width:70ch}main{display:grid;grid-template-columns:repeat(auto-fill,minmax(96px,1fr));gap:14px}
figure{margin:0}.key{position:relative;width:72px;height:72px;border-radius:10px;overflow:hidden;background:#000}
.key img{width:72px;height:72px;display:block}.key span{position:absolute;left:0;right:0;bottom:4px;text-align:center;white-space:nowrap;font:600 9pt system-ui,sans-serif;color:#fff;text-shadow:0 0 2px #000,0 0 2px #000}
figcaption{font-size:11px;color:#999;margin-top:4px}
</style></head><body><h1>Stream Deck keys</h1><p>Every key picture with the titles the plugin sets, drawn at 72 px with a 9 pt title at the bottom the way the manifest asks. The Stream Deck app draws the title itself, so the font is an approximation: look for titles that run past the key's edges or sit on the icon.</p><main>${keys.join("")}</main></body></html>`;
}
