const SOUND_SEARCH_SHOWN_FROM = 13;

function soundSearchWords(query) {
  return String(query || "").toLowerCase().replace(/[_-]+/g, " ").split(/\s+/).filter(Boolean);
}

function soundMatches(query, ...names) {
  const words = soundSearchWords(query);
  if (!words.length) return true;
  const haystack = names.map(name => String(name || "").toLowerCase().replace(/[_-]+/g, " ")).join(" ");
  return words.every(word => haystack.includes(word));
}

function soundSearchWanted(count) {
  return count >= SOUND_SEARCH_SHOWN_FROM;
}

function filterSoundGrid(grid, query) {
  let section = null;
  let sectionName = "";
  let sectionShown = 0;
  let shown = 0;
  const closeSection = () => {
    if (section) section.classList.toggle("hidden", sectionShown === 0);
  };
  for (const node of grid.children) {
    if (node.classList.contains("sb-section")) {
      closeSection();
      section = node;
      sectionName = node.textContent;
      sectionShown = 0;
    } else if (node.classList.contains("sb-sound") && !node.classList.contains("sb-plus")) {
      const match = soundMatches(query, node.dataset.search || node.textContent, sectionName);
      node.classList.toggle("hidden", !match);
      if (match) {
        sectionShown += 1;
        shown += 1;
      }
    } else if (node.classList.contains("sb-empty") || node.classList.contains("sb-plus")) {
      node.classList.toggle("hidden", soundSearchWords(query).length > 0);
    }
  }
  closeSection();
  return shown;
}

if (typeof module !== "undefined") {
  module.exports = { SOUND_SEARCH_SHOWN_FROM, soundSearchWords, soundMatches, soundSearchWanted, filterSoundGrid };
}
