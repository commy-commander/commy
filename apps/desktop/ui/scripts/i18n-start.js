function startingLanguage(raw) {
  try {
    const saved = JSON.parse(raw);
    return saved && typeof saved.language === "string" ? saved.language : DEFAULT_LANGUAGE;
  } catch {
    return DEFAULT_LANGUAGE;
  }
}

function wordingPlatform(nav) {
  const mac = /mac/i.test((nav && nav.platform) || "") && !((nav && nav.maxTouchPoints) > 1);
  return mac ? "mac" : null;
}

function localeAddress(loader, code) {
  return (loader && loader.getAttribute(`data-locale-${code}`)) || `scripts/locales/${code}.js`;
}

function loadLocaleBeforeNextScript(page, code) {
  awaitLanguage(code);
  page.write(`<script src="${localeAddress(page.currentScript, code)}"></script>`);
}

if (typeof document !== "undefined") {
  setPlatform(wordingPlatform(navigator));
  let raw = null;
  try { raw = localStorage.getItem("commy.accessibility"); } catch {}
  const language = startingLanguage(raw);
  if (language !== DEFAULT_LANGUAGE && isOffered(language)) {
    document.documentElement.lang = language;
    loadLocaleBeforeNextScript(document, language);
  }
}

if (typeof module !== "undefined" && module.exports) module.exports = { startingLanguage, wordingPlatform, localeAddress, loadLocaleBeforeNextScript };
