const RELEASE_TAG = /^v?(\d+)\.(\d+)\.(\d+)(?:-[0-9A-Za-z.]*?(\d+))?$/;
const PRERELEASE_WITHOUT_NUMBER = /^v?\d+\.\d+\.\d+-/;
export const FINAL_BUILD = 1000;

export function pluginVersion(tag: string, fallback: string): string {
  const match = RELEASE_TAG.exec(tag.trim());
  if (!match) return fallback;
  const [, major, minor, patch, prerelease] = match;
  if (prerelease !== undefined) return `${major}.${minor}.${patch}.${Number(prerelease)}`;
  if (PRERELEASE_WITHOUT_NUMBER.test(tag.trim())) return fallback;
  return `${major}.${minor}.${patch}.${FINAL_BUILD}`;
}
