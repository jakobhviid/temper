<img src="site/icon.svg" alt="" width="96" align="right">

# temper

**Keep your machines the way you declared them.** Describe a machine — its
packages *and* its configuration — in a folder of plain, human-readable files.
`temper` makes the machine match, shows you exactly what has drifted, and can
revert what it changed.

The **tool** is public and identical for everyone. Your **spec** is a folder
*you* bring, however you like — a git repo, a synced Nextcloud/Dropbox folder, a
USB stick. How that folder gets to a machine is never temper's business: it
requires no particular host, client or layout, just a manifest it can find.

```sh
temper drift      # what's out of sync on this machine (read-only)
temper settle     # decide each extra — keep, no, or later — then make the machine match
temper install    # converge the machine to the spec
temper undo       # revert the last run
```

**A folder you can read end to end:** [jakobhviid/alloy](https://github.com/jakobhviid/alloy)
is a complete temper home for a stock Bazzite desktop — MIT, clone it and cut it
down. It is one shape rather than the shape; what makes it worth reading is that
it works through the awkward cases, each with the reasoning inline: a repo file
that has to be byte-identical to what a package's `%post` writes, a path the spec
owns that a package also writes, a marker region inside a root-owned file a
vendor co-authors. Maintained separately from this tool — `temper --llm` is the
contract, that folder is one application of it.

## Why temper

- **Real files, not a DSL.** A recipe is "as readable as a Brewfile" — an actual
  `starship.toml`, a real dconf dump, a real Brewfile, tied together by one
  manifest. No new language to learn.
- **Packages *and* config, one tool.** brew / cask / tap / flatpak / mas /
  VS Code / GNOME extensions / rpm-ostree, and the distro's own dnf (Fedora,
  RHEL family), apt (Debian, Ubuntu) and pacman (Arch) — and where they come
  from, since a flatpak remote, an RPM repo, an apt source and a pacman repo are declared
  alongside the packages that need them and converged before them. Plus file, key,
  marker-block, and root-owned `/etc` config primitives.
- **Drift is first-class.** `temper drift` is read-only and tells you what's out
  of sync **and the exact command to fix it** — in both directions.
- **The spec is an agreement.** Something installed by hand is an *extra* until
  you decide on it. `temper settle` asks about each one — keep it (it joins this
  machine's spec), no (it is removed), or decide later — then converges and
  removes what nobody kept. So what you tried once and forgot does not stay.
- **Two directions.** Converge the machine toward the spec, *or* absorb the
  machine's live state back into the spec (`temper reconcile`) — packages,
  tap-trust, *and* whole-desktop GNOME state, per key.
- **Reversible, and it says where it isn't.** File writes, dconf keys and package
  installs are journaled; `temper undo` rolls back the last run, guarded so it
  never clobbers a since-changed file. A few things are root-owned state written
  outside the journal — `sysfile`, RPM repos, apt sources, pacman repos — and a run that touches one says so
  *before* you confirm rather than after.
- **Keeps the spec in git (if it is git).** Spec-side writes can auto-commit +
  push a git-backed folder (`temper save`, or `temper configure set
  git.auto_commit true`), and `temper refresh` pulls the latest from anywhere —
  so it never drifts, and it's a silent no-op on a Nextcloud/USB/plain folder.
- **Gates on reality.** A config step runs only where its app is actually present
  (a presence probe), so one machine's app list can be generous without config
  landing where it shouldn't.
- **Lighter than the alternatives.** No inter-step data flow like Ansible, no
  world-rebuild like Nix; it adds package convergence, real drift, and machine
  identity that a dotfile manager like chezmoi doesn't have.

## Install

```sh
# Prebuilt binary — no Homebrew, compiler, or root required:
curl -fsSL https://raw.githubusercontent.com/jakobhviid/temper/main/install.sh | sh

# …or via Homebrew:
brew trust --tap jakobhviid/tap   # once: Homebrew 6 and later load a third-party tap only when trusted
brew install jakobhviid/tap/temper
```

## Quickstart

A temper folder is one manifest, a recipe per app, and the real files they deploy:

```
temper.toml           # machines + which apps each composes
apps/shell.toml       # a bundle: ordered steps (copy / setkey / block / exec / …)
assets/starship.toml  # the real config files the recipes deploy
```

```toml
# temper.toml
[[machine]]
name     = "laptop"                        # matched against your hostname
os       = "mac"                           # "mac" | "linux"
apps     = ["shell"]
packages = ['brew "jq"', 'cask "ghostty"'] # loose Brewfile-grammar tokens
```

```toml
# apps/shell.toml
[[step]]
copy = "assets/starship.toml"
to   = "~/.config/starship.toml"
```

Then, from inside the folder (or after `temper setup <dir>` records where it lives):

```sh
temper drift              # what's out of sync — reads only
temper install --dry-run  # what an install would change — writes nothing
temper install            # converge for real
```

Already have a machine set up the way you like, and no spec for it? `temper init`
writes the `[[machine]]` block for you (name inferred from the hostname) and seeds
it from what's actually installed.

`drift` is the hub: its report ends with **Next steps** — the exact command for
each way out of the drift (decide the extras with `settle`, add the missing
packages, re-apply config, absorb into the spec, or undo). See **[WORKFLOWS.md](WORKFLOWS.md)**
for the day-to-day loops, or run `temper --llm` for the whole guide in one blob.

## How it works

temper splits the **engine** (this tool — it knows nothing about any specific
machine, person, or app) from the **data** (your folder). The engine has a small,
closed set of **primitives** — `copy`, `block`, `setkey` (json/toml/ini/dconf/
macOS-defaults), `sysfile`, `exec`, the package providers — that your open,
code-free **app bundles** compose. Adding an app is a config file you write, never
a tool release.

- **[ARCHITECTURE.md](ARCHITECTURE.md)** — the model: engine-vs-data, the two
  scopes, primitives, converge/probe/gate, lifecycle, the verbs.
- **[SPEC.md](SPEC.md)** — the concrete `temper.toml` + app-bundle schema.
- **[WORKFLOWS.md](WORKFLOWS.md)** — the operating loops (drift → decide → run).
- **[PRINCIPLES.md](PRINCIPLES.md)** — the guardrails that keep it small.
- **[ROADMAP.md](ROADMAP.md)** — what's parked and what's deliberately out of scope.
- **[INTERNALS.md](INTERNALS.md)** — how temper itself is built. Only needed to
  change the tool; never to write a spec.

## Origin

temper generalizes a private ~3,900-line bash repo (`ReinstallScripts`) that
provisioned one fleet of Macs and Linux boxes — extracting the *engine* into an
open tool and leaving the *data* in a folder anyone can bring. It's built in the
same Rust-on-a-shared-tap style as its siblings [`grove`], [`amdl`], and
[`dotsync`].

## Where it runs, and how it is tested

temper runs on macOS and Linux; release binaries are built for macOS (Apple
silicon and Intel) and for Linux (x86_64 and aarch64, static, no dependencies).
On Linux, packages come from Homebrew, Flatpak, rpm-ostree on an image-based
Fedora, and the distribution's own dnf, apt or pacman.

Every release must pass the test suite and `clippy` on Ubuntu in CI first. If
either fails, nothing is published. That suite fakes the package managers. So
the Linux package support is also checked on **a 12-distribution matrix of real
systems**: as an ordinary user with `sudo`, against the real package managers,
with every outcome verified through the distribution's own tools rather than
temper's report.

| package manager | distributions in the matrix |
|---|---|
| dnf 5 | Fedora 44 |
| dnf 4 | AlmaLinux 8 and 9, Rocky Linux 10, CentOS Stream 9 |
| apt | Debian 12 and 13, Ubuntu 22.04 and 24.04 |
| pacman | Arch Linux |
| zypper, apk | openSUSE Tumbleweed, Alpine 3.22 — negative controls: temper must install and write nothing there |
| Homebrew | on Debian 13, Ubuntu 24.04 and Fedora 44 |
| flatpak remotes | on Fedora 44, Debian 13, Ubuntu 24.04 and Arch Linux |

Ubuntu 24.04, Fedora 44 and Debian 13 also run as full virtual machines. The
matrix covers:
- installing from the distribution's repositories and from a vendor's (an rpm
  repo, an apt source, a pacman repo and a flatpak remote);
- drift in both directions;
- `prune`, including the dependencies it frees and the ones it keeps;
- `undo` and `reconcile`;
- that only packages someone asked for are offered or seeded, never the
  dependencies they pulled in;
- that an unrelated package the system no longer needs is never touched.

The scripts and fixtures are in [`matrix/`](matrix/README.md), with what a
container or VM runner has to provide.

Not in the matrix: zypper and apk have no package list in temper; image-based
Fedora (Silverblue, Bazzite, CoreOS) — where packages are layered with
rpm-ostree — is the author's daily environment rather than a matrix row; and
macOS, whose Homebrew is the same code as the Linux rows run. RHEL 7
and its `yum` are not supported; on EL 8 and later, `yum` is dnf.

## Known Limitations

- **`setkey(toml)`** preserves comments and formatting, *except* the changed
  key's own inline comment.
- **`setkey(defaults)`, `sysfile`, and `exec` aren't undoable** — they mutate
  system-side or arbitrary state, not a file temper can snapshot (dconf writes
  *are* journaled and undoable, per key and per restored subtree).
- **`profile`** (macOS `.mobileconfig`) install is a manual System-Settings step —
  approving it is the user's click, and it isn't undoable. Drift covers present /
  stale / missing, in both user and device scope; a **signed** profile is the
  exception, since its identifier can't be read, and reports `unavailable`.

See `ROADMAP.md` for the full ledger of deferred features and scope boundaries.

## AI disclosure

Parts of this project were written with the assistance of AI coding agents. All changes
are reviewed by the maintainer. This is the single place that fact is disclosed; it is
deliberately kept out of the commit history.

## License

MIT

[`grove`]: https://github.com/jakobhviid/grove
[`amdl`]: https://github.com/jakobhviid/amdl
[`dotsync`]: https://github.com/jakobhviid/dotsync
