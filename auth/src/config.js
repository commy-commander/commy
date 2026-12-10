import { createHash } from "node:crypto";
import { normalizeAccessCode } from "./access.js";
import { PRIVATE_NETWORKS, trustedProxyList } from "./client-ip.js";
import { LINK_BLOCKLIST_PATH, linkBlocklistSources } from "./link-blocklist.js";
import { APP_RETURN_SCHEMES, appleAppSiteAssociation, assetLinks } from "./app-sign-in.js";
import { HOME_CARD_PATH } from "./home-card.js";
import { HOME_KEY_PATH } from "./home-keys.js";
import { MOVED_PATH, MOVED_SET_PATH } from "./moved.js";
import { PASS_ISSUE_PATH, PASS_KEYS_PATH } from "./passes.js";
import { RELAY_TICKET_PATH } from "./relay-ticket.js";
import { contactKind } from "./listing-checks.js";
import { BOT_INSTALL_PATH, BOT_LIST_PATH, BOT_REPORT_PATH } from "./bot-listing.js";
import { CREW_PROXY_PATH } from "./crew-proxy.js";
import { SERVER_BLOCKLIST_PATH } from "./server-blocklist.js";
import { SERVER_LIST_PATH } from "./server-list.js";
import { SERVER_PROOF_PATH } from "./server-proof.js";
import { loadListKey, loadServerKey } from "./server-key.js";

export const APPLE_ORIGIN = "https://appleid.apple.com";
export const CAPTCHA_PATH = "/commy/captcha";
const DEFAULT_PORT = 3001;
const SMTP_SUBMISSION_PORT = 587;
const SMTPS_IMPLICIT_TLS_PORT = 465;

function list(value) {
  return (value ?? "")
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
}

function validPort(n) {
  return Number.isInteger(n) && n > 0 && n <= 65535;
}

function stripSlash(url) {
  return url.replace(/\/+$/, "");
}

function oauthClient(env, prefix, warnings, uses) {
  const clientId = (env[`${prefix}_CLIENT_ID`] ?? "").trim();
  const clientSecret = (env[`${prefix}_CLIENT_SECRET`] ?? "").trim();
  if (clientId && clientSecret) return { clientId, clientSecret };
  if (clientId || clientSecret) {
    const missing = clientId ? `${prefix}_CLIENT_SECRET` : `${prefix}_CLIENT_ID`;
    warnings.push(`${missing} is empty, so ${uses} stays off until both ${prefix}_CLIENT_ID and ${prefix}_CLIENT_SECRET are set`);
  }
  return null;
}

const COMMY_IOS_APP = "chat.commy.mobile";
const COMMY_IOS_APP_ID = `U5SWV4RDXH.${COMMY_IOS_APP}`;
const CERT_FINGERPRINT = /^([0-9A-F]{2}:){31}[0-9A-F]{2}$/;

function appLinkScheme(env, errors) {
  const scheme = (env.APP_LINK_SCHEME ?? "").trim() || APP_RETURN_SCHEMES[0];
  if (APP_RETURN_SCHEMES.includes(scheme)) return scheme;
  errors.push(`APP_LINK_SCHEME must be one of ${APP_RETURN_SCHEMES.join(", ")}`);
  return APP_RETURN_SCHEMES[0];
}

function phoneApps(env, errors) {
  const ios = (env.IOS_APP_IDS ?? "").trim();
  const iosAppIds = ios === "off" ? [] : ios ? list(ios) : [COMMY_IOS_APP_ID];
  const fingerprints = list(env.ANDROID_APP_CERT_SHA256).map((f) => f.toUpperCase());
  const bad = fingerprints.filter((f) => !CERT_FINGERPRINT.test(f));
  if (bad.length) errors.push("ANDROID_APP_CERT_SHA256 must be SHA-256 certificate fingerprints like AB:CD:...:EF (32 pairs), comma-separated");
  const androidPackage = (env.ANDROID_APP_PACKAGE ?? "").trim() || COMMY_IOS_APP;
  return { iosAppIds, android: fingerprints.length ? { package: androidPackage, fingerprints } : null };
}

function applePrivateKey(value) {
  return value.replace(/\\n/g, "\n").trim();
}

function appleConfig(env, warnings, errors) {
  const bundles = (env.APPLE_APP_BUNDLE_IDS ?? "").trim();
  const appBundleIds = bundles === "off" ? [] : bundles ? list(bundles) : [COMMY_IOS_APP];
  const servicesId = (env.APPLE_CLIENT_ID ?? "").trim();
  const teamId = (env.APPLE_TEAM_ID ?? "").trim();
  const keyId = (env.APPLE_KEY_ID ?? "").trim();
  const privateKey = applePrivateKey(env.APPLE_PRIVATE_KEY ?? "");
  const webParts = { APPLE_CLIENT_ID: servicesId, APPLE_TEAM_ID: teamId, APPLE_KEY_ID: keyId, APPLE_PRIVATE_KEY: privateKey };
  const missing = Object.entries(webParts).filter(([, value]) => !value).map(([name]) => name);
  let web = null;
  if (missing.length === 0) {
    if (!privateKey.includes("PRIVATE KEY")) errors.push("APPLE_PRIVATE_KEY must be the contents of the .p8 key file from Apple");
    else web = { servicesId, teamId, keyId, privateKey };
  } else if (missing.length < 4) {
    warnings.push(`${missing.join(", ")} empty, so Sign in with Apple on the website stays off until all four APPLE_ values are set`);
  }
  if (!web && appBundleIds.length === 0) return null;
  return { appBundleIds, web };
}

function smtpConfig(env, errors) {
  const host = (env.SMTP_HOST ?? "").trim();
  if (!env.SMTP_URL && !host) return null;

  let transport;
  let user = "";
  if (env.SMTP_URL) {
    transport = env.SMTP_URL;
    try {
      user = decodeURIComponent(new URL(env.SMTP_URL).username);
    } catch {
      errors.push("SMTP_URL must look like smtp://user:password@host:587 or smtps://...:465");
    }
  } else {
    const port = Number(env.SMTP_PORT || SMTP_SUBMISSION_PORT);
    if (!validPort(port)) {
      errors.push("SMTP_PORT must be a valid TCP port");
    }
    user = (env.SMTP_USER ?? "").trim();
    const pass = env.SMTP_PASSWORD ?? "";
    if (user && !pass) errors.push("SMTP_PASSWORD is required when SMTP_USER is set");
    const secure = env.SMTP_SECURE ? env.SMTP_SECURE === "true" : port === SMTPS_IMPLICIT_TLS_PORT;
    transport = {
      host,
      port,
      secure,
      requireTLS: !secure && env.SMTP_REQUIRE_TLS !== "false",
      ...(user ? { auth: { user, pass } } : {}),
    };
  }

  const fallbackFrom = user.includes("@") ? `Commy <${user}>` : "Commy <no-reply@localhost>";
  const replyTo = (env.EMAIL_REPLY_TO ?? "").trim() || null;
  return { transport, from: env.EMAIL_FROM || fallbackFrom, replyTo };
}

function trustedProxiesConfig(env, errors) {
  const value = (env.TRUSTED_PROXIES ?? "").trim();
  const ranges = value === "" ? PRIVATE_NETWORKS : value === "none" ? [] : list(value);
  try {
    return trustedProxyList(ranges);
  } catch (err) {
    errors.push(`TRUSTED_PROXIES must be "none" or comma-separated IP addresses or CIDR ranges: ${err.message}`);
    return null;
  }
}

function absoluteLink(value, baseURL) {
  const text = String(value ?? "").trim();
  if (!text) return null;
  try {
    const url = new URL(text, baseURL);
    return url.protocol === "https:" || url.protocol === "http:" ? url.toString() : null;
  } catch {
    return null;
  }
}

function releaseVersion(env) {
  const version = String(env.COMMY_VERSION ?? "").trim().replace(/^v/, "");
  return /^\d+\.\d+\.\d+[0-9A-Za-z.+-]*$/.test(version) ? version : null;
}

function abuseContact(env, errors) {
  const text = String(env.COMMY_ABUSE_CONTACT ?? "").trim();
  if (!text) return null;
  if (!contactKind(text)) errors.push("COMMY_ABUSE_CONTACT must be an email address or an https:// page");
  return text;
}

function listingConfig(env, errors) {
  const enabled = env.LISTING === "on";
  const reviewEmail = String(env.LISTING_REVIEW_EMAIL ?? "").trim() || null;
  if (enabled && reviewEmail && contactKind(reviewEmail)?.kind !== "email") errors.push("LISTING_REVIEW_EMAIL must be an email address");
  const oldestVersion = String(env.LISTING_OLDEST_VERSION ?? "").trim() || null;
  return { enabled, reviewEmail, oldestVersion };
}

function serverKeys(env, secret, errors) {
  try {
    return { serverKey: loadServerKey({ secret }, env), listKey: loadListKey({ secret }, env) };
  } catch (err) {
    errors.push(`AUTH_SERVER_KEY and COMMY_LIST_KEY must be 64 hex characters when set: ${err.message}`);
    return {};
  }
}

const PUBLISHED_SECRET_DIGESTS = new Set(["f7079317b0fba15149a25a621480988a16f5b18ad21ead9d8fc486583e86acdf"]); // gitleaks:allow

function isPublishedSecret(secret) {
  return PUBLISHED_SECRET_DIGESTS.has(createHash("sha256").update(secret).digest("hex"));
}

export function loadConfig(env = process.env) {
  const errors = [];

  const secret = env.BETTER_AUTH_SECRET ?? "";
  if (secret.length < 32) {
    errors.push("BETTER_AUTH_SECRET must be at least 32 characters (openssl rand -base64 32)");
  }

  const databaseUrl = env.DATABASE_URL ?? "";
  if (!databaseUrl.startsWith("postgres")) {
    errors.push("DATABASE_URL must be a postgres:// connection string");
  }
  const schemaDatabaseUrl = (env.DATABASE_OWNER_URL ?? "").trim() || databaseUrl;
  if (!schemaDatabaseUrl.startsWith("postgres")) {
    errors.push("DATABASE_OWNER_URL must be a postgres:// connection string");
  }

  let baseURL = env.BETTER_AUTH_URL ?? "";
  try {
    baseURL = stripSlash(new URL(baseURL).toString());
  } catch {
    errors.push("BETTER_AUTH_URL must be the public URL of the site, for example https://commy.chat");
  }
  if (baseURL.startsWith("https:") && isPublishedSecret(secret)) {
    errors.push("BETTER_AUTH_SECRET is the local test value from docker-compose.dev.yml; make a new one (openssl rand -base64 32)");
  }

  const port = Number(env.PORT ?? DEFAULT_PORT);
  if (!validPort(port)) {
    errors.push("PORT must be a valid TCP port");
  }

  const smtp = smtpConfig(env, errors);
  const phones = phoneApps(env, errors);
  const appScheme = appLinkScheme(env, errors);
  const appleWarnings = [];
  const apple = appleConfig(env, appleWarnings, errors);
  const trustedProxies = trustedProxiesConfig(env, errors);

  const keys = serverKeys(env, secret, errors);
  const abuse = abuseContact(env, errors);
  const listing = listingConfig(env, errors);

  if (errors.length > 0) {
    throw new Error(`Invalid auth server configuration:\n- ${errors.join("\n- ")}`);
  }

  const warnings = [...appleWarnings];
  const google = oauthClient(env, "GOOGLE", warnings, "Google sign-in");
  const twitch = oauthClient(env, "TWITCH", warnings, "Twitch sign-in");
  const igdb = oauthClient(env, "IGDB", warnings, "the separate IGDB app") ?? twitch;
  const klipyKey = (env.KLIPY_API_KEY ?? "").trim() || null;

  const syncUrl = (env.SYNC_URL ?? "").trim().replace(/\/+$/, "") || null;
  if (syncUrl && !/^wss?:\/\/[^/\s]+\/\S*$/.test(`${syncUrl}/`)) {
    throw new Error("Invalid auth server configuration:\n- SYNC_URL must be the sync service's WebSocket address, for example wss://commy.chat/sync");
  }

  const crewUrl = (env.CREW_URL ?? "").trim().replace(/\/+$/, "") || null;
  if (crewUrl && !/^https:\/\/[^/\s]+(\/\S*)?$/.test(crewUrl)) {
    throw new Error("Invalid auth server configuration:\n- CREW_URL must be the Store's bot service's https address, for example https://commy.chat/crew");
  }
  const crewInternal = (env.CREW_INTERNAL_URL ?? "").trim().replace(/\/+$/, "") || null;
  if (crewInternal && !/^https?:\/\/[^/\s]+(\/\S*)?$/.test(crewInternal)) {
    throw new Error("Invalid auth server configuration:\n- CREW_INTERNAL_URL must be an http or https address the auth server can reach, for example http://crew:47700");
  }
  const crewTarget = crewUrl ? crewInternal ?? crewUrl : null;

  const turnstile =
    env.TURNSTILE_SITE_KEY && env.TURNSTILE_SECRET_KEY
      ? { siteKey: env.TURNSTILE_SITE_KEY, secretKey: env.TURNSTILE_SECRET_KEY }
      : null;

  return {
    port,
    secret,
    serverKey: keys.serverKey,
    listKey: keys.listKey,
    serverBlocklistFile: (env.SERVER_BLOCKLIST_FILE ?? "").trim() || null,
    release: releaseVersion(env),
    abuseContact: abuse,
    legal: { terms: absoluteLink(env.COMMY_TERMS_URL, baseURL), privacy: absoluteLink(env.COMMY_PRIVACY_URL, baseURL) },
    listing,
    botListing: { enabled: env.BOT_LISTING === "on" },
    databaseUrl,
    schemaDatabaseUrl,
    baseURL,
    basePath: "/api/auth",
    trustedOrigins: [...new Set([baseURL, ...(apple?.web ? [APPLE_ORIGIN] : []), ...list(env.TRUSTED_ORIGINS)])],
    instanceName: env.COMMY_INSTANCE_NAME || "Commy",
    appScheme,
    postalAddress: (env.EMAIL_POSTAL_ADDRESS ?? "").trim() || null,
    desktopClientIds: list(env.DEVICE_CLIENT_IDS).length > 0 ? list(env.DEVICE_CLIENT_IDS) : ["commy-desktop"],
    allowSignup: env.ALLOW_SIGNUP !== "false",
    accessCode: normalizeAccessCode(env.ACCESS_CODE) || null,
    adultsOnly: env.ADULTS_ONLY === "true",
    blockThrowawayEmails: env.BLOCK_THROWAWAY_EMAILS !== "false",
    checkLeakedPasswords: env.CHECK_LEAKED_PASSWORDS !== "false",
    termsVersion: (env.TERMS_VERSION ?? "").trim() || null,
    invitesRequireAccount: env.INVITES_REQUIRE_ACCOUNT === "true",
    invitesMaxPermanent: Number(env.INVITES_MAX_PERMANENT) > 0 ? Math.floor(Number(env.INVITES_MAX_PERMANENT)) : undefined,
    directoryOfficialAccounts: list(env.DIRECTORY_OFFICIAL_ACCOUNTS),
    doorbell: env.DOORBELL !== "false",
    syncUrl,
    crewUrl,
    crewTarget,
    linkBlocklistSources: linkBlocklistSources(env.LINK_BLOCKLIST_URLS),
    redisUrl: (env.REDIS_URL ?? "").trim() || null,
    trustedProxies,
    google,
    twitch,
    apple,
    phones,
    smtp,
    turnstile,
    igdb,
    klipyKey,
    warnings,
  };
}

export function wellKnownFiles(config) {
  const files = {};
  if (config.phones.iosAppIds.length) {
    files["/.well-known/apple-app-site-association"] = JSON.stringify(appleAppSiteAssociation(config.phones.iosAppIds));
  }
  if (config.phones.android) files["/.well-known/assetlinks.json"] = JSON.stringify(assetLinks(config.phones.android));
  return files;
}

export function featureSummary(config) {
  const on = (value) => (value ? "on" : "off");
  return [
    `google=${on(config.google)}`,
    `twitch=${on(config.twitch)}`,
    `apple=${config.apple?.web ? "app+web" : on(config.apple)}`,
    `email=${on(config.smtp)}`,
    `turnstile=${on(config.turnstile)}`,
    `gifs=${on(config.klipyKey)}`,
    `games=${on(config.igdb)}${config.igdb && config.igdb === config.twitch ? " (twitch app)" : ""}`,
    `doorbell=${on(config.doorbell)}`,
    `sync=${on(config.syncUrl)}`,
    `crew=${on(config.crewUrl)}`,
    `link_blocklist=${on(config.linkBlocklistSources.length)}`,
    `redis=${on(config.redisUrl)}`,
    `signup=${on(config.allowSignup)}`,
    `access_code=${on(config.accessCode)}`,
    `adults_only=${on(config.adultsOnly)}`,
    `server_key=${config.serverKey.published.id}`,
    `server_blocklist=${config.serverBlocklistFile ? "file" : "empty"}`,
    `listing=${on(config.listing.enabled)}`,
    `bot_listing=${on(config.botListing.enabled)}`,
    `throwaway_emails=${config.blockThrowawayEmails ? "blocked" : "allowed"}`,
    `unverified_cleanup=${on(config.smtp)}`,
    `leaked_passwords=${on(config.checkLeakedPasswords)}`,
  ].join(" ");
}

export function discoveryDocument(config) {
  const api = `${config.baseURL}${config.basePath}`;
  return {
    name: config.instanceName,
    version: 1,
    issuer: config.baseURL,
    api,
    serverKey: config.serverKey.published,
    serverBlocklist: { url: `${api}${SERVER_BLOCKLIST_PATH}`, key: config.listKey.published },
    ...(config.listing.enabled ? { serverList: { url: `${api}${SERVER_LIST_PATH}`, key: config.listKey.published } } : {}),
    release: config.release,
    abuseContact: config.abuseContact,
    legal: config.legal,
    providers: {
      google: Boolean(config.google),
      twitch: Boolean(config.twitch),
      apple: Boolean(config.apple?.web),
      appleApp: Boolean(config.apple?.appBundleIds.length),
      magicLink: Boolean(config.smtp),
      emailVerification: Boolean(config.smtp),
      passwordReset: Boolean(config.smtp),
      emailPassword: true,
      passkey: true,
    },
    turnstileSiteKey: config.turnstile?.siteKey ?? null,
    deviceAuthorization: {
      clientId: config.desktopClientIds[0],
      deviceCodeEndpoint: `${api}/device/code`,
      tokenEndpoint: `${api}/device/token`,
      verificationUri: `${config.baseURL}/device`,
    },
    endpoints: {
      session: `${api}/get-session`,
      signInEmail: `${api}/sign-in/email`,
      signInSocial: `${api}/sign-in/social`,
      appSignInStart: `${api}/commy/app-sign-in/start`,
      appSignInFinish: `${api}/commy/app-sign-in/finish`,
      passkeyOptions: `${api}/passkey/generate-authenticate-options`,
      passkeyVerify: `${api}/passkey/verify-authentication`,
      twoFactorVerify: `${api}/two-factor/verify-totp`,
      twoFactorBackupCode: `${api}/two-factor/verify-backup-code`,
      ...(config.turnstile ? { captcha: `${api}${CAPTCHA_PATH}` } : {}),
      ...(config.accessCode ? { accessCode: `${api}/commy/access` } : {}),
      signOut: `${api}/sign-out`,
      devices: `${api}/commy/devices`,
      linkChallenge: `${api}/commy/devices/challenge`,
      registerDevice: `${api}/commy/devices/register`,
      removeDevice: `${api}/commy/devices/remove`,
      accountDeleteStart: `${api}/commy/account/delete/start`,
      accountDeleteFinish: `${api}/commy/account/delete/finish`,
      createInvite: `${api}/commy/invites/create`,
      resolveInvite: `${api}/commy/invites/resolve`,
      directoryList: `${api}/commy/directory/list`,
      directoryPublish: `${api}/commy/directory/publish`,
      directoryUnlist: `${api}/commy/directory/unlist`,
      gifSearch: `${api}/commy/gifs/search`,
      stickerSearch: `${api}/commy/stickers/search`,
      gameSearch: `${api}/commy/games/search`,
      emojiSearch: `${api}/commy/emojis/search`,
      media: `${api}/commy/media`,
      vault: `${api}/commy/vault`,
      vaultPut: `${api}/commy/vault/put`,
      vaultEarlier: `${api}/commy/vault/earlier`,
      folderKey: `${api}/commy/folder-key`,
      doorbellRing: `${api}/commy/doorbell/ring`,
      doorbellTake: `${api}/commy/doorbell/take`,
      sync: config.syncUrl,
      crew: config.crewTarget ? `${api}${CREW_PROXY_PATH}` : config.crewUrl,
      homeCard: `${api}${HOME_CARD_PATH}`,
      homeKey: `${api}${HOME_KEY_PATH}`,
      serverProof: `${api}${SERVER_PROOF_PATH}`,
      moved: `${api}${MOVED_PATH}`,
      movedSet: `${api}${MOVED_SET_PATH}`,
      passKeys: `${api}${PASS_KEYS_PATH}`,
      passes: `${api}${PASS_ISSUE_PATH}`,
      relayTicket: `${api}${RELAY_TICKET_PATH}`,
      ...(config.linkBlocklistSources.length ? { linkBlocklist: `${api}${LINK_BLOCKLIST_PATH}` } : {}),
      ...(config.botListing.enabled ? { botList: `${api}${BOT_LIST_PATH}`, botInstall: `${api}${BOT_INSTALL_PATH}`, botReport: `${api}${BOT_REPORT_PATH}` } : {}),
    },
    features: {
      gifs: Boolean(config.klipyKey),
      stickers: Boolean(config.klipyKey),
      games: Boolean(config.igdb),
      emojis: true,
      media: true,
      vault: true,
      vaultEarlier: true,
      folderLock: true,
      doorbell: Boolean(config.doorbell),
      twoFactor: true,
      accessCode: Boolean(config.accessCode),
      changeEmail: Boolean(config.smtp),
      sync: Boolean(config.syncUrl),
      crew: Boolean(config.crewUrl),
      botListing: config.botListing.enabled,
      linkBlocklist: config.linkBlocklistSources.length > 0,
      adultsOnly: config.adultsOnly,
      moving: true,
      newServerPasses: true,
      relayTickets: true,
    },
    invites: {
      linkPrefix: `${config.baseURL}/i/`,
      requireAccount: config.invitesRequireAccount,
    },
  };
}
