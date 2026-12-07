# Code hosting and CI

The code lives on a self-hosted Forgejo at https://git.commy.chat (`commy/commy`
public, `commy/commy-web` private). Release files do not live on the forge: they are
on releases.commy.chat (see DEPLOYING.md, "Release hosting"), so a forge outage never
stops downloads or updates.

## Where things run

| Piece | Host | Files |
|-------|------|-------|
| Forgejo (git, pull requests, Actions queue, package registry) | its own server, `/srv/commy-forge` | `deploy/forge/` |
| Route for git.commy.chat | Caddy on the forge server (`own-host` profile) | `deploy/forge/Caddyfile` |
| Linux jobs (tests, Linux builds, Android, images) | Docker Desktop on the build PC | `deploy/forge-runner/` |
| Windows desktop builds | build PC, host runner (not set up yet) | |
| macOS builds | a Mac, host runner, only when cutting a release | |

The forge server only serves git. It never runs builds, and it shares nothing with the
servers that run Commy, so a forge problem never touches them.

## The forge

```bash
docker network inspect commy-forge >/dev/null 2>&1 || docker network create commy-forge
cd /srv/commy-forge && docker compose up -d
```

On a server of its own, `.env` sets `COMPOSE_PROFILES=own-host`, which adds a Caddy that
serves git.commy.chat on 80 and 443 (`deploy/host/harden-vps.sh` with `PUBLIC_PORTS=" "`
keeps 443 to Cloudflare only). `FORGE_CPUS`, `FORGE_MEM_LIMIT` and `FORGE_GOMEMLIMIT` size
the forge for the machine. The database is SQLite, so the whole forge is the two volumes
`commy-forge_forge-data` and `commy-forge_forge-config` plus `.env`. `app.ini` lives in the
data volume at `custom/conf/app.ini` (the config volume stays empty) and holds the keys that
unlock the Actions secrets, so it always moves with the data.

Registration is closed. The admin is `commy-commander`; its first password is in
`/srv/commy-forge/admin-password` (owner only). Workflows in
`.github/workflows` run as Forgejo Actions; `uses:` actions are fetched from github.com.

Settings applied to both repositories: squash merge only, branches deleted on merge,
`main` protected (pull requests only, admins included).

## A runner on the build PC

Copy `deploy/forge-runner/` to a folder outside the repository, then register it once
with a shared secret, which never leaves the two machines:

```bash
node -e "process.stdout.write(require('crypto').randomBytes(20).toString('hex'))" > runner-secret
ssh commy-forge-host "docker exec -i commy-forge forgejo forgejo-cli actions register --name commy-pc --scope commy --secret-file /dev/stdin" < runner-secret
docker compose up -d --wait dind
docker compose run --rm --no-deps -T -v "$PWD/runner-secret:/run/runner-secret:ro" --entrypoint sh runner \
  -c 'forgejo-runner create-runner-file --connect --instance https://git.commy.chat --name commy-pc --secret "$(cat /run/runner-secret)"'
rm runner-secret
docker compose up -d
```

`CI_CPUS` and `CI_MEMORY` in its `.env` cap each container. The labels in
`config.yaml` map `ubuntu-latest`, `ubuntu-24.04`, `ubuntu-22.04`, `commy-ci` and
`commy-pc` to the `catthehacker/ubuntu:full-*` images (about 19 GB each, pulled once),
and jobs reach the runner's own Docker daemon through `DOCKER_HOST`.

Every job shares that daemon, so the runner pulls job images fresh each time
(`force_pull`), and jobs that hold signing or publishing secrets first remove
any container left on the daemon. Pull requests should still get their own
runner with its own daemon once a second machine is available.

## Secrets

Repository secrets (Settings > Actions > Secrets): `R2_ACCOUNT_ID`, `R2_ACCESS_KEY_ID`,
`R2_SECRET_ACCESS_KEY` for publishing releases, and `TAURI_SIGNING_PRIVATE_KEY` with
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` for signing updates.

## Mirroring to GitHub

When the GitHub account is available, add a push mirror on each repository
(Settings > Repository > Mirror settings): remote
`https://github.com/commy-commander/<repo>.git`, user `commy-commander`, a GitHub
fine-grained token with Contents read and write on that repository, and "sync when
commits are pushed". The forge stays the source of truth; GitHub only receives.

## Container images

Server and website images live in the forge registry, `git.commy.chat/commy/<image>`.
CI pushes with the `PACKAGES_TOKEN` secret (a token with `write:package`), and
**Promote images** signs with the key pair described in DEPLOYING.md. Uploads go
through the Cloudflare proxy, which caps a single request at 100 MB, so a layer
larger than that needs git.commy.chat set to DNS only.
