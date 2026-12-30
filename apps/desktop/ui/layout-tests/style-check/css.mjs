import { readFileSync } from "node:fs";
import { coloursIn } from "./measure.mjs";

const LAYOUT_PROPERTIES = /^(width|height|min-width|min-height|max-width|max-height|margin(-\w+)*|padding(-\w+)*|border(-(top|right|bottom|left))?-width|border(-(top|right|bottom|left))?|font-size|font-weight|font|letter-spacing|line-height|gap|row-gap|column-gap|inset|top|right|bottom|left|flex-basis|grid-template-columns|grid-template-rows)$/;
const MOVING_STATES = /:(hover|active)(?![\w-])/;
const SIZELESS_BORDER = /^(none|0|0px)?\s*(solid|dashed|dotted)?\s*(transparent|var\([^)]*\)|#[0-9a-f]+|rgba?\([^)]*\)|currentcolor)?$/i;

export function linkedSheets(indexHtml) {
  return [...indexHtml.matchAll(/<link rel="stylesheet"[^>]*href="(styles\/[^"]+\.css)"/g)].map(match => match[1]);
}

export function declarations(css) {
  const text = css.replace(/\r\n/g, "\n").replace(/\/\*[\s\S]*?\*\//g, comment => comment.replace(/[^\n]/g, " "));
  const out = [];
  const stack = [];
  let start = 0;
  let line = 1;
  let lineAtStart = 1;
  let depthOfString = null;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (ch === "\n") line++;
    if (depthOfString) {
      if (ch === depthOfString && text[i - 1] !== "\\") depthOfString = null;
      continue;
    }
    if (ch === '"' || ch === "'") {
      depthOfString = ch;
      continue;
    }
    if (ch === "{") {
      stack.push(text.slice(start, i).trim());
      start = i + 1;
      lineAtStart = line;
    } else if (ch === ";" || ch === "}") {
      const chunk = text.slice(start, i);
      const colon = chunk.indexOf(":");
      const selector = [...stack].reverse().find(part => !part.startsWith("@")) || "";
      if (colon > 0 && stack.length) {
        const property = chunk.slice(0, colon).trim();
        const value = chunk.slice(colon + 1).trim();
        if (/^-{0,2}[\w-]+$/.test(property)) {
          const leading = chunk.slice(0, chunk.length - chunk.trimStart().length).split("\n").length - 1;
          out.push({ selector, property: property.toLowerCase(), value, line: lineAtStart + leading, at: stack.filter(part => part.startsWith("@")) });
        }
      }
      if (ch === "}") stack.pop();
      start = i + 1;
      lineAtStart = line;
    }
  }
  return out;
}

export function missingEmojiFace(list) {
  return list.filter(d => /^(--font[\w-]*|font-family|font)$/.test(d.property))
    .filter(d => !/^inherit$/.test(d.value) && !/var\(--font[\w-]*[,)]/.test(d.value) && /,|"/.test(d.value))
    .filter(d => !/"Commy Emoji", .+, "Commy Keycaps"/.test(d.value))
    .filter(d => !d.at.some(at => at.startsWith("@font-face")));
}

export function splitSelectors(selector) {
  const parts = [];
  let depth = 0, start = 0;
  for (let i = 0; i < selector.length; i++) {
    const ch = selector[i];
    if (ch === "(" || ch === "[") depth++;
    else if (ch === ")" || ch === "]") depth--;
    else if (ch === "," && depth === 0) {
      parts.push(selector.slice(start, i).trim());
      start = i + 1;
    }
  }
  parts.push(selector.slice(start).trim());
  return parts.filter(Boolean);
}

export function movingSelectors(selector) {
  const parts = splitSelectors(selector);
  const resting = new Set(parts.filter(part => !MOVING_STATES.test(part)).map(part => part.replace(/\s+/g, " ")));
  return parts.filter(part => MOVING_STATES.test(part))
    .filter(part => !/::?(before|after)\s*$/.test(part))
    .filter(part => !resting.has(part.replace(/:(hover|active)(?![\w-])/g, "").replace(/\s+/g, " ")));
}

export function hoverMovesLayout(list) {
  return list.filter(d => LAYOUT_PROPERTIES.test(d.property) && movingSelectors(d.selector).length > 0)
    .filter(d => !(/^border(-(top|right|bottom|left))?$/.test(d.property) && SIZELESS_BORDER.test(d.value.replace(/\s*!important$/, ""))))
    .filter(d => !(d.property === "font" && !/\d/.test(d.value)));
}

export function literalColours(list) {
  return list.filter(d => !d.property.startsWith("--") && coloursIn(d.value).length > 0);
}

export function staticFindings(uiRoot) {
  const html = readFileSync(new URL("index.html", uiRoot), "utf8");
  const findings = [];
  const colourCounts = {};
  for (const sheet of linkedSheets(html)) {
    const list = declarations(readFileSync(new URL(sheet, uiRoot), "utf8"));
    const where = d => `${sheet}:${d.line}`;
    for (const d of missingEmojiFace(list)) findings.push({ rule: "emoji-face", layout: "css", screen: sheet, what: `${d.selector} { ${d.property}: ${d.value} } does not start with \"Commy Emoji\" and carry \"Commy Keycaps\"`, where: where(d), key: `${sheet}|${d.selector}|${d.property}` });
    for (const d of hoverMovesLayout(list)) {
      const moving = movingSelectors(d.selector).join(", ");
      findings.push({ rule: "steady-hover", layout: "css", screen: sheet, what: `${moving} changes ${d.property} to ${d.value}`, where: where(d), key: `${sheet}|${moving}|${d.property}` });
    }
    const literals = literalColours(list);
    if (literals.length) colourCounts[sheet] = literals.length;
  }
  for (const [sheet, count] of Object.entries(colourCounts)) {
    findings.push({ rule: "token-colours", layout: "css", screen: sheet, what: `${count} ${count === 1 ? "declaration uses" : "declarations use"} a literal colour instead of a token`, where: sheet, key: sheet, count });
  }
  return findings;
}
