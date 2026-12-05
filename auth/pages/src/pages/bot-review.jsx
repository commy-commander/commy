import { useState } from "react";
import ListingChecks from "../account/listing-checks.jsx";
import { authPost } from "../lib/auth-client.js";
import { BOT_CHECK_NAMES, CATEGORY_NAMES } from "../lib/bot-listing.js";
import { useAction } from "../lib/use-action.js";

const OUTCOMES = {
  approved: "Listed. The apps show it the next time someone opens the store.",
  rejected: "Not approved. The developer was told.",
  delisted: "Taken out of the store. The developer was told.",
};

function Row({ label, value }) {
  return (
    <li>
      <strong>{label}:</strong> {value || "not given"}
    </li>
  );
}

export default function BotReviewPage({ token, review }) {
  const [decided, setDecided] = useState(null);
  const [note, setNote] = useState("");
  const { busy, error, run } = useAction();

  if (!review) {
    return (
      <main className="page">
        <h1>Review a bot</h1>
        <p className="form-error" role="alert">
          That review link has expired, is not valid, or was already used.
        </p>
      </main>
    );
  }

  const { bot, kind } = review;
  const decide = (decision) =>
    run(async () => {
      const answer = await authPost("/commy/bots/decide", { token, decision, note: note.trim() || undefined });
      setDecided(answer.status);
    });

  return (
    <main className="page">
      <h1>{kind === "delist" ? `Take ${bot.name} out of the store?` : `Review ${bot.name}`}</h1>
      <div className="account-card">
        <div className="bot-listing-head">
          {bot.picture ? <img className="bot-listing-picture" src={`/api/auth${bot.picture}`} alt="" width="48" height="48" /> : <div className="bot-listing-picture" aria-hidden="true" />}
          <h2>Listing</h2>
        </div>
        <ul className="plain-list">
          <Row label="Made by" value={bot.maker} />
          <Row label="Category" value={CATEGORY_NAMES[bot.category] ?? bot.category} />
          <Row label="One line" value={bot.tagline} />
          <Row label="What it does" value={bot.about} />
          <Row label="Commands" value={(bot.commands ?? []).map((c) => `/${c}`).join(" ")} />
          <Row label="Needs" value={bot.needs} />
          <Row label="Keeps" value={bot.keeps} />
          <Row label="Install address" value={bot.installUrl} />
          <Row label="Support" value={bot.support} />
          <Row label="Privacy" value={bot.privacy} />
        </ul>
      </div>
      {kind === "review" && bot.checks.length > 0 && (
        <div className="account-card">
          <h2>Checks</h2>
          <ListingChecks checks={bot.checks} names={BOT_CHECK_NAMES} />
        </div>
      )}
      <div className="account-card">
        <h2>Decision</h2>
        {decided ? (
          <p className="form-notice" role="status">
            {OUTCOMES[decided] ?? "Done."}
          </p>
        ) : (
          <div className="signin-form">
            <label>
              <span>Note to the developer</span>
              <input value={note} maxLength={500} onInput={(event) => setNote(event.currentTarget.value)} />
            </label>
            <div className="form-actions">
              {kind === "delist" ? (
                <button type="button" className="btn btn-danger" disabled={busy} onClick={() => decide("delist")}>
                  Take it out of the store
                </button>
              ) : (
                <>
                  <button type="button" className="btn btn-primary" disabled={busy} onClick={() => decide("approve")}>
                    Approve and list
                  </button>
                  <button type="button" className="btn btn-danger" disabled={busy} onClick={() => decide("reject")}>
                    Reject
                  </button>
                </>
              )}
            </div>
            {error && (
              <p className="form-error" role="alert">
                {error}
              </p>
            )}
          </div>
        )}
      </div>
    </main>
  );
}
