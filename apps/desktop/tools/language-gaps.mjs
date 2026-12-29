import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { DEFAULT_LANGUAGE, availableLanguages, missingKeys, registerLocale, t } = require("../ui/scripts/i18n.js");

const languages = availableLanguages();
for (const { code } of languages) registerLocale(code, require(`../ui/scripts/locales/${code}.js`));

for (const { code, label } of languages.filter(language => language.code !== DEFAULT_LANGUAGE)) {
  const missing = missingKeys(code);
  const leftover = missingKeys(DEFAULT_LANGUAGE, code);
  console.log(`${label} (${code}): ${missing.length} to translate, ${leftover.length} to remove`);
  for (const key of missing) console.log(`  + ${key}: ${JSON.stringify(t(key, null, DEFAULT_LANGUAGE))}`);
  for (const key of leftover) console.log(`  - ${key}`);
}
