import { useEffect, useState } from "react";
import { inviteSecrets, isTypedKey, keyFromHash, nameLock, openBackground, openInvite } from "../lib/sealed-invite.js";
import { useSite } from "../site.jsx";

export function deepLink(scheme, host, code, key) {
  const link = `${scheme}://i/${encodeURIComponent(host)}/${encodeURIComponent(code)}`;
  return key ? `${link}#${key}` : link;
}

export function webAppLink(webApp, fullUrl) {
  return webApp ? `${webApp}#join=${encodeURIComponent(fullUrl)}` : null;
}

function formatExpiry(at) {
  const soon = at.getTime() - Date.now() < 36 * 3600 * 1000;
  return soon
    ? at.toLocaleString("en-US", { month: "long", day: "numeric", hour: "numeric", minute: "2-digit" })
    : at.toLocaleDateString("en-US", { month: "long", day: "numeric" });
}

function inviteQuery(code, proof) {
  const query = new URLSearchParams({ code });
  if (proof) query.set("proof", proof);
  return query.toString();
}

async function loadBackground(code, key, proof) {
  const res = await fetch(`/api/auth/commy/invites/background?${inviteQuery(code, proof)}`, {
    credentials: "omit",
  }).catch(() => null);
  if (!res?.ok) return null;
  const body = await res.json().catch(() => null);
  return typeof body?.background === "string" ? openBackground(body.background, key) : null;
}

async function previewKeyedInvite(code, lock) {
  const secrets = await inviteSecrets(code, lock);
  const res = await fetch(`/api/auth/commy/invites/open?${inviteQuery(code, secrets.proof)}`, {
    credentials: "omit",
    cache: "no-store",
  }).catch(() => null);
  if (!res) return { gone: false, broken: true };
  if (res.status === 404 || res.status === 410) return { gone: true };
  const body = res.ok ? await res.json().catch(() => null) : null;
  if (body?.usesLeft === 0) return { gone: true };
  const card = typeof body?.card === "string" ? await openInvite(body.card, secrets.seal) : null;
  if (!card?.name) return { broken: true };
  return { card, secrets, hasBackground: Boolean(body.hasBackground), needsPassword: Boolean(body.needsPassword) };
}

function useBackground(code, key, proof, wanted) {
  const [background, setBackground] = useState(null);
  useEffect(() => {
    if (!wanted || !key) return;
    let objectUrl = null;
    let live = true;
    loadBackground(code, key, proof).then((blob) => {
      if (!blob || !live) return;
      objectUrl = URL.createObjectURL(blob);
      setBackground(objectUrl);
    });
    return () => {
      live = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [wanted, code, key, proof]);
  return background;
}

export default function InviteActions({ host, code, url, sealed, keyed, nameOnly, locked, plainName, expiresAt, hasBackground }) {
  const { links, webApp, appScheme = "commy" } = useSite();
  const [opened, setOpened] = useState(false);
  const [copied, setCopied] = useState(false);
  const [key, setKey] = useState(null);
  const [name, setName] = useState(plainName);
  const [broken, setBroken] = useState(false);
  const [expired, setExpired] = useState(false);
  const [mounted, setMounted] = useState(false);
  useEffect(() => setMounted(true), []);
  const [expiry, setExpiry] = useState(expiresAt ? new Date(expiresAt) : null);
  const [gone, setGone] = useState(false);
  const [needsPassword, setNeedsPassword] = useState(false);
  const [keyedOpen, setKeyedOpen] = useState(null);
  const background = useBackground(
    code,
    keyed ? keyedOpen?.secrets.seal : key,
    keyedOpen?.secrets.proof,
    keyed ? Boolean(keyedOpen?.hasBackground) : hasBackground,
  );
  const showsBanner = keyed ? Boolean(keyedOpen?.hasBackground) : hasBackground;

  function showCard(opened) {
    setName(opened.name);
    if (typeof opened.expires === "number") {
      const at = new Date(opened.expires * 1000);
      if (at.getTime() <= Date.now()) setExpired(true);
      setExpiry((server) => (server && server < at ? server : at));
    }
  }

  function showPreview(preview) {
    if (preview.gone) return setGone(true);
    if (preview.broken) return setBroken(true);
    setKeyedOpen(preview);
    setNeedsPassword(preview.needsPassword);
    showCard(preview.card);
  }

  useEffect(() => {
    if (!sealed && !keyed) return;
    if (nameOnly) {
      if (locked) return setNeedsPassword(true);
      previewKeyedInvite(code, nameLock("")).then(showPreview);
      return;
    }
    const found = keyFromHash(window.location.hash);
    setKey(found);
    if (!found || (keyed && !isTypedKey(found))) {
      setBroken(true);
      return;
    }
    if (keyed) {
      previewKeyedInvite(code, found).then(showPreview);
      return;
    }
    openInvite(sealed, found).then((opened) => {
      if (!opened?.name) {
        setBroken(true);
        return;
      }
      showCard(opened);
    });
  }, [sealed, keyed, nameOnly, locked, code]);

  if (gone) {
    return (
      <>
        <h1 className="invite-name">This invite no longer works</h1>
        <p className="muted small">It was used up, revoked or has expired. Ask whoever sent it for a new link.</p>
      </>
    );
  }

  if (expired) {
    return (
      <>
        <h1 className="invite-name">This invite has expired</h1>
        <p className="muted small">Ask whoever sent it for a new link.</p>
      </>
    );
  }

  if (broken) {
    return (
      <>
        <h1 className="invite-name">This link is incomplete</h1>
        <p className="muted small">
          Part of the invite link is missing, so it cannot be opened. Ask whoever sent it to copy the whole link again.
        </p>
      </>
    );
  }

  const fullUrl = key ? `${url}#${key}` : url;

  return (
    <>
      {showsBanner && (
        <div className="invite-banner" aria-hidden="true">
          {background && <img src={background} alt="" />}
        </div>
      )}
      <p className="muted">You have been invited to join</p>
      <h1 className="invite-name">{name ?? "a Commy server"}</h1>
      <p className="muted small">
        Invite hosted by {host} · {expiry ? (mounted ? `expires ${formatExpiry(expiry)}` : "expires") : "never expires"}
      </p>
      {needsPassword && (
        <p className="muted small">This invite needs a password. Ask whoever sent you the link, then type it in Commy.</p>
      )}
      <div className="hero-actions invite-actions">
        <a href={deepLink(appScheme, host, code, key)} className="btn btn-primary" onClick={() => setOpened(true)}>
          Open in Commy
        </a>
        {webApp && (
          <a href={webAppLink(webApp, fullUrl)} className="btn">
            Join in the browser
          </a>
        )}
        <button
          type="button"
          className="btn"
          onClick={async () => {
            await navigator.clipboard.writeText(fullUrl).catch(() => undefined);
            setCopied(true);
          }}
        >
          {copied ? "Copied" : "Copy invite link"}
        </button>
      </div>
      <p className="muted small invite-hint">
        Signed in on another Commy server? Copy the link and paste it into Join Server in the app or web app you use
        there.
      </p>
      {opened && (
        <p className="muted small invite-hint">
          Nothing happened? <a href={links.download}>Download Commy</a>, then paste this link into Add a Server, Join
          Server.
        </p>
      )}
    </>
  );
}
