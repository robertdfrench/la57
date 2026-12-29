# Deploying Repaso

A push to `trunk` (including a merged PR) or a manual run on that branch requests a deployment. The repository runner has only the custom label `repaso-deploy`. The workflow checks out no code, requires no secrets and has no token permissions.

This repository is public. Never run pull request code on this host. Labels select a runner and do not authorize workflows. Require approval for outside contributors, inspect changes to workflows before approving them and protect trunk. Merged code will run with access to the library and the signed-in Codex account.

## Host configuration

The files here are administrator-installed templates. Updating them in Git does not change the installed privilege boundary. Install any updates separately as root after review.

- The systemd units live in `/etc/systemd/system`. The Actions application in `/opt/actions-runner` runs as `la57-runner` with its own service, **la57-runner.service**. Keep the runner registration and credentials on the host. Do not install a second runner service with svc.sh.
- Install `repaso.sudoers` as `/etc/sudoers.d/repaso-deploy` with mode 0440 and validate with `visudo -c`. The only permitted command is `sudo -n -u repaso -- /usr/local/libexec/repaso-deploy`, with no arguments. It connects to a local socket owned by repaso.
- Install `repaso-deploy`, `repaso-build` and `repaso-start` under `/usr/local/libexec` as root-owned executables. The build service fetches public trunk independently into its private checkout and builds with the locked dependencies. Its own Rust toolchain lives under `/var/lib/repaso-build`. It needs write access to `/opt/repaso/target` and `/opt/repaso/releases`.
- Enable `repaso-deploy.socket`, `repaso-restart.path`, `repaso.service` and `la57-runner.service`. The restart path watches a file written after a successful build. The application service launches `repaso-start` under the repaso account with its existing database and dictionary paths. Nginx continues to handle authentication and HTTPS.
- The builder checks the live commit through the local config endpoint. On startup failure it restores the previous application. The original standalone installation is the fallback for the first rollout. The active and preceding releases are retained. The rollback does not revert database migrations. Back up both SQLite files before incompatible changes.

For troubleshooting on the server, use `journalctl -t repaso-build` for the build, `journalctl -u repaso` for the app and `journalctl -u la57-runner` for the runner. To retry, run **Deploy Repaso** on trunk in Actions. Requests always use the current head of trunk.
