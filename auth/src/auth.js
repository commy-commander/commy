import { betterAuth } from "better-auth";
import { passkey } from "@better-auth/passkey";
import { bearer, captcha, deviceAuthorization, magicLink, twoFactor } from "better-auth/plugins";
import { APIError } from "better-auth/api";
import { kyselyAdapter } from "@better-auth/kysely-adapter";
import { Kysely, PostgresDialect } from "kysely";
import pg from "pg";
import { commyAccountDeletion } from "./account-deletion.js";
import { cleanAccountName, cleanAccountProfile } from "./account-profile.js";
import { androidOrigin, commyAppSignIn } from "./app-sign-in.js";
import { appleClientSecret } from "./apple.js";
import { hasAccess } from "./access.js";
import { adultConfirmationField, commyAdultConfirmation, recordAdultConfirmation } from "./adult-confirmation.js";
import { sealedAtRest } from "./at-rest.js";
import { commyDeviceRequests } from "./device-requests.js";
import { commyDevices } from "./devices.js";
import { commyHomeCard } from "./home-card.js";
import { commyHomeKeys, createHomeKeys } from "./home-keys.js";
import { commyServerProof } from "./server-proof.js";
import { commyMoved } from "./moved.js";
import { commyPasses, PASS_ISSUE_PATH, PASS_KEYS_PATH } from "./passes.js";
import { commyRelayTicket, RELAY_TICKET_PATH } from "./relay-ticket.js";
import { commyDirectory } from "./directory.js";
import { commyDoorbell } from "./doorbell.js";
import { commyEmailPreferences } from "./email-preferences.js";
import { commyInvites } from "./invites.js";
import { commyListing } from "./listing.js";
import { commyBotListing } from "./bot-listing.js";
import { commyCrewProxy } from "./crew-proxy.js";
import { commyMedia } from "./media.js";
import { commyPasswords, commySecurityNotices, commyStepUp, commyTwoFactorEverywhere, commyUnlinkLogins, noticeWhenALoginIsLinked } from "./security.js";
import { commyVault } from "./vault.js";
import { commyVerifyEmailResult } from "./verify-email-result.js";
import { commyFolderLock } from "./folder-lock.js";
import { createMailer } from "./mailer.js";
import { commyLeakedPasswords, pwnedPasswordsLookup } from "./leaked-passwords.js";
import { MAX_PASSWORD, MIN_NEW_PASSWORD } from "./password-rules.js";
import { commySuspension, refuseSuspendedSessions, suspensionFields } from "./suspension.js";
import { commyThrowawayEmails, loadThrowawayDomains, refuseThrowawayEmail } from "./throwaway-email.js";
import { redisRateLimitStorage } from "./rate-limit.js";

const PROVIDERS_THAT_ONLY_ISSUE_VERIFIED_EMAILS = ["google"];
const OAUTH_STATE_SECONDS = 600;

const withAName = (user) => (user.name ? user : { ...user, name: cleanAccountName(String(user.email ?? "").split("@")[0]) });

const withoutIpOrUserAgent = (session) => ({ ...session, ipAddress: null, userAgent: null });

function startSessions(abuseContact) {
  const refuseSuspended = refuseSuspendedSessions({ abuseContact });
  return async (session, ctx) => {
    await refuseSuspended(session, ctx);
    return { data: withoutIpOrUserAgent(session) };
  };
}

function refuseWithoutAccessCode(accessCode, ctx) {
  if (!accessCode) return;
  const cookie = ctx?.headers?.get("cookie") ?? ctx?.request?.headers.get("cookie");
  if (!hasAccess(cookie, accessCode)) {
    throw new APIError("FORBIDDEN", {
      code: "ACCESS_CODE_REQUIRED",
      message: "Creating an account needs the access code. Enter it on the sign-up page first.",
    });
  }
}

export function socialProviders(config) {
  const providers = {};
  for (const name of ["google", "twitch"]) {
    const client = config[name];
    if (client) providers[name] = { clientId: client.clientId, clientSecret: client.clientSecret, disableSignUp: !config.allowSignup };
  }
  if (config.apple) providers.apple = appleProvider(config.apple, config.allowSignup);
  return providers;
}

export function appleProvider(apple, allowSignup) {
  const audience = [...(apple.web ? [apple.web.servicesId] : []), ...apple.appBundleIds];
  const provider = {
    clientId: audience[0],
    audience,
    disableImplicitSignUp: true,
    disableSignUp: !allowSignup,
  };
  if (apple.web) {
    const secret = appleClientSecret(apple.web);
    Object.defineProperty(provider, "clientSecret", { enumerable: true, get: () => secret.current() });
  }
  return provider;
}

export function passkeyOrigins(config) {
  const android = config.phones?.android?.fingerprints ?? [];
  return android.length ? [config.baseURL, ...android.map(androidOrigin)] : config.baseURL;
}

export function postgresDatabase(pool) {
  return kyselyAdapter(new Kysely({ dialect: new PostgresDialect({ pool }) }), { type: "postgres", transaction: true });
}

export function buildAuthOptions(config, { pool, send, fetch, redis = null, homeKeys = null, listing = null, botProbes = undefined, crewFetch = fetch, isLeakedPassword = null }) {
  const throwawayDomains = config.blockThrowawayEmails ? loadThrowawayDomains() : null;
  const plugins = [
    bearer(),
    deviceAuthorization({
      expiresIn: "10m",
      interval: "5s",
      verificationUri: `${config.baseURL}/device`,
      validateClient: (clientId) => config.desktopClientIds.includes(clientId),
    }),
    commyDevices({ secret: config.secret, serverUrl: config.baseURL }),
    commyDeviceRequests({ secret: config.secret }),
    commyInvites({
      serverUrl: config.baseURL,
      requireAccount: config.invitesRequireAccount,
      maxPermanent: config.invitesMaxPermanent,
    }),
    commyDirectory({ officialAccounts: config.directoryOfficialAccounts }),
    commyMedia({ secret: config.secret, klipyKey: config.klipyKey, igdb: config.igdb, fetch }),
    commyVault(),
    commyFolderLock({ secret: config.secret }),
    twoFactor({ issuer: config.instanceName, allowPasswordless: true }),
    commyVerifyEmailResult({ baseURL: config.baseURL }),
    commyTwoFactorEverywhere({ baseURL: config.baseURL }),
    commyStepUp(),
    passkey({ rpID: new URL(config.baseURL).hostname, rpName: config.instanceName, origin: passkeyOrigins(config) }),
    commyPasswords(),
    commyUnlinkLogins({ emailSignIn: Boolean(config.smtp) }),
    commySecurityNotices({ baseURL: config.baseURL, send }),
    commyAccountDeletion({ instanceName: config.instanceName, send, emailCodes: Boolean(config.smtp) }),
    commyAppSignIn({ accessCode: config.accessCode, turnstileSiteKey: config.turnstile?.siteKey ?? null }),
    commyEmailPreferences({ secret: config.secret, instanceName: config.instanceName, basePath: config.basePath }),
    commyAdultConfirmation(),
    commyHomeCard({ serverKey: config.serverKey, home: config.baseURL }),
    commyServerProof({ serverKey: config.serverKey, origin: config.baseURL }),
    commyHomeKeys({ homeKeys: homeKeys ?? createHomeKeys({ ownHome: config.baseURL, ownKey: config.serverKey.published, ownSync: config.syncUrl }) }),
    commyMoved({ home: config.baseURL }),
    commySuspension(),
    commyPasses({ abuseContact: config.abuseContact }),
    commyRelayTicket({ serverKey: config.serverKey, home: config.baseURL, abuseContact: config.abuseContact }),
  ];

  if (config.doorbell) plugins.push(commyDoorbell({ redis }));
  if (config.listing.enabled && listing) plugins.push(commyListing({ config, send, checker: listing.checker, onChange: listing.onChange }));
  if (config.botListing?.enabled) plugins.push(commyBotListing({ config, send, probes: botProbes }));
  if (config.crewTarget) plugins.push(commyCrewProxy({ target: config.crewTarget, fetchImpl: crewFetch }));
  if (throwawayDomains) plugins.push(commyThrowawayEmails({ domains: throwawayDomains }));
  if (isLeakedPassword) plugins.push(commyLeakedPasswords({ isLeaked: isLeakedPassword }));

  if (config.turnstile) {
    plugins.push(
      captcha({
        provider: "cloudflare-turnstile",
        secretKey: config.turnstile.secretKey,
        endpoints: [
          "/sign-up/email",
          "/sign-in/email",
          "/sign-in/magic-link",
          "/request-password-reset",
          "/send-verification-email",
        ],
        allowedHostnames: [new URL(config.baseURL).hostname],
      }),
    );
  }

  if (config.smtp) {
    plugins.push(
      magicLink({
        disableSignUp: !config.allowSignup,
      minPasswordLength: MIN_NEW_PASSWORD,
      maxPasswordLength: MAX_PASSWORD,
        sendMagicLink: ({ email, url }) =>
          send({
            to: email,
            subject: `Sign in to ${config.instanceName}`,
            heading: `Sign in to ${config.instanceName}`,
            body: "Use the button below to finish signing in. The link expires in 5 minutes.",
            actionLabel: "Sign in",
            url,
          }),
      }),
    );
  }

  return {
    appName: config.instanceName,
    baseURL: config.baseURL,
    basePath: config.basePath,
    secret: config.secret,
    trustedOrigins: config.trustedOrigins,
    database: pool ? sealedAtRest(postgresDatabase(pool), config.secret) : undefined,
    emailAndPassword: {
      enabled: true,
      disableSignUp: !config.allowSignup,
      minPasswordLength: MIN_NEW_PASSWORD,
      maxPasswordLength: MAX_PASSWORD,
      requireEmailVerification: Boolean(config.smtp),
      resetPasswordTokenExpiresIn: 3600,
      revokeSessionsOnPasswordReset: true,
      sendResetPassword: ({ user, url }) =>
        send({
          to: user.email,
          subject: `Reset your ${config.instanceName} password`,
          heading: "Reset your password",
          body: "Someone asked to reset the password for this account. The link expires in 1 hour and signs out every other device.",
          actionLabel: "Choose a new password",
          url,
        }),
    },
    emailVerification: {
      sendOnSignUp: Boolean(config.smtp),
      sendOnSignIn: Boolean(config.smtp),
      autoSignInAfterVerification: true,
      expiresIn: 24 * 3600,
      sendVerificationEmail: ({ user, url }) =>
        send({
          to: user.email,
          subject: `Verify your ${config.instanceName} email`,
          heading: "Verify your email",
          body: "Confirm this address to use it for your account. The link expires in 24 hours.",
          actionLabel: "Verify email",
          url,
        }),
    },
    verification: { storeIdentifier: "hashed" },
    socialProviders: socialProviders(config),
    user: {
      additionalFields: { ...adultConfirmationField, ...suspensionFields },
      changeEmail: {
        enabled: Boolean(config.smtp),
        sendChangeEmailConfirmation: ({ user, newEmail, url }) =>
          send({
            to: user.email,
            subject: `Confirm your new ${config.instanceName} email`,
            heading: "Change your email",
            body: `Someone asked to move this account to ${newEmail}. Confirm here and we will send a last check to the new address. The link expires in 24 hours.`,
            actionLabel: "Confirm the change",
            url,
          }),
      },
    },
    account: {
      accountLinking: {
        enabled: true,
        trustedProviders: PROVIDERS_THAT_ONLY_ISSUE_VERIFIED_EMAILS,
        allowDifferentEmails: true,
        allowUnlinkingAll: true,
      },
      encryptOAuthTokens: true,
    },
    databaseHooks: {
      user: {
        create: {
          before: async (user, ctx) => {
            refuseWithoutAccessCode(config.accessCode, ctx);
            refuseThrowawayEmail(user.email, throwawayDomains);
            const confirmed = await recordAdultConfirmation(user, ctx, { required: config.adultsOnly, termsVersion: config.termsVersion });
            return { data: withAName(cleanAccountProfile(confirmed)) };
          },
        },
        update: {
          before: async (data) => {
            if (data.email) refuseThrowawayEmail(data.email, throwawayDomains);
            return { data: cleanAccountProfile(data) };
          },
        },
      },
      session: {
        create: {
          before: startSessions(config.abuseContact),
        },
      },
      account: {
        create: {
          after: noticeWhenALoginIsLinked({ baseURL: config.baseURL, send }),
        },
      },
    },
    rateLimit: {
      enabled: true,
      window: 60,
      max: 100,
      ...(redis ? { customStorage: redisRateLimitStorage(redis, config.secret) } : {}),
      customRules: {
        "/sign-up/email": { window: 600, max: 5 },
        "/sign-in/email": { window: 60, max: 10 },
        "/sign-in/magic-link": { window: 600, max: 5 },
        "/request-password-reset": { window: 600, max: 5 },
        "/send-verification-email": { window: 600, max: 5 },
        "/change-email": { window: 600, max: 5 },
        "/change-password": { window: 600, max: 10 },
        "/commy/password/set": { window: 600, max: 10 },
        "/commy/account/delete/start": { window: 600, max: 5 },
        "/commy/account/delete/finish": { window: 600, max: 10 },
        "/commy/email/preferences": { window: 60, max: 20 },
        "/commy/home-card": { window: 600, max: 10 },
        "/commy/home-key": { window: 60, max: 30 },
        [PASS_KEYS_PATH]: { window: 60, max: 60 },
        [PASS_ISSUE_PATH]: { window: 60, max: 20 },
        [RELAY_TICKET_PATH]: { window: 600, max: 10 },
        "/commy/moved": { window: 60, max: 30 },
        "/commy/moved/set": { window: 600, max: 10 },
        "/passkey/verify-authentication": { window: 60, max: 10 },
        "/sign-in/social": { window: 60, max: 20 },
        "/commy/access": { window: 600, max: 10 },
        "/commy/app-sign-in/start": { window: 60, max: 20 },
        "/commy/app-sign-in/finish": { window: 60, max: 30 },
        "/passkey/generate-authenticate-options": { window: 60, max: 30 },
        "/commy/captcha": { window: 60, max: 30 },
        "/device/code": { window: 60, max: 10 },
        "/device": { window: 600, max: 30 },
        "/device/approve": { window: 60, max: 10 },
        "/commy/devices/challenge": { window: 60, max: 20 },
        "/commy/invites/create": { window: 3600, max: 30 },
        "/commy/invites/resolve": { window: 60, max: 60 },
        "/commy/invites/open": { window: 60, max: 60 },
        "/commy/invites/claim": { window: 60, max: 30 },
        "/commy/invites/background": { window: 60, max: 60 },
        "/commy/invites/revoke": { window: 60, max: 30 },
        "/commy/directory/publish": { window: 600, max: 20 },
        "/commy/directory/unlist": { window: 60, max: 30 },
        "/commy/directory/list": { window: 60, max: 60 },
        "/commy/media": { window: 60, max: 1200 },
        "/commy/gifs/search": { window: 60, max: 60 },
        "/commy/stickers/search": { window: 60, max: 60 },
        "/commy/games/search": { window: 60, max: 60 },
        "/commy/emojis/search": { window: 60, max: 60 },
        "/commy/doorbell/ring": { window: 60, max: 300 },
        "/commy/doorbell/take": { window: 60, max: 600 },
      },
    },
    telemetry: { enabled: false },
    advanced: {
      useSecureCookies: config.baseURL.startsWith("https://"),
      cookies: { state: { attributes: { maxAge: OAUTH_STATE_SECONDS } } },
    },
    plugins,
  };
}

export function createAuth(config, { redis = null, listing = null } = {}) {
  const pool = new pg.Pool({ connectionString: config.databaseUrl, max: 10 });
  const send = createMailer(config);
  const isLeakedPassword = config.checkLeakedPasswords ? pwnedPasswordsLookup() : null;
  const options = buildAuthOptions(config, { pool, send, redis, listing, isLeakedPassword });
  return { auth: betterAuth(options), options, pool, send };
}
