# PR gate service

Every minute this service plans each open pull request with main's `.github/ci-map.yml`, compares the plan with the checks that ran on the PR's head, and posts one commit status, `commy gate: ready to merge`:

- `pending` while checks are still running
- `failure` as soon as any check fails, or once every run has finished and a planned check never ran, was only skipped, or a check ran that the plan did not pick
- `success` once every run has finished and every planned check passed

It posts only when the verdict changes. The logic and its tests are in `.github/ci-plan/sweep.mjs`.

## Install on the forge host

```sh
sudo install -m 600 -o root -g root /dev/stdin /etc/commy-gate.token
sudo install -m 755 commy-gate-sweep /usr/local/sbin/commy-gate-sweep
sudo install -m 644 commy-gate.service commy-gate.timer /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now commy-gate.timer
```

Paste the commy-agent token on the first command's standard input. The token needs write access to commit statuses on commy/commy.

## Check it

```sh
systemctl list-timers commy-gate.timer
journalctl -u commy-gate.service --since -1h
```

The journal shows one line per pull request whose verdict changed.
