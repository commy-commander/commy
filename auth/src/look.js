import { readFileSync } from "node:fs";

export const COLOR = {
  sky: "#0b0e24",
  pane: "#1a2042",
  well: "#252c55",
  heading: "#f1f2ff",
  text: "#d6d9f0",
  muted: "#a5abcc",
  faint: "#8e94b8",
  link: "#8f9cff",
  key: "#6273f8",
  keyTop: "#7686ff",
  keyBottom: "#5466f0",
  keyInk: "#ffffff",
};

export const TEXT_FONT = "Onest,'Segoe UI',-apple-system,BlinkMacSystemFont,Helvetica,Arial,sans-serif";
export const DISPLAY_FONT = "'Funnel Display',Onest,'Segoe UI',-apple-system,Helvetica,Arial,sans-serif";

export const PANE_RADIUS = "24px";

export const SKY_GLOW =
  "radial-gradient(1100px 820px at 88% -14%,rgba(118,134,255,.22),rgba(84,102,240,.08) 55%,transparent 78%)," +
  "radial-gradient(1000px 760px at -12% 112%,rgba(98,115,248,.18),rgba(98,115,248,.05) 55%,transparent 78%)";

function starLayer(fileName, offset, size) {
  const svg = readFileSync(new URL(`../assets/${fileName}`, import.meta.url)).toString("base64");
  return `url(data:image/svg+xml;base64,${svg}) ${offset} / ${size} ${size}`;
}

export const SKY_BACKGROUND = [
  SKY_GLOW,
  starLayer("sky-stars-a.svg", "0 0", "620px"),
  starLayer("sky-stars-b.svg", "310px 140px", "910px"),
  COLOR.sky,
].join(",");

export const KEY_STYLE = [
  `background-color:${COLOR.key}`,
  `background-image:linear-gradient(180deg,${COLOR.keyTop},${COLOR.keyBottom})`,
  "box-shadow:inset 0 1px 0 rgba(255,255,255,.26),0 6px 14px -6px rgba(84,102,240,.55)",
  "border-radius:999px",
].join(";");
