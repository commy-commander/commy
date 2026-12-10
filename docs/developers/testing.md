# What a change is tested with

Every PR gets a bench size from the "Bench size" check. The size decides which test gates the change has to pass, so a wording tweak is not tested like a new feature.

| Size | Example | Gates |
|---|---|---|
| Skip | Docs, CI files, tests | None |
| Tweak | A button's look, wording, spacing, an icon | Style guide check on the screens it touches |
| Fix | A bug fix | Style guide check if it is on screen, and a test that fails before the fix |
| Feature | A new feature, menu or screen | Style guide check, a design sheet, the feature used end to end on all 8 layouts, and that night on the test iPhone and tablet |
| Plumbing | Sync, keys, invites, sign-in, push, wire format | Scripted clients against a fresh local stack |

## How the size is picked

`.github/bench-size/size.mjs` reads the PR title and the files changed. The Conventional Commits type gives the change type (`feat` is a Feature, `fix` and `revert` are a Fix, `docs`, `test`, `ci` and `build` add nothing, anything else is a Tweak). Each file falls in the first area of `.github/bench-size/sizes.json` whose paths match it. The largest size wins and the gates of every area add up, so a feature that also changes sync code gets the plumbing gate too. A file that is in no area counts as Plumbing: add its folder to the map.

## The works gate

A Feature brings its own journey in `apps/desktop/ui/layout-tests/ux-bench/features.mjs`: it starts from a brand-new server, opens the feature from the real menus and uses it to the end. The "Feature journeys" job runs the journeys a PR adds or changes on all 8 layouts. A feature that cannot be automated gets a `manual` entry that says why, and goes on the hands-on list.

## The design sheet

A Feature that adds a screen also gets a design sheet: the same journeys keep their last screen in Night and in Day, and `ux-bench/sheet.mjs` lays them out by phone, tablet and desktop in `sheet.html` (in the `feature-journeys` artifact). Someone who did not build the screen checks it against design guide 2.2 and `docs/ui-rules.md`. When the review finds nothing, they add this line to the PR body and the job is run again:

```
Design review: passed
```

## Changing the size

Put one line in the PR body to raise or lower it:

```
Bench size: Feature
```

Lower a size only when the files say more than the change does, for example a rename across sync code that changes no behaviour.

Run it locally against your branch:

```sh
node .github/bench-size/size.mjs --title "feat(store): add-on page" --base origin/main --head HEAD --json
```

## The plumbing gate

A Plumbing PR runs "Sync promises on a fresh local stack" in `.github/workflows/plumbing.yml`. It builds the sync image from the PR, starts Postgres and sync from `deploy/docker-compose.yml` with `deploy/plumbing/stack.sh`, and runs the scripted clients in `crates/commy-stack-tests/tests/promises.rs` against it. The same job runs on main every 3 hours.

Each test is one promise a person relies on:

- what I send on one device shows on my other device
- a device that was away gets what it missed, in order
- someone who joins while the owner is away still gets the server, signed by the owner

Run the promises without Docker, against a sync server started inside the test:

```sh
cargo test -p commy-stack-tests
```

Run them against the real stack:

```sh
docker build -f crates/commy-sync-server/Dockerfile -t commy-sync:plumbing .
STACK=commy-plumbing bash deploy/plumbing/stack.sh up
. "${RUNNER_TEMP:-/tmp}/plumbing.env"
COMMY_STACK_SYNC="$COMMY_STACK_SYNC" cargo test -p commy-stack-tests -- --test-threads 1
STACK=commy-plumbing bash deploy/plumbing/stack.sh down
```

A change to how sync behaves for people adds a promise here in the same PR.

## The test iPhone and tablet

The Mac mini has a real iPhone and an Android tablet on its cable, reached by the `commy-devices` runner. "Phones at the Mac mini" in `.github/workflows/mobile.yml` installs a build on both, opens it and checks it is still running 20 seconds later. A phone that cannot be reached is reported as unreachable, not as a failure.

It runs on its own for:

- every rc tag (`v*-rc.*`): the rc's own Commy Beta build, pointed at staging, as a development build for the iPhone and the Play-signed APK for the tablet. Nothing is sent to TestFlight or Play by this run.
- every morning at 10:23 UTC: a nightly build from main, named after the last release.

`apps/desktop/mobile/phone-builds.mjs` decides what each run builds. A manual "Mobile builds" run with `devices: smoke` does the same for any version.
