# Deploying Repaso

The required `test` check runs Rust and Python tests on GitHub-hosted runners for pull requests and merge queues. A push to `trunk` or a manual **Deploy Repaso** run on that branch runs the same tests through a reusable workflow. After they pass, a GitHub-hosted Ubuntu 24.04 x86-64 runner builds the locked release, starts it with a temporary database, checks its build label and uploads `base` and `web/` as one [Actions artifact](https://github.com/actions/upload-artifact) for seven days.

Only the final deployment job uses the `repaso-deploy` runner. It has read access to Actions artifacts and streams the archive through its one allowed sudo command. The host needs neither a checkout nor a Rust toolchain.

This repository is public. Never run pull request code on this host. Labels select a runner and do not authorize workflows. Require approval for outside contributors, inspect changes to workflows before approving them and protect trunk. Merged code will run with access to the library and the signed-in Codex account.

## Host configuration

The files here are administrator-installed templates. Install updates separately as root after review.

- Install the systemd units in `/etc/systemd/system` and run `systemctl daemon-reload`. The Actions application in `/opt/actions-runner` runs as `la57-runner` under **la57-runner.service**. Keep its registration and credentials on the host.
- Install `repaso.sudoers` as `/etc/sudoers.d/repaso-deploy` with mode 0440 and validate with `visudo -c`. The only permitted command is `sudo -n -u repaso -- /usr/local/libexec/repaso-deploy`, with no arguments. It forwards the artifact ID and ZIP bytes to a local socket owned by repaso.
- Install `repaso-deploy`, `repaso-install` and `repaso-start` under `/usr/local/libexec` as root-owned executables. The socket service retains the isolated `repaso-build` account. Only `/opt/repaso/releases` needs persistent write access. The installer independently queries [GitHub's public artifact metadata](https://docs.github.com/en/rest/actions/artifacts#get-an-artifact), the originating workflow run and the trunk ref. It checks the SHA-256 digest before unpacking and refuses unexpected workflows, pull requests and obsolete commits. The archive size limit is 64 MiB and the expanded limit is 128 MiB.
- Enable `repaso-deploy.socket`, `repaso-restart.path`, `repaso.service` and `la57-runner.service`. The restart path watches a file written after the release symlink changes. The application service launches `repaso-start` under the repaso account with its existing database and dictionary paths. Nginx continues to handle authentication and HTTPS.
- The installer verifies the running release through the local config endpoint. On startup failure it restores the previous application. The original standalone installation is the fallback for the first rollout. The active and preceding releases are retained. Rollback does not revert database migrations. Back up both SQLite files before incompatible changes.

For troubleshooting, check the hosted test and build logs in Actions. Use `journalctl -t repaso-install` for the installer, `journalctl -u repaso` for the app and `journalctl -u la57-runner` for the runner. To rebuild the current head, run **Deploy Repaso** on trunk.

## Repaso ambiguity resolution

`repaso-start` sets `BASE_START_MODE=repaso` and `BASE_RELEASE` for installed releases. With both present, Base launches a single background pass over previously unprocessed ambiguous cards. It starts after binding the HTTP listener, so the health check and installer can finish while work continues. The resolver is compiled into the release binary. The installer, artifact allowlist and host scripts need no changes.

The pass uses the service account's Codex login and can consume credits across many batches. Set `BASE_RESOLVE_AMBIGUITIES=0` in the service environment to disable automatic passes. Set `BASE_LOG_TERMS=0` to suppress sentence and response content in logs. Check `journalctl -u repaso` for eligible, resolved, deferred and stale counts. If login is unavailable, the service skips the pass. After restoring login, restart the service or run the installed binary with the service account's environment and `base resolve-ambiguities`. Use `--dry-run` to preview volume or `--limit N` to cap the number of cards for a manual pass.

A file lock beside the library prevents overlapping passes. An interrupted batch may be retried on restart. Completed judgments survive restarts. See [the review rules](../README.md#resolve-ambiguous-cards-with-codex) for what remains in the human inbox.
