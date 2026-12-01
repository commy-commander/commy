"use strict";

function pasteAction({ files = [], text = "", imageLink = null } = {}) {
  if (!files.length) return { kind: "type" };
  if (String(text).trim()) return { kind: "type" };
  if (imageLink) return { kind: "link", url: imageLink };
  return { kind: "wait", files: [...files] };
}

function createWaitingFiles() {
  const byConversation = new Map();
  let nextId = 1;
  const list = key => byConversation.get(key) || [];
  return {
    list,
    add(key, files) {
      if (!key || !files.length) return list(key);
      const added = files.map(file => ({ id: nextId++, file }));
      byConversation.set(key, [...list(key), ...added]);
      return list(key);
    },
    remove(key, id) {
      const left = list(key).filter(item => item.id !== id);
      if (left.length) byConversation.set(key, left);
      else byConversation.delete(key);
      return left;
    },
    take(key) {
      const taken = list(key);
      byConversation.delete(key);
      return taken;
    },
    putBack(key, items) {
      if (!key || !items.length) return list(key);
      byConversation.set(key, [...items, ...list(key)]);
      return list(key);
    },
  };
}

function composerReady(text, waitingCount) {
  return String(text || "").trim().length > 0 || waitingCount > 0;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { pasteAction, createWaitingFiles, composerReady };
}
