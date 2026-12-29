let inviteLinkBusy = false;
let pendingInvite = null;
let invitePasswordLink = null;
const invitePictures = new Map();
const INVITE_NEEDS_PASSWORD = "This invite needs a password";
const WRONG_INVITE_PASSWORD = /^(?:That password is not right|Too many wrong passwords)/;

async function openInviteLink(link, password = null, fail = toast) {
  if (inviteLinkBusy) return;
  inviteLinkBusy = true;
  try {
    const invite = await invoke("resolve_invite_link", { link, password });
    if (await openJoinedInvite(invite)) return;
    pendingInvite = invite;
    $("invite-link-name").textContent = serverShownName(invite.server_name);
    paintInvitePicture($("invite-link-icon"), invite);
    const hero = $("invite-link-hero");
    hero.style.backgroundImage = invite.background ? `url("${invite.background}")` : "";
    $("modal-invite-link").classList.toggle("has-hero", Boolean(invite.background));
    const expires = invite.expires_at ? new Date(invite.expires_at) : null;
    $("invite-link-host").textContent = inviteFromText(invite.host, expires);
    const warning = $("invite-link-warning");
    const warningText = inviteWarningText(invite);
    warning.classList.toggle("hidden", !warningText);
    if (warningText) warning.textContent = warningText;
    const learn = $("invite-link-learn");
    learn.classList.toggle("hidden", !warningText);
    $("invite-link-join").textContent = inviteJoinLabel(invite);
    showModal("modal-invite-link");
  } catch (e) {
    const text = String(e);
    if (text === INVITE_NEEDS_PASSWORD) askInvitePassword(link, "");
    else if (password && WRONG_INVITE_PASSWORD.test(text)) askInvitePassword(link, text);
    else {
      if (password) hideModals();
      fail(text);
    }
  } finally {
    inviteLinkBusy = false;
  }
}

function paintInvitePicture(node, invite) {
  if (invite.picture) showServerPicture(node, invite.picture);
  else showServerInitials(node, serverShownName(invite.server_name));
}

function rememberInvitePicture(invite, summary) {
  if (invite.picture && summary && summary.id) invitePictures.set(summary.id, invite.picture);
}

function askInvitePassword(link, problem) {
  invitePasswordLink = link;
  const note = $("invite-password-note");
  note.textContent = problem || t("ui.ask-whoever-sent-you-the-link");
  note.classList.toggle("error", Boolean(problem));
  $("invite-password-input").value = "";
  showModal("modal-invite-password");
  setTimeout(() => focusFieldUnlessTouch($("invite-password-input")), 0);
}

function sendInvitePassword() {
  const password = $("invite-password-input").value.trim();
  if (!invitePasswordLink || !password) return;
  openInviteLink(invitePasswordLink, password);
}

function inviteJoinLabel(invite) {
  return inviteAsksTrust(invite) ? t("ui.trust-and-join") : t("ui.join-server");
}

function showIdentitySettling(settling) {
  const button = $("invite-link-join");
  if (!pendingInvite || !button.disabled) return;
  button.textContent = settling ? t("ui.setting-up-identity") : inviteJoinLabel(pendingInvite);
}

async function openJoinedInvite(invite) {
  const joined = (state.servers || []).find(server => server.id === invite.server_id && !server.host_removed);
  if (!joined) return false;
  pendingInvite = null;
  if (!$("modal-invite-link").classList.contains("hidden")) hideModals();
  await selectServer(joined.id);
  return true;
}

async function trustInviteHost(invite) {
  if (inviteAsksTrust(invite)) await invoke("trust_sync_host", { host: invite.community_host.origin });
}

async function joinPendingInvite(again) {
  const invite = pendingInvite;
  if (!invite) return;
  const button = $("invite-link-join");
  button.disabled = true;
  const watch = watchAway(document);
  try {
    await trustInviteHost(invite);
    const summary = await invoke("join_server", { ticket: invite.ticket, link: invite.link });
    rememberInvitePicture(invite, summary);
    pendingInvite = null;
    hideModals();
    await enterJoinedServer(summary);
  } catch (e) {
    const retry = () => pendingInvite === invite && joinPendingInvite(true);
    if (again === true || !joinAgainWhenBack(document, watch, retry)) toast(String(e));
  } finally {
    watch.stop();
    button.disabled = false;
  }
}

function inviteCardMark() {
  const mark = el("div", "invite-card-mark");
  const studio = document.documentElement.dataset.look === "studio" && typeof studioIconNode === "function";
  mark.appendChild(studio ? studioIconNode("user-plus", 21, false) : svgIcon("serverAdd", 18));
  return mark;
}

function inviteLinkCard(link) {
  const card = el("div", "invite-card");
  card.appendChild(inviteCardMark());
  const text = el("div", "invite-card-text");
  text.appendChild(el("div", "invite-card-title", t("ui.you-ve-been-invited-to-join-a-server")));
  const host = (/^commy(?:-beta)?:\/\/i\/([^/]+)\//i.exec(link) || [])[1] || (/^https?:\/\/([^/]+)/i.exec(link) || [])[1] || "";
  text.appendChild(el("div", "invite-card-sub", host ? t("ui.invite-link-from", { host }) : t("ui.invite-link")));
  card.appendChild(text);
  const join = el("button", "btn-primary btn-small", t("ui.join"));
  join.onclick = () => openInviteLink(link);
  card.appendChild(join);
  return card;
}

const INVITE_EXPIRY_NAMES = { "15m": [15, "minute"], "1h": [1, "hour"], "4h": [4, "hour"], "12h": [12, "hour"], "1d": [1, "day"], "7d": [7, "day"], "30d": [30, "day"] };
const ONE_PERSON = 1;
let inviteExpiry = "7d";
let inviteLinkShown = false;

function inviteFromText(host, expires) {
  if (!expires) return t("ui.invite-from-never-expires", { host });
  if (isNaN(expires)) return t("ui.invite-from", { host });
  return t("ui.invite-from-expires", { host, date: expires.toLocaleDateString(dateLocale(), { month: "long", day: "numeric" }) });
}

function inviteExpiryText(expiresAt) {
  if (!expiresAt) return t("ui.this-link-never-expires");
  const at = new Date(expiresAt);
  if (isNaN(at)) return "";
  const soon = at - Date.now() < 36 * 3600e3;
  const when = soon
    ? at.toLocaleTimeString(dateLocale(), { hour: "numeric", minute: "2-digit" })
    : at.toLocaleDateString(dateLocale(), { month: "long", day: "numeric" });
  return soon && at.getDate() !== new Date().getDate()
    ? t("ui.this-link-expires-tomorrow-at", { when })
    : t(soon ? "ui.this-link-expires-at" : "ui.this-link-expires-on", { when });
}

function renderInviteExpiryPick(isPublic) {
  const pick = $("invite-expiry-pick");
  pick.innerHTML = "";
  for (const btn of $("invite-expiry").querySelectorAll("button")) {
    if (btn.dataset.expires === "never" && !isPublic) continue;
    const option = el("option", "", btn.textContent.trim());
    option.value = btn.dataset.expires;
    pick.appendChild(option);
  }
  pick.value = inviteExpiry;
}

function renderInviteExpiry() {
  const isPublic = Boolean(state.currentServer?.public);
  if (inviteExpiry === "never" && !isPublic) inviteExpiry = "7d";
  $("invite-expiry-never").classList.toggle("hidden", !isPublic);
  for (const btn of $("invite-expiry").querySelectorAll("button")) {
    const on = btn.dataset.expires === inviteExpiry;
    btn.classList.toggle("active", on);
    btn.setAttribute("aria-checked", String(on));
  }
  renderInviteExpiryPick(isPublic);
  const key = inviteKeyLabels().dialog;
  $("invite-link-copy").textContent = key;
  $("invite-link-plain").classList.toggle("hidden", !inviteShareHere());
  $("modal-invite").classList.toggle("link-made", inviteLinkShown);
  if (!inviteLinkShown) {
    $("invite-expiry-note").textContent = inviteExpiry === "never"
      ? t("ui.invite-key-never-expires", { key })
      : t("ui.invite-key-lasts", { key, value: durationText(...INVITE_EXPIRY_NAMES[inviteExpiry]) });
  }
}

function showInviteCode(open) {
  $("modal-invite").classList.toggle("code-open", open);
  $("invite-code-toggle").setAttribute("aria-expanded", String(open));
}

function resetInviteDialog() {
  inviteLinkShown = false;
  showInviteCode(false);
  renderInviteExpiry();
}

async function makeInviteLink() {
  const invite = await invoke("create_invite_link", { serverId: state.currentServer.id, expires: inviteExpiry, uses: ONE_PERSON });
  $("invite-text").value = invite.url;
  $("invite-expiry-note").textContent = inviteExpiryText(invite.expires_at);
  inviteLinkShown = true;
  $("modal-invite").classList.add("link-made");
  return invite.url;
}

async function giveInviteLink(button, share) {
  if (!state.currentServer) return;
  button.disabled = true;
  try {
    const url = await makeInviteLink();
    if (share) await shareFullInviteLink(url, state.currentServer?.name, button);
    else {
      await navigator.clipboard.writeText(url);
      toast(t("ui.invite-link-copied"));
    }
  } catch (e) {
    toast(String(e));
  } finally {
    button.disabled = false;
  }
}

function copyInviteLink() {
  return giveInviteLink($("invite-link-copy"), Boolean(inviteShareHere()));
}

async function pickInviteExpiry(expires) {
  if (expires === inviteExpiry) return;
  inviteExpiry = expires;
  renderInviteExpiry();
  if (inviteLinkShown && state.currentServer) {
    try {
      await makeInviteLink();
    } catch (e) {
      toast(String(e));
    }
  }
}

for (const btn of $("invite-expiry").querySelectorAll("button")) {
  btn.onclick = () => pickInviteExpiry(btn.dataset.expires);
}
$("invite-expiry-pick").onchange = e => pickInviteExpiry(e.target.value);
$("invite-link-plain").onclick = () => giveInviteLink($("invite-link-plain"), false);
$("invite-code-toggle").onclick = () => showInviteCode(!$("modal-invite").classList.contains("code-open"));
$("invite-code-copy").onclick = () => $("invite-copy").click();

const ONBOARDING_MODALS = ["modal-signin", "modal-claim", "modal-username"];

function onboardingDone() {
  if (!state.user) return false;
  if ($("modal-backdrop").classList.contains("hidden")) return true;
  return ONBOARDING_MODALS.every(id => $(id).classList.contains("hidden"));
}

async function takePendingInviteLink() {
  if (!IS_TAURI || !onboardingDone()) return false;
  const link = await invoke("take_pending_invite_link").catch(() => null);
  if (!link) return false;
  await openInviteLink(link);
  return true;
}

$("invite-link-join").onclick = joinPendingInvite;
$("invite-link-cancel").onclick = () => {
  pendingInvite = null;
  hideModals();
};
$("invite-link-copy").onclick = copyInviteLink;
$("invite-password-go").onclick = sendInvitePassword;
$("invite-password-input").onkeydown = e => {
  if (e.key === "Enter") sendInvitePassword();
};
$("invite-password-cancel").onclick = () => {
  invitePasswordLink = null;
  hideModals();
};

if (IS_TAURI) {
  window.__TAURI__.event.listen("invite-link", () => takePendingInviteLink());
}
