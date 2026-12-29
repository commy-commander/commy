const NAMED_ROLES = new Set(["button", "link", "textbox", "searchbox", "combobox", "checkbox", "radio", "switch", "slider", "spinbutton", "menuitem", "menuitemcheckbox", "menuitemradio", "tab", "option", "listbox", "dialog", "alertdialog", "menu", "image", "img", "ColorWell"]);
const SAYS_SOMETHING = /[\p{L}\p{N}\p{Extended_Pictographic}]/u;

const sessions = new WeakMap();

async function sessionOf(page) {
  if (!sessions.has(page)) {
    const session = await page.context().newCDPSession(page);
    await session.send("DOM.enable");
    await session.send("Accessibility.enable");
    sessions.set(page, session);
  }
  return sessions.get(page);
}

function pathInPage() {
  const parts = [];
  for (let el = this; el && el !== document.body && parts.length < 3; el = el.parentElement) {
    const classes = typeof el.className === "string" ? el.className.trim().split(/\s+/).filter(name => name && !/^(is-|on$|open$|active$|hidden$|lit$|pressed$)/.test(name)).slice(0, 2) : [];
    parts.unshift(`${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ""}${classes.map(name => `.${name}`).join("")}`);
    if (el.id) break;
  }
  return parts.join(" > ");
}

async function pathOf(session, backendNodeId) {
  const { object } = await session.send("DOM.resolveNode", { backendNodeId });
  const { result } = await session.send("Runtime.callFunctionOn", { objectId: object.objectId, returnByValue: true, functionDeclaration: pathInPage.toString() });
  await session.send("Runtime.releaseObject", { objectId: object.objectId });
  return result.value;
}

export function isNameless(node) {
  if (node.ignored || !node.backendDOMNodeId || !NAMED_ROLES.has(node.role?.value)) return false;
  return !SAYS_SOMETHING.test(String(node.name?.value || ""));
}

export async function spokenNames(page) {
  const session = await sessionOf(page);
  const { nodes } = await session.send("Accessibility.getFullAXTree");
  const found = [];
  for (const node of nodes.filter(isNameless)) {
    const path = await pathOf(session, node.backendDOMNodeId).catch(() => null);
    if (path) found.push({ rule: "spoken-names", node: path, what: `a screen reader only says "${node.role.value}", with no name` });
  }
  return found;
}
