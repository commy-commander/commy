# UX bench

Walks real flows in the UI on eight layouts and looks at each screen the way a person does. It catches the problems that logs and timings miss: things drawn on top of each other, taps that miss or do nothing, swipes that tap instead of scroll, and layers that melt into what is behind them.

It runs against the browser build of the UI with its mock data, so it needs no servers or accounts. Real devices are still needed for what a browser cannot show (iOS share sheets, WebView2 full screen, Android back gestures).

## Run it

```sh
cd apps/desktop/ui/layout-tests
npm ci
node ux-bench/run.mjs                      # every flow on every layout
node ux-bench/run.mjs --layout iphone,duo  # some layouts
node ux-bench/run.mjs --flow rules-card    # some flows
node ux-bench/run.mjs --approve            # save this run as the approved set
```

Options: `--baselines DIR` (approved pictures and findings, default `ux-bench/baselines`), `--out DIR` (report, default `ux-bench/out`), `--jobs N` (layouts run side by side, default 4), `--browser chromium|webkit|firefox` (default chromium; WebKit and Firefox need `npx playwright install webkit firefox`, skip the fold, swipe and press and hold checks, and keep their own approved set).

Open `out/index.html` for the report. It shows every screen that needs a look: new findings, and pictures that changed from the approved set (now, approved, and what changed side by side). The run exits with 1 when anything needs a look.

Pictures depend on fonts, so keep the approved set on the machine that runs the bench and approve there.

## Layouts

| Name | Size | Notes |
|---|---|---|
| `iphone` | 390 x 844 | touch, iOS look |
| `android` | 412 x 915 | touch |
| `duo` | 1108 x 720 | touch, iOS look, vertical hinge at 540 |
| `ipad` | 834 x 1194 | touch, iOS look |
| `androidTablet` | 800 x 1280 | touch |
| `desktop` | 1440 x 900 | mouse |
| `desktopNarrow` | 940 x 700 | mouse, the smallest desktop window |
| `web` | 1280 x 800 | mouse, web client |

## What each screen gets

| Finding | Means |
|---|---|
| Controls overlap | two controls in the same small area are drawn over each other |
| Text on a card's edge | text from outside a card or bar sits across its edge |
| Across the fold | on the Duo, a control or a line of text sits across the hinge |
| Text runs under a control | a long name runs under a key in the same row, or off the screen |
| Runs off the screen | a menu, sheet or popover goes past the screen edge and its rows cannot be reached |
| Tap lands on something else | the middle of a control that is partly visible is covered by another control |
| Tap target under 24 px | on touch layouts, the area that answers a tap (including any invisible hit area) is under 24 px; a control cut off at the edge of a list that can still scroll to it is skipped |
| Tap does nothing | a tap in the flow changed nothing on screen and started nothing (sound, copy, share, window) |
| Nothing to tap | the control the flow needs is not on screen on this layout |
| Swipe does not scroll / Swipe also taps | a touch drag on a long list did not scroll it, or fired a tap on what the finger started on |
| Layer blends into the page | a bar, sheet or card has no visible edge where content sits right next to it, and no framed card sits just inside that edge |
| Faint text on a layer | text on a bar, sheet or card measures under 3:1 against what is actually drawn behind it |

Small targets (24 to 32 px) and targets closer than 4 px are listed as notes and do not fail the run.

A finding that is in the approved set is shown as approved before and does not fail the run, so a known issue is looked at once.

## Flows

Defined in `flows.mjs`. Each step either uses a real tap (mouse click, touch tap, or press and hold) on a control found on screen, or drives the app to a starting point. Add a flow by adding an entry with `about` and `steps`; `go.tap(label, selectors, { press: "long", expect: "clipboard" })` taps the first visible match and records what happened.

## Feature reach

This is the primary check for each release candidate: every feature since the last release is used end to end, the way a person would. The static flows above are the regression check that runs after it.

Opens every new feature in a release from the real menus, by tapping the names a person sees, and then uses it to the end (types the link, starts the video, saves the setting). Each check starts from a server made with Start fresh, so every setting is the default a real owner gets. Settings that start off and test data that is already running cannot hide a missing menu.

```sh
node ux-bench/reach-run.mjs --since v1.2.0              # every feature on every layout, in the browser build
node ux-bench/reach-run.mjs --feature activity-channel --layout iphone,web
node ux-bench/reach-run.mjs --layout desktop,web --workers 4   # four checks at once, each in its own browser context
```

In the browser build every check starts from its own fresh context, so `--workers <n>` runs that many checks at once in one browser and the report still lists them in order. Most of a check is waiting for the app to settle, so four workers finish in about a third of the time. The real web client (`--url`) runs one check at a time, since its checks share one account and one server.

The features and their routes live in `features.mjs`. Each feature lists its PRs, where it starts (`new-server` or `dm-call`), and the steps for phones and for wider layouts: `tap`, `hold`, `type` and `see`, by visible name, plus `wait` (ms), `press` (a key), `choose` (an option in a visible select; `from` names the select for device runs), `turn` (`sideways` or `upright`), `tap` with `file: true` (picks a generated picture in the file picker), `tap` with `accept: true` (says yes to the question the tap asks), `swipeDown` (swipes the open sheet down by its top edge) and `shut` (closes the open dialog with its Close key, or taps above it where it has none, as on tablets). On touch layouts `{ drag: "<server>", onto: "<server>" }` holds a server in the server list and drags it in front of the other, the way a finger does, and `{ order: ["<server>", "<server>"] }` checks that the servers are listed in that order. `see` also takes a list of texts and passes when any of them shows, for answers that differ between the browser build and the real servers. `{ away: <ms> }` closes the app on the main page for that long and opens it again. A feature that only a person can check on a real device gets `manual` with the reason. `ownServer` makes a new server for that journey on the real web client instead of reusing the run's server, for journeys whose server settings would carry over. `appOnly` skips the web app, and `realOnly` skips the browser build's mock data, for checks that need the real servers (link previews). With `--since <tag>`, every `feat` PR since that tag must appear in `features.mjs`, or the run fails and names the PR. A check fails when a name is not on screen or a tap changes nothing. Every screen on the way is also checked for controls on top of each other, text under a key and things off the screen. On the touch layouts a keyboard rises whenever a typing field has the focus, sized like the device's own. On the iOS layouts it shrinks the visible height the way iOS does; on the Android layouts the window itself gets shorter and the focused field is brought into view, the way Android does. Every typing step checks that the field is fully visible above it, not cut down by its sheet, and has nothing on top of it. A tap on a control that is partly covered lands on its visible part, as a finger would. The report (`reach-out/index.html`) shows where each check stopped, what was covered, and the last screen of every check.

On a PR, the "Feature journeys" job in UI checks runs only the journeys the PR adds or changes in `features.mjs`, on all 8 layouts with four at a time (`ux-bench/touched.mjs` picks them). A PR whose bench size is Feature (see `docs/developers/testing.md`) has to add or change a journey, or a `manual` entry that says why a person checks it, or the job fails. When the size also asks for a design sheet, the journeys run with `--day`, which keeps each last screen in Day beside the Night one, and `ux-bench/sheet.mjs` lays them out in `sheet.html`; the job then waits for the line `Design review: passed` in the PR body (see `docs/developers/testing.md`).

Real builds use the same steps:

```sh
node ux-bench/reach-run.mjs --url https://<staging web client> --profile ~/reach-profile --friend <friend> --answer "<command that makes the friend answer>"
node ux-bench/reach-device.mjs --android --serial <adb serial> --current "<server open now>" --friend <friend> --answer "<command>"
node ux-bench/reach-device.mjs --ios --appium http://127.0.0.1:4725 --udid <sim udid> --current "<server open now>" --friend <friend> --answer "<command>"
```

`--server "<name>"` reuses a server that already exists instead of making "Reach <time>". The real web client gets 3 minutes to start. After it starts, the bench waits until the page has answered without a pause of a second or more for 5 seconds (2 minutes at most) before the first step; when the page stopped answering for 5 seconds or longer on the way, the run prints a `slow-open` line, and `results.json` keeps the times under `opening`. A check that crashes is listed as crashed and the run goes on to the next one. When a friend's name matches both their own conversation and a group, the bench taps their own conversation.

Some features need a second signed-in device or a friend, so they only run against the real web client. `--twin-profile` is a browser profile signed in to the same account on its own (your other device); a copy of the main profile is the same device, so it never sees what the twin checks look for, and `--friend-profile` is one signed in as the friend. `--shared` names a server both accounts are in, with `--shared-voice` its voice channel (General by default). Steps with `on: "twin"` or `on: "friend"` run on that browser, which stays on the desktop layout; with a friend, the call checks answer the call there too. `see` and `tap` take `within` (ms) to wait for something to arrive from the other device, `see` takes `inside` (a selector) to look in one part of the screen, `gone` waits for a name to leave the screen, and `reload` and `back` act on the page. `{ plexSignIn: true }` signs in on the Plex page that "Sign in with Plex" opened, with the bench Plex account from `PLEX_EMAIL` and `PLEX_PASSWORD` in the environment (features that need Plex skip without them), and `{ plays: true }` waits for a video to be playing. `{ icons: true }` fetches every tab and Home Screen icon the page names and checks that each loads as a picture, draws, matches the size the page gives it, and that the Home Screen one is at least 180 px; with `--url` it checks the real web client's icons. `--fresh` adds a third browser on the main account that starts from an empty profile and signs in with `BENCH_SIGNIN_EMAIL` and `BENCH_SIGNIN_PASSWORD` from the environment (a brand-new web session), and with `BENCH_SIGNIN_TOTP_SECRET` (the account's base32 two-step secret) it also enters the two-step code when asked; steps with `on: "fresh"` run there, and it starts empty again for every feature. `{ signIn: true }` fills the sign-in form with that account on whichever page it runs, `{ on: "twin", offline: true }` closes that browser and `{ on: "twin", online: true }` opens it again. `{ listen: true }` starts a page's list of toasts, notifications and sounds afresh (a page that opens or reloads starts a new list), and `{ quiet: <ms>, of: "<text>" }` waits that long and fails if anything came up, or only things containing that text. `{ unread: "<name>", within }` waits for an unread mark on the server or channel with that name, `{ noUnread: "<name>" }` fails if it has one, and `{ scrollBack: <times> }` scrolls the open channel to its top that many times. Features that need what a run does not have are listed in the report as skipped. The browser build has no sync, so there they always skip:

```sh
node ux-bench/reach-run.mjs --url https://<staging web client> --profile ~/reach-ana --twin-profile ~/reach-ana-2 --friend-profile ~/reach-ben --friend Ben --shared "<server Ana and Ben share>" --layout desktop,iphone,web
```

Set `UI_BROWSER_CHANNEL=msedge` to run the journeys, and the layout tests that use `browser.mjs`, in Microsoft Edge instead of Playwright's Chromium. The Windows desktop app draws with WebView2, which is Edge, so the `Windows Edge` job in the UI checks runs the flag emoji, Tall Screen Layout and paste tests this way on the Windows runner for every UI change, and the journeys on the desktop, narrow desktop and web layouts after each merge to `main`, four at a time, keeping their report as `reach-edge-windows`. With a channel set, every browser context gets its own throwaway profile, removed when it closes, and every profile the journeys open, including `--profile` folders, starts with saved passwords, automatic sign-in and autofill turned off, so a run never offers, saves or fills passwords with the account of the machine it runs on.

`reach-device.mjs` needs the packages from `npm ci` (with `PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1` it skips the browsers, which it does not use). Android works through `adb` (uiautomator dumps and taps). iOS works through an Appium server with XCUITest, and finds controls by their accessibility label. The iOS session asks for a headless simulator (Xcode 27 has no Simulator.app); `--wda-port` and `--wda-dir` give WebDriverAgent its own port and build folder when other sessions share the Mac. It taps by the middle of each control, since a click on a web view element does nothing, types into the field it last tapped, since web view fields never report keyboard focus, and taps the middle of the screen once after each relaunch, since the first touch after launch is lost on the simulator. A step that fails on the device stops that feature, not the run. The app is restarted before each feature. The first feature that needs a server makes "Reach <time>", and later features reuse it. Without `--answer`, the call checks stop at "the friend answers" and say so. On a device, every typing step saves a screenshot (`<device>__<feature>__typing-N.png`) with the real keyboard up, for a look; `choose` taps the select named by `from` and picks the option from the list it opens (the picker wheel on iOS), `swipeDown` swipes from high on the screen until the step's name is gone, `shut` taps Close or the top of the screen, `accept` taps OK in the question that shows, and `see` with `within` keeps looking until then. Steps that only the browser build can do (`choose` without `from`, `turn`, `file`, partner steps, `tapAny`, `gif`, `picture`) stop with `browser-only`.

The UX flows in `run.mjs` also get a keyboard screen after each step on the touch layouts: the first field in the open sheet is tapped and the same keyboard checks run.

## Journeys on the test phones

The test iPhone and Android tablet cabled to the Mac mini walk the journeys in the "Phones at the Mac mini" job of Mobile builds (`apps/desktop/mobile/devices/journeys.mjs`): every journey on each nightly build, and on an rc tag only the journeys of PRs merged since the last final release (`--new-since <tag>`). Each phone gets the Commy Beta build that was just installed, the tablet first, then the iPhone through Appium with the runner's prebuilt WebDriverAgent (`--real`).

```sh
node ux-bench/reach-device.mjs --android --serial <serial> --current auto --friend <friend> --sign-in
node ux-bench/reach-device.mjs --ios --real --appium http://127.0.0.1:4727 --udid <udid> --wda-dir ~/wda-derived --wda-bundle <bundle id> --current auto --friend <friend> --sign-in
```

`--current auto` reads the name of the open server off the top of the screen. `--sign-in` checks the app is signed in first; a signed-out app signs in with `BENCH_SIGNIN_EMAIL`, `BENCH_SIGNIN_PASSWORD` and `BENCH_SIGNIN_TOTP_SECRET`, and without them the run ends as "sign-in needed" (exit 4), neither passed nor failed. Journeys a phone cannot walk (browser-only steps, a second device, Plex, call checks without `--answer`) are listed as skipped and never fail the run. `--budget <minutes>` stops starting new journeys after that long. The server the run made is deleted at the end unless `--keep-server` or `--server` is given, and `--remove "<server>"` only deletes that server. After each relaunch the run goes back to its server through the server list, since the app can open on another one.

The job reads the phones' test sign-ins from `~/.config/commy-bench/phones.env` in the device runner's home folder (mode 600, never in the repository): `TABLET_EMAIL`, `TABLET_PASSWORD`, `TABLET_TOTP_SECRET`, `IPHONE_EMAIL`, `IPHONE_PASSWORD`, `IPHONE_TOTP_SECRET`, optional `TABLET_SERVER` and `IPHONE_SERVER` (the server each phone opens on, instead of reading it off the screen) and `FRIEND`. Every address, password and secret in it is masked in the log. Results are in the `commy-device-results` artifact under `journeys/`, with a table in the job summary.

