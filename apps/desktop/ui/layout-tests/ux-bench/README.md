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

Opens every new feature in a release from the real menus, by tapping the names a person sees. Each check starts from a server made with Start fresh, so every setting is the default a real owner gets. Settings that start off and test data that is already running cannot hide a missing menu.

```sh
node ux-bench/reach-run.mjs --since v1.2.0              # every feature on every layout, in the browser build
node ux-bench/reach-run.mjs --feature activity-channel --layout iphone,web
```

The features and their routes live in `features.mjs`. Each feature lists its PRs, where it starts (`new-server` or `dm-call`), and the steps for phones and for wider layouts: `tap`, `hold`, `type` and `see`, by visible name. A feature that only a person can check on a real device gets `manual` with the reason. With `--since <tag>`, every `feat` PR since that tag must appear in `features.mjs`, or the run fails and names the PR. A check fails when a name is not on screen or a tap changes nothing. The report (`reach-out/index.html`) shows where each check stopped, what was on screen, and a picture.

Real builds use the same steps:

```sh
node ux-bench/reach-run.mjs --url https://<staging web client> --profile ~/reach-profile --friend <friend> --answer "<command that makes the friend answer>"
node ux-bench/reach-device.mjs --android --serial <adb serial> --current "<server open now>" --friend <friend> --answer "<command>"
node ux-bench/reach-device.mjs --ios --appium http://127.0.0.1:4725 --udid <sim udid> --current "<server open now>" --friend <friend> --answer "<command>"
```

`reach-device.mjs` needs no packages. Android works through `adb` (uiautomator dumps and taps). iOS works through an Appium server with XCUITest, and finds controls by their accessibility label. The app is restarted before each feature. The first feature that needs a server makes "Reach <time>", and later features reuse it. Without `--answer`, the call checks stop at "the friend answers" and say so.
