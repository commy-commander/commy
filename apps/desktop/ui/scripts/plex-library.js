const PLEX_FIELD_WORDS = { genre: ["ui.plex-genre", "ui.plex-any-genre"], decade: ["ui.plex-decade", "ui.plex-any-decade"], content_rating: ["ui.plex-rating", "ui.plex-any-rating"], resolution: ["ui.plex-quality", "ui.plex-any-quality"] };
const PLEX_STATUS_WORDS = { all: "ui.plex-status-all", unwatched: "ui.plex-status-unwatched", in_progress: "ui.plex-status-in-progress", watched: "ui.plex-status-watched" };
const PLEX_VIEW_WORDS = { all: "ui.plex-all", collections: "ui.plex-collections", categories: "ui.plex-categories" };
const PLEX_LIST_FANS = 24;
const PLEX_SHEET_SORTS = [["title", "ui.plex-sort-title"], ["added", "ui.plex-sort-added"], ["released", "ui.plex-sort-released"], ["watched", "ui.plex-sort-watched"], ["rating", "ui.plex-sort-rating"], ["runtime", "ui.plex-sort-runtime"]];

function plexSlim() {
  return document.documentElement.dataset.fit === "slim";
}

function plexKey(label, onClick, { primary = false, icon = null, className = "" } = {}) {
  const key = el("button", `plex-key${primary ? " primary" : ""}${className ? ` ${className}` : ""}`);
  key.type = "button";
  if (icon) key.appendChild(svgIcon(icon, 16));
  if (label) key.appendChild(el("span", null, label));
  key.title = label || t("ui.more");
  key.setAttribute("aria-label", label || t("ui.more"));
  key.onclick = onClick;
  return key;
}

function plexRuntime(ms) {
  if (!ms) return "";
  const { hours, minutes } = plexRuntimeParts(ms);
  return hours ? t("ui.plex-runtime-hm", { hours, minutes }) : t("ui.minutes-short", { count: Math.max(1, minutes) });
}

function plexClockTime(date) {
  return date.toLocaleTimeString(dateLocale(), { hour: "numeric", minute: "2-digit" });
}

function plexTitleCount(count) {
  return count === 1 ? t("ui.plex-title-count-one") : t("ui.plex-title-count-many", { count });
}

function plexLibraryFilters(key) {
  return plexCleanFilters(activityUi.plexBrowse.filters[key]);
}

function plexChoicesOf(key, field) {
  const found = activityUi.plexBrowse.choices[key];
  return (found && Array.isArray(found[field]) && found[field]) || [];
}

async function loadPlexChoices(key) {
  const browse = activityUi.plexBrowse;
  if (!browse.server || browse.choices[key]) return;
  const server = browse.server;
  browse.choices[key] = {};
  await Promise.all(PLEX_FIELDS.map(async field => {
    try {
      const found = await invoke("plex_browse", { server, place: { at: "choices", key, field } });
      if (activityUi.plexBrowse.server === server) activityUi.plexBrowse.choices[key][field] = found.choices || [];
    } catch {
      if (activityUi.plexBrowse.server === server) activityUi.plexBrowse.choices[key][field] = [];
    }
  }));
  if (activityUi.plexBrowse.server === server) renderPlexPicker();
}

function setPlexFilter(key, field, value) {
  const browse = activityUi.plexBrowse;
  browse.filters[key] = plexWithFilter(browse.filters[key], field, value);
  browsePlex(plexLibraryPlace(key));
}

function clearPlexFilters(key) {
  activityUi.plexBrowse.filters[key] = {};
  browsePlex(plexLibraryPlace(key));
}

function plexFieldSelect(key, field) {
  const choices = plexChoicesOf(key, field);
  const picked = plexLibraryFilters(key)[field] || "";
  const [label, any] = PLEX_FIELD_WORDS[field];
  const select = el("select", `plex-filter${picked ? " on" : ""}`);
  select.setAttribute("aria-label", t(label));
  const blank = el("option", null, t(any));
  blank.value = "";
  select.appendChild(blank);
  for (const choice of choices) {
    const option = el("option", null, choice.count ? `${plexChoiceLabel(field, choice)} (${choice.count})` : plexChoiceLabel(field, choice));
    option.value = choice.value;
    option.selected = choice.value === picked;
    select.appendChild(option);
  }
  select.classList.toggle("hidden", !choices.length);
  select.onchange = () => setPlexFilter(key, field, select.value);
  return select;
}

function plexStatusSegment(key) {
  const current = plexLibraryFilters(key).status || "all";
  const seg = el("div", "plex-seg");
  seg.setAttribute("role", "radiogroup");
  seg.setAttribute("aria-label", t("ui.plex-watch-status"));
  for (const status of PLEX_STATUSES) {
    const option = el("button", null, t(PLEX_STATUS_WORDS[status]));
    option.type = "button";
    option.setAttribute("role", "radio");
    option.setAttribute("aria-checked", String(status === current));
    option.onclick = () => status !== current && setPlexFilter(key, "status", status);
    seg.appendChild(option);
  }
  return seg;
}

function plexCountLine(key) {
  const browse = activityUi.plexBrowse;
  const line = el("span", "plex-count");
  if (typeof browse.total === "number") line.appendChild(el("span", null, plexTitleCount(browse.total)));
  if (plexFilterCount(browse.filters[key])) {
    const clear = el("button", "plex-clear", t("ui.plex-clear-filters"));
    clear.type = "button";
    clear.onclick = () => clearPlexFilters(key);
    line.appendChild(clear);
  }
  return line;
}

function plexSheetGroup(title, options, current, pick) {
  const group = el("div", "plex-sheet-group");
  group.appendChild(el("h4", null, title));
  const wrap = el("div", "plex-sheet-chips");
  for (const [value, label] of options) {
    const chip = el("button", "activity-plex-tab", label);
    chip.type = "button";
    chip.setAttribute("aria-pressed", String(value === current));
    chip.onclick = () => pick(value === current && value !== "all" ? "" : value);
    wrap.appendChild(chip);
  }
  group.appendChild(wrap);
  return group;
}

function plexFilterSheet(key) {
  const browse = activityUi.plexBrowse;
  const filters = plexLibraryFilters(key);
  const sheet = el("div", "plex-sheet");
  sheet.setAttribute("role", "dialog");
  sheet.setAttribute("aria-label", t("ui.plex-filters"));
  const head = el("div", "plex-sheet-head");
  head.appendChild(el("strong", null, t("ui.plex-filters")));
  if (plexFilterCount(filters)) {
    const clear = el("button", "plex-clear", t("ui.plex-clear-filters"));
    clear.type = "button";
    clear.onclick = () => clearPlexFilters(key);
    head.appendChild(clear);
  }
  sheet.appendChild(head);
  const body = el("div", "plex-sheet-body");
  body.appendChild(plexSheetGroup(t("ui.plex-watch-status"), PLEX_STATUSES.map(status => [status, t(PLEX_STATUS_WORDS[status])]), filters.status || "all", value => setPlexFilter(key, "status", value || "all")));
  for (const field of PLEX_FIELDS) {
    const choices = plexChoicesOf(key, field);
    if (!choices.length) continue;
    body.appendChild(plexSheetGroup(t(PLEX_FIELD_WORDS[field][0]), choices.map(choice => [choice.value, plexChoiceLabel(field, choice)]), filters[field] || "", value => setPlexFilter(key, field, value)));
  }
  body.appendChild(plexSheetGroup(t("ui.plex-sort"), PLEX_SHEET_SORTS.map(([value, word]) => [value, t(word)]), plexSort(), value => {
    setPlexSort(value || "title");
    browsePlex(plexLibraryPlace(key));
  }));
  sheet.appendChild(body);
  const done = plexKey(typeof browse.total === "number" ? t("ui.plex-show-titles", { count: browse.total }) : t("ui.plex-show-results"), () => {
    browse.sheet = false;
    renderPlexPicker();
  }, { primary: true, className: "plex-sheet-done" });
  sheet.appendChild(done);
  return sheet;
}

function renderPlexRefine(key) {
  const browse = activityUi.plexBrowse;
  const refine = $("activity-plex-refine");
  if (!key) {
    refine.replaceChildren();
    return;
  }
  if (plexSlim()) {
    const count = plexFilterCount(browse.filters[key]);
    const open = el("button", `plex-filter-key${count ? " on" : ""}`);
    open.type = "button";
    open.append(svgIcon("list", 14), el("span", null, count ? t("ui.plex-filters-count", { count }) : t("ui.plex-filters")));
    open.onclick = () => {
      browse.sheet = true;
      renderPlexPicker();
    };
    const parts = [open, plexStatusSegment(key), plexCountLine(key)];
    if (browse.sheet) {
      const shade = el("div", "plex-shade");
      shade.onclick = () => {
        browse.sheet = false;
        renderPlexPicker();
      };
      parts.push(shade, plexFilterSheet(key));
    }
    refine.replaceChildren(...parts);
    return;
  }
  refine.replaceChildren(...PLEX_FIELDS.map(field => plexFieldSelect(key, field)), plexStatusSegment(key), plexCountLine(key));
}

function plexViewTab(key, view) {
  const browse = activityUi.plexBrowse;
  const tab = el("button", "plex-view-tab", t(PLEX_VIEW_WORDS[view]));
  tab.type = "button";
  tab.setAttribute("role", "tab");
  const current = { library: "all", collections: "collections", categories: "categories" }[browse.place.at];
  tab.setAttribute("aria-selected", String(current === view));
  tab.onclick = () => {
    if (view === "all") browsePlex(plexLibraryPlace(key));
    else if (view === "collections") browsePlex({ at: "collections", key });
    else browsePlex({ at: "categories", key });
  };
  return tab;
}

function plexHue(text) {
  let hash = 0;
  for (const char of String(text)) hash = (hash * 31 + char.codePointAt(0)) % 360;
  return hash;
}

async function openPlexCategories(key) {
  const browse = activityUi.plexBrowse;
  browse.place = { at: "categories", key };
  browse.show = null;
  browse.page = null;
  browse.playlist = null;
  browse.items = [];
  browse.more = false;
  browse.total = null;
  browse.error = null;
  browse.busy = !browse.choices[key];
  renderPlexPicker();
  await loadPlexChoices(key);
  browse.busy = false;
  renderPlexPicker();
  const genres = plexChoicesOf(key, "genre").slice(0, PLEX_CATEGORY_FANS);
  const server = browse.server;
  await Promise.all(genres.map(async genre => {
    const fanKey = `${key}:${genre.value}`;
    if (browse.fans[fanKey]) return;
    browse.fans[fanKey] = [];
    try {
      const place = { ...plexLibraryPlace(key), size: PLEX_FAN_SIZE, sort: "added", filters: { genre: genre.value } };
      const found = await invoke("plex_browse", { server, place });
      browse.fans[fanKey] = found.items.map(item => item.art).filter(Boolean);
    } catch {
      browse.fans[fanKey] = [];
    }
    if (activityUi.plexBrowse.place.at === "categories") renderPlexPicker();
  }));
}

function plexCategoryTile(key, genre) {
  const tile = el("button", "activity-plex-item plex-group");
  tile.type = "button";
  tile.title = genre.title;
  tile.append(plexMosaic(activityUi.plexBrowse.fans[`${key}:${genre.value}`] || []), el("span", "activity-plex-name", genre.title));
  tile.appendChild(el("span", "activity-plex-sub", genre.count ? plexTitleCount(genre.count) : t("ui.plex-category")));
  tile.onclick = () => setPlexFilter(key, "genre", genre.value);
  const cell = el("li");
  cell.appendChild(tile);
  return cell;
}

function plexMosaic(srcs) {
  const art = el("span", "activity-plex-art plex-mosaic");
  const found = srcs.filter(Boolean);
  const shown = found.slice(0, found.length < PLEX_FAN_SIZE ? 1 : PLEX_FAN_SIZE);
  art.dataset.count = String(shown.length);
  for (const src of shown) {
    const img = el("img");
    img.alt = "";
    img.loading = "lazy";
    img.src = plexMediaUrl(src);
    img.onerror = () => img.remove();
    art.appendChild(img);
  }
  if (!shown.length) art.appendChild(svgIcon("movie", 18));
  return art;
}

function plexSeenMark(size = 14) {
  const mark = el("span", "plex-seen");
  mark.setAttribute("role", "img");
  mark.setAttribute("aria-label", t("ui.plex-watched"));
  mark.title = t("ui.plex-watched");
  mark.appendChild(svgIcon("check", size));
  return mark;
}

function plexCardMarks(art, item) {
  const left = plexTimeLeftMs(item);
  if (left) {
    const bar = el("span", "activity-plex-progress");
    const fill = el("span");
    fill.style.width = `${Math.max(2, plexShare(item))}%`;
    bar.appendChild(fill);
    art.appendChild(bar);
    return;
  }
  if (plexWatchState(item) === "watched") {
    art.classList.add("seen");
    art.appendChild(plexSeenMark());
  }
}

function renderPlexCategories(key) {
  const genres = plexChoicesOf(key, "genre");
  $("activity-plex-cats").replaceChildren(...genres.map(genre => plexCategoryTile(key, genre)));
  return genres.length;
}

async function openPlexPage(item) {
  const browse = activityUi.plexBrowse;
  if (!browse.server || !item || !item.key) return;
  const page = { key: item.key, item, details: null, similar: [], busy: true, error: null, menu: false };
  browse.page = page;
  browse.sheet = false;
  renderPlexPicker();
  const server = browse.server;
  const similar = invoke("plex_browse", { server, place: { at: "similar", key: item.key } }).then(found => found.items).catch(() => []);
  try {
    const found = await invoke("plex_browse", { server, place: { at: "details", key: item.key } });
    if (browse.page !== page) return;
    page.details = found.items[0] || null;
    if (!page.details) page.error = t("ui.nothing-here-yet");
  } catch (e) {
    if (browse.page !== page) return;
    page.error = String(e);
  }
  page.busy = false;
  renderPlexPicker();
  page.similar = (await similar).filter(other => other.key !== item.key);
  if (browse.page === page) renderPlexPicker();
}

function closePlexPage() {
  activityUi.plexBrowse.page = null;
  renderPlexPicker();
}

function plexBanner(item) {
  const banner = el("span", "plex-banner");
  const src = item.banner || item.art;
  banner.classList.toggle("from-poster", !item.banner);
  if (src) {
    const img = el("img");
    img.alt = "";
    img.decoding = "async";
    img.src = plexMediaUrl(src);
    img.onerror = () => {
      if (item.banner && item.art && img.dataset.fellBack !== "1") {
        img.dataset.fellBack = "1";
        banner.classList.add("from-poster");
        img.src = plexMediaUrl(item.art);
      } else {
        img.remove();
      }
    };
    banner.appendChild(img);
  }
  return banner;
}

function plexBadge(text) {
  return el("span", "plex-badge", text);
}

function plexFacts(item) {
  const facts = el("div", "plex-facts");
  const parts = [];
  if (item.kind === "show") {
    if (item.year) parts.push(String(item.year));
    if (item.seasons) parts.push(item.seasons === 1 ? t("ui.plex-seasons-count-one") : t("ui.plex-seasons-count-many", { count: item.seasons }));
  } else if (item.kind === "playlist" || item.kind === "collection") {
    parts.push(t(item.kind === "playlist" ? "ui.plex-playlist" : "ui.plex-collection"));
    if (item.children) parts.push(t("ui.plex-items-count", { count: item.children }));
    const length = plexRuntime(item.duration_ms);
    if (length) parts.push(length);
  } else {
    const year = item.year || plexYearOf(item.aired);
    if (year) parts.push(String(year));
    const runtime = plexRuntime(item.duration_ms);
    if (runtime) parts.push(runtime);
  }
  if (item.content_rating) parts.push(plexBadge(item.content_rating));
  const rating = plexRatingText(item.rating);
  if (rating) parts.push(rating);
  if (item.resolution) parts.push(plexBadge(plexResolutionLabel(item.resolution)));
  parts.forEach((part, i) => {
    if (i) facts.appendChild(el("span", "plex-dot", "•"));
    facts.appendChild(typeof part === "string" ? el("span", null, part) : part);
  });
  return facts;
}

function plexStatusPill(item, next) {
  const state = plexWatchState(item);
  const pill = el("span", `plex-status ${state}`);
  const ring = el("span", `plex-ring${state === "watched" ? " done" : ""}`);
  ring.style.setProperty("--share", `${plexShare(item)}%`);
  if (state === "watched") ring.appendChild(svgIcon("check", 13));
  pill.appendChild(ring);
  let words;
  if (["show", "playlist", "collection"].includes(item.kind) && item.episodes) {
    words = state === "watched" ? t("ui.plex-watched") : t("ui.plex-episodes-watched", { seen: item.watched_episodes || 0, count: item.episodes });
    if (item.kind === "show" && next && next.season != null && next.index != null && state !== "watched") words += ` · ${t("ui.plex-next-is", { season: next.season, number: next.index })}`;
  } else if (state === "in_progress") {
    const left = plexTimeLeftMs(item);
    words = t("ui.plex-left-ends", { left: plexRuntime(left), time: plexClockTime(plexEndsAt(Date.now(), left)) });
  } else {
    words = state === "watched" ? t("ui.plex-watched") : t("ui.plex-not-watched-yet");
  }
  pill.appendChild(el("span", null, words));
  return pill;
}

function plexGenres(item) {
  const genres = el("div", "plex-genres");
  genres.append(...(item.genres || []).slice(0, 4).map(name => el("span", null, name)));
  return genres;
}

async function startPlexTitle(key, title, resumeMs = 0) {
  const browse = activityUi.plexBrowse;
  activityUi.plexPick = { library: browse.server, item: key, title };
  if (activityUi.queueing) {
    try {
      queuePickedPlex();
    } catch (e) {
      toast(e.message || String(e));
    }
    return;
  }
  const activity = pickedActivity();
  await startActivity(activity);
  if (resumeMs && activityUi.run && activityUi.run.id === activity.id) {
    sendActivityInput({ playback: { playing: true, position: resumeMs / 1000, at: watchNow() } });
  }
}

function queuePlexTitles(items) {
  const playable = plexPlayableOnly(items);
  if (!playable.length) return;
  if (!mayQueuePlex(activityUi.run)) {
    toast(t("ui.join-to-add-to-the-queue"));
    return;
  }
  const server = activityUi.plexBrowse.server;
  for (const item of playable) changeQueue(queueAddChange(watchPlexSource(server, item.key, item.title), item.title));
  toast(t("ui.plex-added-to-up-next", { count: playable.length }));
}

async function playPlexTitles(items) {
  const playable = plexPlayableOnly(items);
  if (!playable.length) return;
  const [first, ...rest] = playable;
  await startPlexTitle(first.key, first.title, 0);
  if (rest.length && mayQueuePlex(activityUi.run)) {
    const server = activityUi.plexBrowse.server;
    for (const item of rest) changeQueue(queueAddChange(watchPlexSource(server, item.key, item.title), item.title));
  }
}

async function markPlexWatched(key, watched) {
  const browse = activityUi.plexBrowse;
  try {
    await invoke("plex_mark", { server: browse.server, item: key, watched });
    toast(t(watched ? "ui.plex-marked-watched" : "ui.plex-marked-unwatched"));
  } catch (e) {
    toast(String(e));
    return;
  }
  if (browse.page && browse.page.key === key) return openPlexPage(browse.page.item);
  if (browse.show && browse.show.key === key) return openPlexShow(browse.show.key, browse.show.title, browse.show.season, browse.show.art);
}

function plexMoreMenu(key, item, holder) {
  const menu = el("div", "plex-menu");
  const watched = plexWatchState(item) === "watched";
  const mark = el("button", null, t(watched ? "ui.plex-mark-unwatched" : "ui.plex-mark-watched"));
  mark.type = "button";
  mark.onclick = () => {
    holder.menu = false;
    markPlexWatched(key, !watched);
  };
  menu.appendChild(mark);
  return menu;
}

function plexMovieKeys(page, item) {
  const keys = el("div", "plex-keys");
  const resume = plexResumeMs(item);
  const queueing = Boolean(activityUi.queueing);
  const startWord = queueing ? t("ui.add-to-up-next") : resume ? t("ui.plex-resume-together-at", { time: plexClock(resume) }) : t("ui.plex-watch-together");
  keys.appendChild(plexKey(startWord, () => startPlexTitle(item.key, item.title, queueing ? 0 : resume), { primary: true, icon: queueing ? "plus" : "play" }));
  if (resume && !queueing) keys.appendChild(plexKey(t("ui.plex-start-over"), () => startPlexTitle(item.key, item.title, 0)));
  if (!queueing && mayQueuePlex(activityUi.run)) keys.appendChild(plexKey(t("ui.add-to-up-next"), () => queuePlexTitles([item]), { icon: "plus" }));
  keys.appendChild(plexKey("", () => {
    page.menu = !page.menu;
    renderPlexPicker();
  }, { icon: "more", className: "icon" }));
  return keys;
}

function plexPersonCard(person) {
  const card = el("span", "plex-person");
  const face = el("span", "plex-face");
  const initials = person.name.split(/\s+/).filter(Boolean).slice(0, 2).map(word => word[0]).join("").toUpperCase();
  face.style.setProperty("--face", `hsl(${plexHue(person.name)} 55% 42%)`);
  face.appendChild(el("span", null, initials));
  if (person.photo) {
    const img = el("img");
    img.alt = "";
    img.loading = "lazy";
    img.src = plexMediaUrl(person.photo);
    img.onerror = () => img.remove();
    face.appendChild(img);
  }
  card.append(face, el("b", null, person.name));
  if (person.role) card.appendChild(el("small", null, person.role));
  return card;
}

function plexInfoList(item) {
  const list = el("dl", "plex-info");
  const add = (word, value) => {
    if (!value) return;
    list.append(el("dt", null, t(word)), el("dd", null, value));
  };
  add("ui.plex-director", (item.directors || []).join(", "));
  add("ui.plex-studio", item.studio);
  add("ui.plex-audio", (item.audio_languages || []).join(", "));
  add("ui.plex-subtitles", (item.subtitle_languages || []).join(", "));
  return list;
}

function plexSimilarRow(items) {
  const section = el("section", "activity-plex-row");
  const head = el("div", "activity-plex-row-head");
  head.appendChild(el("h3", "activity-plex-row-title", t("ui.plex-more-like-this")));
  const strip = el("ul", "activity-plex-strip");
  strip.append(...items.map(item => plexItemRow(item)));
  section.append(head, strip);
  return section;
}

function plexHero(item, { back, keys, menu, next = null, poster = null }) {
  const hero = el("div", "plex-hero");
  const backKey = el("button", "plex-back");
  backKey.type = "button";
  backKey.title = t("ui.back");
  backKey.setAttribute("aria-label", t("ui.back"));
  backKey.appendChild(svgIcon("chevronLeft", 18));
  backKey.onclick = back;
  const info = el("div", "plex-hero-info");
  info.append(el("h3", "plex-title", item.name || item.title), plexFacts(item));
  if ((item.genres || []).length) info.appendChild(plexGenres(item));
  info.appendChild(plexStatusPill(item, next));
  if (item.summary) info.appendChild(el("p", "plex-summary", item.summary));
  info.appendChild(keys);
  if (menu) info.appendChild(menu);
  const cover = poster || plexArt("plex-poster", item.art);
  cover.classList.add("plex-poster");
  hero.append(plexBanner(item), backKey, cover, info);
  return hero;
}

function renderPlexPage() {
  const browse = activityUi.plexBrowse;
  const page = browse.page;
  const holder = $("activity-plex-page");
  if (!page) {
    holder.replaceChildren();
    return;
  }
  const item = page.details || page.item;
  const menu = page.menu ? plexMoreMenu(item.key, item, page) : null;
  const parts = [plexHero(item, { back: closePlexPage, keys: plexMovieKeys(page, item), menu })];
  if (page.details) {
    const body = el("div", "plex-page-body");
    const people = el("section", "plex-people");
    if ((item.cast || []).length) {
      people.append(el("h3", "activity-plex-row-title", t("ui.plex-cast")));
      const row = el("div", "plex-cast");
      row.append(...item.cast.slice(0, 12).map(plexPersonCard));
      people.appendChild(row);
    }
    body.append(people, plexInfoList(item));
    parts.push(body);
  }
  if (page.similar.length) parts.push(plexSimilarRow(page.similar));
  holder.replaceChildren(...parts);
}

async function loadPlexShowDetails(show) {
  const browse = activityUi.plexBrowse;
  try {
    const found = await invoke("plex_browse", { server: browse.server, place: { at: "details", key: show.key } });
    if (browse.show !== show) return;
    show.details = found.items[0] || null;
  } catch {
    if (browse.show !== show) return;
    show.details = null;
  }
  renderPlexPicker();
}

function plexShowKeys(show, details) {
  const keys = el("div", "plex-keys");
  const nextKey = plexNextEpisodeKey(details, show.list);
  const next = (details && details.next && details.next.key === nextKey ? details.next : null) || show.list.find(item => item.key === nextKey) || null;
  const queueing = Boolean(activityUi.queueing);
  const target = show.list.find(item => item.kind === "episode" && plexPicked(item)) || next;
  if (target) {
    const word = queueing ? t("ui.add-to-up-next") : target.season != null && target.index != null ? t("ui.plex-play-episode-together", { season: target.season, number: target.index }) : t("ui.plex-play-together");
    keys.appendChild(plexKey(word, () => startPlexTitle(target.key, target.title, queueing ? 0 : plexResumeMs(target)), { primary: true, icon: queueing ? "plus" : "play" }));
  }
  if (!queueing && mayQueuePlex(activityUi.run) && show.list.length) keys.appendChild(plexKey(t("ui.plex-add-season"), () => queuePlexTitles(show.list), { icon: "plus" }));
  keys.appendChild(plexKey("", () => {
    show.menu = !show.menu;
    renderPlexPicker();
  }, { icon: "more", className: "icon" }));
  return { keys, next };
}

function renderPlexShowHero() {
  const show = activityUi.plexBrowse.show;
  const hero = $("activity-plex-show-hero");
  const details = show && show.details;
  hero.classList.toggle("hidden", !details);
  $("activity-plex-show").classList.toggle("has-hero", Boolean(details));
  if (!details) {
    hero.replaceChildren();
    return;
  }
  const { keys, next } = plexShowKeys(show, details);
  const menu = show.menu ? plexMoreMenu(show.key, details, show) : null;
  hero.replaceChildren(plexHero(details, { back: closePlexShow, keys, menu, next }));
}

function plexEpisodeExtras(button, item) {
  const show = activityUi.plexBrowse.show;
  const still = button.querySelector(".activity-plex-still");
  const left = plexTimeLeftMs(item);
  if (still) plexCardMarks(still, item);
  const meta = button.querySelector(".activity-plex-episode-meta");
  const extra = [];
  const aired = item.aired ? new Date(`${item.aired}T12:00:00`) : null;
  if (aired && !Number.isNaN(aired.getTime())) extra.push(aired.toLocaleDateString(dateLocale(), { month: "short", day: "numeric", year: "numeric" }));
  if (left) extra.push(t("ui.plex-time-left", { left: plexRuntime(left) }));
  if (meta && extra.length) meta.textContent = [meta.textContent, ...extra].filter(Boolean).join(" · ");
  if (!left && plexWatchState(item) === "watched") button.appendChild(plexWatchedWord());
  if (show && plexNextEpisodeKey(show.details, show.list) === item.key) {
    button.classList.add("next");
    const text = button.querySelector(".activity-plex-episode-text");
    if (text) text.prepend(el("span", "plex-tag", t("ui.up-next")));
  }
}

function plexWatchedWord() {
  const word = el("span", "plex-watched-word");
  word.append(svgIcon("check", 13), el("span", null, t("ui.plex-watched")));
  return word;
}

async function openPlexPlaylist(item) {
  const browse = activityUi.plexBrowse;
  const playlist = { key: item.key, item, items: [], busy: true, error: null };
  browse.playlist = playlist;
  renderPlexPicker();
  try {
    const found = await invoke("plex_browse", { server: browse.server, place: { at: "playlist_items", key: item.key } });
    if (browse.playlist !== playlist) return;
    playlist.items = found.items;
  } catch (e) {
    if (browse.playlist !== playlist) return;
    playlist.error = String(e);
  }
  playlist.busy = false;
  renderPlexPicker();
}

function closePlexPlaylist() {
  activityUi.plexBrowse.playlist = null;
  renderPlexPicker();
}

function plexListCard(item) {
  const browse = activityUi.plexBrowse;
  const card = el("button", "activity-plex-item plex-group");
  card.type = "button";
  card.title = item.title;
  const own = item.art && !browse.broken[item.art];
  const art = own ? plexArt("activity-plex-art", item.art) : plexMosaic(browse.fans[`list:${item.key}`] || []);
  if (own) {
    const img = art.querySelector("img");
    if (img) img.onerror = () => {
      browse.broken[item.art] = true;
      loadPlexListFans([item]);
    };
  }
  plexCardMarks(art, item);
  card.append(art, el("span", "activity-plex-name", item.name || item.title));
  const meta = plexCardMeta(item);
  if (meta) card.appendChild(el("span", "activity-plex-sub", meta));
  card.onclick = () => openPlexPlaylist(item);
  const cell = el("li");
  cell.appendChild(card);
  return cell;
}

async function loadPlexListFans(lists) {
  const browse = activityUi.plexBrowse;
  const server = browse.server;
  const wanted = lists.filter(item => (!item.art || browse.broken[item.art]) && !browse.fans[`list:${item.key}`]).slice(0, PLEX_LIST_FANS);
  if (!wanted.length) return renderPlexPicker();
  await Promise.all(wanted.map(async item => {
    browse.fans[`list:${item.key}`] = [];
    try {
      const found = await invoke("plex_browse", { server, place: { at: "playlist_items", key: item.key } });
      browse.fans[`list:${item.key}`] = found.items.map(entry => entry.art).filter(Boolean).slice(0, PLEX_FAN_SIZE);
    } catch {
      browse.fans[`list:${item.key}`] = [];
    }
  }));
  if (activityUi.plexBrowse.server === server) renderPlexPicker();
}

function plexPlaylistRow(item, n) {
  const row = el("button", "plex-list-row");
  row.type = "button";
  row.title = item.title;
  const text = el("span", "plex-list-text");
  text.appendChild(el("span", "plex-list-name", item.kind === "episode" ? item.title : item.name || item.title));
  const left = plexTimeLeftMs(item);
  const kind = item.kind === "movie" ? [t("ui.plex-movie"), item.year ? String(item.year) : ""] : item.kind === "episode" && left ? [t("ui.plex-time-left", { left: plexRuntime(left) })] : [];
  text.appendChild(el("span", "plex-list-meta", [...kind, ...(item.genres || []).slice(0, 1)].filter(Boolean).join(" · ")));
  const thumb = plexArt("plex-list-thumb", plexWideArt(item));
  plexCardMarks(thumb, item);
  const end = !left && plexWatchState(item) === "watched" ? plexWatchedWord() : el("span", "plex-list-length", plexRuntime(item.duration_ms));
  row.append(el("span", "plex-list-num", String(n)), thumb, text, end);
  row.onclick = () => openPlexItem(item);
  return row;
}

function renderPlexPlaylist() {
  const browse = activityUi.plexBrowse;
  const playlist = browse.playlist;
  const holder = $("activity-plex-playlist");
  const lists = $("activity-plex-lists");
  const listing = !playlist && browse.place.at === "playlists";
  lists.classList.toggle("hidden", !listing);
  const found = listing ? browse.items.filter(item => item.kind === "playlist") : [];
  lists.replaceChildren(...found.map(plexListCard));
  if (listing && found.some(item => (!item.art || browse.broken[item.art]) && !browse.fans[`list:${item.key}`])) loadPlexListFans(found);
  holder.classList.toggle("hidden", !playlist);
  if (!playlist) {
    holder.replaceChildren();
    return;
  }
  holder.replaceChildren(plexPlaylistHero(playlist), plexPlaylistRows(playlist));
}

function plexPlaylistSummary(playlist) {
  const items = playlist.items;
  const seen = items.filter(item => plexWatchState(item) === "watched").length;
  const count = items.length || playlist.item.children || 0;
  return { ...playlist.item, kind: "playlist", children: count, episodes: count, watched_episodes: seen, duration_ms: plexListLength(items) || playlist.item.duration_ms };
}

function plexPlaylistHero(playlist) {
  const queueing = Boolean(activityUi.queueing);
  const keys = el("div", "plex-keys");
  if (!queueing) {
    keys.appendChild(plexKey(t("ui.plex-play-all-together"), () => playPlexTitles(playlist.items), { primary: true, icon: "play" }));
    keys.appendChild(plexKey(t("ui.plex-shuffle"), () => playPlexTitles(plexShuffled(playlist.items))));
  }
  if (mayQueuePlex(activityUi.run)) keys.appendChild(plexKey(t("ui.plex-add-all"), () => queuePlexTitles(playlist.items), { icon: "plus", primary: queueing }));
  const summary = plexPlaylistSummary(playlist);
  const posters = playlist.items.map(item => item.art).filter(Boolean);
  const own = summary.art && !activityUi.plexBrowse.broken[summary.art];
  const poster = own ? null : plexMosaic(posters);
  return plexHero({ ...summary, art: own ? summary.art : posters[0] || null, banner: null }, { back: closePlexPlaylist, keys, menu: null, poster });
}

function plexPlaylistRows(playlist) {
  const rows = el("div", "plex-list-rows");
  rows.append(...playlist.items.map((item, i) => plexPlaylistRow(item, i + 1)));
  return rows;
}

function plexCardMeta(item) {
  const left = plexTimeLeftMs(item);
  if (left) {
    const words = t("ui.plex-time-left", { left: plexRuntime(left) });
    return item.kind === "episode" && item.season != null && item.index != null ? `${t("ui.plex-episode-short", { season: item.season, number: item.index })} · ${words}` : words;
  }
  if (item.kind === "collection") return item.children ? plexTitleCount(item.children) : "";
  if (item.kind === "playlist") return [item.children ? t("ui.plex-items-count", { count: item.children }) : "", plexRuntime(item.duration_ms)].filter(Boolean).join(" · ");
  const watched = plexWatchState(item) === "watched";
  if (item.kind === "movie") {
    const parts = watched ? [t("ui.plex-watched"), item.year ? String(item.year) : ""] : [item.year ? String(item.year) : "", plexRuntime(item.duration_ms)];
    return parts.filter(Boolean).join(" · ") || null;
  }
  if (item.kind === "show" && watched) return t("ui.plex-watched");
  return null;
}

function plexWideArt(item) {
  return item.still || item.banner || item.art;
}

function paintPlexMenu(signedIn) {
  const browse = activityUi.plexBrowse;
  const menu = $("activity-plex-menu");
  const head = menu.parentElement;
  const key = $("activity-plex-menu-key");
  if (!signedIn) browse.menu = false;
  head.classList.toggle("menued", signedIn);
  head.classList.toggle("menu-open", signedIn && Boolean(browse.menu));
  key.classList.toggle("hidden", !signedIn);
  key.setAttribute("aria-expanded", String(Boolean(browse.menu)));
  if (!key.firstChild) key.appendChild(svgIcon("more", 18));
  key.onclick = () => {
    browse.menu = !browse.menu;
    paintPlexMenu(Boolean(browse.signedIn));
  };
  menu.onclick = event => {
    if (!event.target.closest("button")) return;
    browse.menu = false;
    head.classList.remove("menu-open");
    key.setAttribute("aria-expanded", "false");
  };
}

function renderPlexLibraryExtras() {
  const browse = activityUi.plexBrowse;
  const signedIn = Boolean(browse.signedIn);
  const browsing = signedIn && Boolean(browse.server);
  const page = browsing ? browse.page : null;
  const playlist = browsing && !page ? browse.playlist : null;
  const show = browsing && !page && !playlist ? browse.show : null;
  const covered = Boolean(page || playlist);
  const libraryKey = browsing && !show && !covered ? plexLibraryKeyOf(browse.place) : null;
  const categories = Boolean(libraryKey) && browse.place.at === "categories";
  $("modal-activities").classList.toggle("plex-paged", covered || Boolean(show && show.details));
  const views = $("activity-plex-views");
  views.classList.toggle("hidden", !libraryKey);
  views.replaceChildren(...(libraryKey ? PLEX_LIBRARY_VIEWS.map(view => plexViewTab(libraryKey, view)) : []));
  const listing = Boolean(libraryKey) && browse.place.at === "library";
  if (listing) loadPlexChoices(libraryKey);
  $("activity-plex-refine").classList.toggle("hidden", !listing);
  $("modal-activities").classList.toggle("plex-sheet-open", listing && Boolean(browse.sheet) && plexSlim());
  renderPlexRefine(listing ? libraryKey : null);
  $("activity-plex-unwatched").classList.toggle("hidden", listing);
  $("activity-plex-tools").classList.toggle("hidden", !listing && !(browsing && !show && !covered && browse.place.at === "search"));
  if (covered) {
    for (const id of ["activity-plex-places", "activity-plex-rows", "activity-plex-items", "activity-plex-more", "activity-plex-show", "activity-plex-kinds", "activity-plex-tools"]) $(id).classList.add("hidden");
  }
  const cats = $("activity-plex-cats");
  cats.classList.toggle("hidden", !categories);
  const tiles = categories ? renderPlexCategories(libraryKey) : 0;
  if (!categories) cats.replaceChildren();
  if (categories || browse.place.at === "playlists") {
    $("activity-plex-items").classList.add("hidden");
    $("activity-plex-more").classList.add("hidden");
  }
  $("activity-plex-page").classList.toggle("hidden", !page);
  renderPlexPage();
  renderPlexPlaylist();
  renderPlexShowHero();
  const note = $("activity-plex-note");
  if (page && page.error) note.textContent = page.error;
  else if (page && page.busy) note.textContent = t("ui.loading-from-plex");
  else if (playlist && playlist.error) note.textContent = playlist.error;
  else if (playlist && playlist.busy) note.textContent = t("ui.loading-from-plex");
  else if (covered) note.textContent = t("ui.plex-each-viewer-note");
  else if (categories) note.textContent = tiles ? t("ui.plex-each-viewer-note") : browse.busy ? t("ui.loading-from-plex") : t("ui.nothing-here-yet");
  else if (browsing && !show && browse.place.at === "playlists" && !browse.busy && !browse.error && !browse.items.length) note.textContent = t("ui.plex-no-playlists");
  else if (listing && !browse.busy && !browse.error && !browse.items.length && plexFilterCount(browse.filters[libraryKey])) note.textContent = t("ui.plex-no-filter-matches");
}
