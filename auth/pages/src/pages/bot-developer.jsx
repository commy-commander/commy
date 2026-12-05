import { useState } from "react";
import ListingChecks from "../account/listing-checks.jsx";
import SignInPanel from "../account/sign-in-panel.jsx";
import { authGet, authPost } from "../lib/auth-client.js";
import { BOT_CHECK_NAMES, BOT_GUIDE, CATEGORY_NAMES, commandList, DEVELOPER_PAGE, MAX_PICTURE_BYTES, statusLine } from "../lib/bot-listing.js";
import { useAction } from "../lib/use-action.js";
import { useSite } from "../site.jsx";

const EMPTY = { name: "", maker: "", tagline: "", about: "", category: "utilities", commands: [], needs: "", keeps: "", installUrl: "", support: "", privacy: "" };

function readPicture(file) {
  return new Promise((resolve, reject) => {
    if (!["image/png", "image/jpeg"].includes(file.type)) return reject(new Error("The picture must be a PNG or JPEG."));
    if (file.size > MAX_PICTURE_BYTES) return reject(new Error(`The picture must be ${MAX_PICTURE_BYTES / 1024} KB or smaller.`));
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(",")[1] ?? "");
    reader.onerror = () => reject(new Error("That picture could not be read."));
    reader.readAsDataURL(file);
  });
}

function Text({ label, name, value, hint, maxLength = 200, required = true, type = "text", placeholder }) {
  return (
    <label>
      <span>{label}</span>
      <input name={name} type={type} defaultValue={value ?? ""} maxLength={maxLength} required={required} placeholder={placeholder} autoComplete="off" />
      {hint && <small className="muted">{hint}</small>}
    </label>
  );
}

function Editor({ bot, onSaved, onCancel }) {
  const start = bot ?? EMPTY;
  const { busy, error, run } = useAction();
  const save = (event) => {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const value = (name) => String(form.get(name) ?? "").trim();
    const file = form.get("picture");
    run(async () => {
      const picture = file && file.size ? await readPicture(file) : undefined;
      const answer = await authPost("/commy/bots/save", {
        slug: bot?.slug,
        name: value("name"),
        maker: value("maker"),
        tagline: value("tagline"),
        about: value("about"),
        category: value("category"),
        commands: commandList(value("commands")),
        needs: value("needs") || undefined,
        keeps: value("keeps"),
        installUrl: value("installUrl"),
        support: value("support"),
        privacy: value("privacy"),
        picture,
      });
      onSaved(answer.bot);
    });
  };
  return (
    <form className="signin-form" onSubmit={save}>
      <Text label="Bot name" name="name" value={start.name} maxLength={32} hint={bot?.live ? "A listed bot keeps its name." : "The same name your bot uses in servers."} />
      <Text label="Made by" name="maker" value={start.maker} maxLength={60} hint="Your name or your team's, shown on the listing." />
      <Text label="One-line description" name="tagline" value={start.tagline} maxLength={80} />
      <label>
        <span>What it does</span>
        <textarea name="about" defaultValue={start.about} maxLength={600} rows={5} required />
      </label>
      <label>
        <span>Category</span>
        <select name="category" defaultValue={start.category}>
          {Object.entries(CATEGORY_NAMES).map(([id, label]) => (
            <option key={id} value={id}>
              {label}
            </option>
          ))}
        </select>
      </label>
      <Text label="Commands" name="commands" value={start.commands.map((c) => `/${c}`).join(" ")} maxLength={900} required={false} placeholder="/sky /planet" hint="Up to 25, separated by spaces." />
      <Text label="What it needs" name="needs" value={start.needs} maxLength={160} required={false} placeholder="A role with Send Messages and Manage Messages." />
      <Text
        label="Install address"
        name="installUrl"
        type="url"
        value={start.installUrl}
        maxLength={300}
        placeholder="https://bots.example.org/stellar"
        hint="Where your bot answers store installs: /healthz, /bots and /install. People's apps never see it."
      />
      <Text label="Support contact" name="support" value={start.support} maxLength={300} placeholder="help@example.org or https://example.org/help" />
      <label>
        <span>What it keeps, and for how long</span>
        <textarea name="keeps" defaultValue={start.keeps ?? ""} maxLength={300} rows={3} required placeholder="Each member's score, until the bot is removed. No message text." />
        <small className="muted">Shown on your listing before anyone adds the bot. If it keeps nothing, say so.</small>
      </label>
      <Text label="Privacy page" name="privacy" type="url" value={start.privacy} maxLength={300} placeholder="https://example.org/privacy" hint="The full details of what the bot keeps and who can see it." />
      <label>
        <span>Picture</span>
        <input name="picture" type="file" accept="image/png,image/jpeg" />
        <small className="muted">{bot?.picture ? "Leave empty to keep the current picture." : `A square PNG or JPEG up to ${MAX_PICTURE_BYTES / 1024} KB.`}</small>
      </label>
      <div className="form-actions">
        <button type="submit" className="btn btn-primary" disabled={busy}>
          {busy ? "Saving…" : "Save"}
        </button>
        <button type="button" className="btn btn-ghost" onClick={onCancel} disabled={busy}>
          Cancel
        </button>
      </div>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}

function BotCard({ bot, onChanged, onEdit, onRemoved }) {
  const { busy, error, run } = useAction();
  const [result, setResult] = useState(null);
  const [confirming, setConfirming] = useState(false);
  const submit = () =>
    run(async () => {
      const answer = await authPost("/commy/bots/submit", { slug: bot.slug });
      setResult(answer);
      const fresh = await authGet("/commy/bots/mine");
      onChanged(fresh.bots);
    });
  const remove = () =>
    run(async () => {
      await authPost("/commy/bots/remove", { slug: bot.slug });
      onRemoved(bot.slug);
    });
  const checks = result?.checks ?? bot.checks;
  return (
    <div className="account-card bot-listing">
      <div className="bot-listing-head">
        {bot.picture ? <img className="bot-listing-picture" src={`/api/auth${bot.picture}`} alt="" width="48" height="48" /> : <div className="bot-listing-picture" aria-hidden="true" />}
        <div>
          <h2>{bot.name}</h2>
          <p className="muted small">
            {CATEGORY_NAMES[bot.category] ?? bot.category} · {statusLine(bot)}
          </p>
        </div>
      </div>
      <p>{bot.tagline}</p>
      {bot.reason && <p className="muted">The reviewer wrote: {bot.reason}</p>}
      {result && (
        <p className={result.passed ? "form-notice" : "form-error"} role="status">
          {result.passed ? "Every check passed. A person reviews it next, and we email you the result." : "Some checks failed. Fix them and send it again."}
        </p>
      )}
      {checks.length > 0 && <ListingChecks checks={checks} names={BOT_CHECK_NAMES} />}
      <div className="form-actions">
        {bot.status !== "review" && (
          <button type="button" className="btn btn-primary" disabled={busy} onClick={submit}>
            {busy ? "Checking…" : "Check and send for review"}
          </button>
        )}
        <button type="button" className="btn btn-ghost" disabled={busy} onClick={() => onEdit(bot)}>
          Edit
        </button>
        {confirming ? (
          <button type="button" className="btn btn-danger" disabled={busy} onClick={remove}>
            Remove {bot.name} for good
          </button>
        ) : (
          <button type="button" className="btn btn-ghost" disabled={busy} onClick={() => setConfirming(true)}>
            Remove
          </button>
        )}
      </div>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

function Workbench({ initial, max }) {
  const [bots, setBots] = useState(initial);
  const [editing, setEditing] = useState(null);
  const saved = (bot) => {
    setBots((list) => [...list.filter((b) => b.slug !== bot.slug && b.slug !== editing?.slug), bot]);
    setEditing(null);
  };
  if (editing) {
    return (
      <div className="account-card">
        <h2>{editing === "new" ? "Add a bot" : `Edit ${editing.name}`}</h2>
        <Editor bot={editing === "new" ? null : editing} onSaved={saved} onCancel={() => setEditing(null)} />
      </div>
    );
  }
  return (
    <>
      {bots.length === 0 && <p className="muted">You have no bots listed yet.</p>}
      {bots.map((bot) => (
        <BotCard key={bot.slug} bot={bot} onChanged={setBots} onEdit={setEditing} onRemoved={(slug) => setBots((list) => list.filter((b) => b.slug !== slug))} />
      ))}
      {bots.length < max && (
        <div className="form-actions">
          <button type="button" className="btn btn-primary" onClick={() => setEditing("new")}>
            Add a bot
          </button>
        </div>
      )}
    </>
  );
}

export default function BotDeveloperPage({ signedIn, providers, bots, max }) {
  const { name } = useSite();
  return (
    <main className="page">
      <h1>List your bot on {name}</h1>
      <p className="muted">
        Bots in the store join a server when its owner picks Add. You run your bot yourself, and it answers installs at an
        address you give. Every listing, and every change to one, is read by a person before it shows in the apps. See the{" "}
        <a href={BOT_GUIDE}>bot guide</a> for how to build one and answer installs.
      </p>
      {signedIn ? (
        <Workbench initial={bots} max={max} />
      ) : (
        <div className="account-card">
          <h2>Sign in</h2>
          <p className="muted">Sign in with your {name} account to list a bot.</p>
          <SignInPanel providers={providers} callbackURL={DEVELOPER_PAGE} />
        </div>
      )}
    </main>
  );
}
