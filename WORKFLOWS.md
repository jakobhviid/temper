# WORKFLOWS.md — how you operate temper

The day-to-day loops, not the schema. `SPEC.md` is *what you write*; this is
*what you run* and when. Compiled into `--llm` so an agent can operate a temper
folder, not just author one.

> **Status: confirmed against Jakob's habits** (cadence, absorb-direction, fleet
> model, restore) and grounded in ReinstallScripts. Each loop maps a RIS recipe
> onto temper's verbs.

The mental model: a machine has a **declared spec** (the folder) and a **live
state**, and the spec is what the machine has been agreed to hold (Principle
#14). Every loop either converges the machine toward the spec
(**spec→machine**) or absorbs the machine's reality into the spec
(**spec←machine**). `drift` shows the gap and names both directions; `settle`
does both in one run, choosing the direction for each extra by asking you.

The spec is always written on the left and the arrow shows which way the state
moves, so the two are told apart at a glance rather than by remembering which
word came first.

**How Jakob works it (the short version):** `drift` shows the gap and **`settle`**
closes it. settle asks about each extra — keep it, no, or decide later — then
converges and removes what nobody kept, in one run (§3). The friction is
deliberate: nothing installed by hand stays unless someone says yes to it, which
is how a tried-once tool or a forgotten experiment leaves the machine. `reconcile`
is the spec-side verb for what settle does not ask about — dropping a declaration
you removed on purpose, desktop keys — or `reconcile --csw` when the machine is
simply right. The fleet is **authored in one
place** (this folder, in git) and **run per-machine** (locally, or over ssh — see
§Fleet). `restore-dconf` is used both when bringing a desktop back up *and* mid-life to
snap GNOME/Ptyxis back to the known-good snapshot.

Throughout, every verb runs against **this machine** (resolved by hostname); a
machine name is **optional** — pass one only to target or preview another (a
live `install <name>` then asks to confirm). The examples below omit it, matching
what `drift`'s Next steps print.

---

## 0. Put a machine in the folder for the first time

**When:** the box exists and is set up the way you like, but the folder has never
heard of it. (If the machine is *already* declared, skip to §1.)

```sh
temper init            # name inferred from hostname; --role to skip the ask
```

`init` adds a `[[machine]]` block (creating `temper.toml` if the folder has
none), wires up `brewfiles/<name>`, and then seeds it from the machine's live
state — it is `reconcile --current-state-wins --include-trust` under the hood, so
you get dependency-aware brew extras — only formulae installed on request, never
what Homebrew pulled in for them — `[ignore]` respected, canonical ordering, a
preview, and an undo. It refuses to touch a
machine that's already declared, pointing you at `reconcile` instead.

Seeding is the one place the probe opt-in is lifted. Everywhere else a manager
is only probed once you declare one of its packages, which is what stops a spec
that declares nothing from reporting the whole machine; `init` is the verb whose
job is to *find* what is here, so it enumerates every manager whose tool is
present. **VS Code is the exception even here** — Settings Sync stays the sole
registrar of your extensions, and adopting them wholesale is an ownership temper
does not want.

**The host package manager is the other one.** `init` does not seed what dnf, apt
or pacman report as installed by name, because on a stock image that is the base
system (over 200 packages on Ubuntu). It records it as this machine's
**baseline** instead, and says how many packages that is. From then on, only what
is installed by name after `init` is an extra — see §9c.

`init` and `setup` are different jobs: **`setup` = which folder do I use**
(records a pointer), **`init` = put this machine in the folder**.

## 1. Bring up a machine (fresh install / reinstall)

**When:** a new box, or a reinstalled one, that already has temper — from
Homebrew, or on a box without it from the install script in the README — and
brew, if the spec declares brew packages (bootstrap is out of scope — a separate
script). A Debian, Fedora or Arch box whose packages are all `apt`, `dnf` or
`pacman` lists needs no Homebrew at all.

```sh
temper setup ~/my-spec # once: record where your folder is (optional)
temper install       # full converge: packages + all config + one-time setup
temper restore-dconf # Linux desktop only: load the dconf snapshot back
```

`install` adds missing packages (brew/flatpak/mas/gext/rpm-ostree/dnf/apt/pacman), applies every
config step, and runs one-time setup. **One provider failing does not cancel the
rest.** An unavailable cask, a remote that has gone away, an rpm nothing
provides — each is reported and the run carries on, so the other managers and
every config step still converge. The summary then names the provider that could
not finish and points at `temper drift`, which lists exactly what is still
missing: temper does not parse a package manager's output to guess which entries
it lost, because the probe is what knows. `--json` carries the same list as
`failed`, so a caller can tell a short converge from a complete one. `manual` steps (e.g. `speaker-eq`) are
skipped — run them by hand. On a fresh desktop, `restore-dconf` reloads GNOME/Ptyxis
state from the snapshot (it's a separate, confirm-gated verb because it clobbers
live tweaks). *(RIS: `bootstrap.sh` → `just install` → `just gnome-restore`.)*

`install`/`update` are **quiet by default** — the underlying tools are hushed
(`brew bundle`/`brew upgrade` `--quiet`, mas's Spotlight-reindex noise muted, and
already-installed App Store apps skipped) so you see installs, changes, warnings,
and errors, not a wall of "already OK". Quiet is not silent: the package phase
shows a **spinner naming the package being installed right now**
(`⠹ Installing llvm`, and `⠹ Installing Xcode 3/49` for the one-at-a-time App
Store apps), so a multi-GB download reads as progress instead of a hang. The
tool's own output is captured and **replayed in full if the converge fails**;
Homebrew's warnings (with their bodies, which carry the remedy) print even on
success. Your own **`exec` scripts are hushed the same way**: their output is
captured and stays hidden on success (so an idempotent script's "nothing to do"
chatter can't masquerade as temper's own verdict), and is surfaced only if the
script fails. While a script runs, the progress region **steps aside**: an `exec`
is arbitrary code, and `sudo`/polkit/PAM write their prompts straight to the
terminal where a redrawing spinner would fuse itself onto them ("Place your finger
on the fingerprint reader" landing mid-progress-line, then erased by the next
tick). So the region clears for the script's duration — a prompt gets a clean line
of its own and stays there. A script still running after a few seconds names itself
in the phase's own shape, so a long one isn't a silent terminal either and reads as
one item finishing:

```text
  ⋯ 1password  exec  assets/scripts/1password-setup.sh
  ✓ 1password  exec  assets/scripts/1password-setup.sh
```

A script that finishes quickly prints only the `✓`. The waiting line is deliberately
**not** shaped like a row of the list: the leftmost glyph there is a status column
(`✓`/`⚠`/`✗`) that the eye scans for exceptions, so a progress marker sitting in it
would read as "this step has a problem". It is indented as a detail, dimmed, and says
what it is — and the `✓` that resolves it carries the elapsed time, so the pause you
just sat through is accounted for:

```text
  ✓ ptyxis             exec    assets/scripts/ptyxis-load.sh
      … still working: assets/scripts/1password-setup.sh
  ✓ 1password          exec    assets/scripts/1password-setup.sh    12s
```

Rows are **column-aligned** — app, kind, then target — so a run reads down the
page instead of zig-zagging with the app-name length:

```text
  ✓ shell              exec    assets/scripts/retire-sesh-tap.sh
  ✓ zsh                copy    ~/.zshrc
  ✓ desktop-overrides  copy    ~/Bibliotek/Programstøtte/overrides.conf
  ✓ opencode           setkey  ~/.config/opencode/opencode.jsonc:share
```

The widths come from the run's own plan (known before the first line prints), and
`drift` sizes its table the same way, so the two views line up with each other. On
a narrow terminal the target is elided from the left (`…/retire-sesh-tap.sh` still
tells you which step); redirected output is never shortened, because a log is
evidence.

Pass **`-v`/`--verbose`** (a global flag, like `--json`) to stream
every tool's — and every `exec`'s — full output instead of the spinner when
debugging. (An idempotent `exec` that re-runs each `update` should carry a `check`
hook so it's skipped, not just hushed, when already in sync.)

**Run temper as yourself, never under `sudo`.** temper works on the account it
runs as — the files in your home, your Homebrew, its undo record and package
baseline — and asks for root by itself, one command at a time, where a step needs
it. Started through `sudo` (or `doas`) it would work on root's account instead,
file its record where your own `undo` and `drift` do not look, and find Homebrew
refusing to run as root. So it says that, and asks before running anyway; without
a terminal to ask on it refuses, unless `TEMPER_ALLOW_SUDO=1` is set (`--yes` does
not answer it). A real root login is not elevated and runs as it is: to work on
root's own account, log in as root (`su -`) and run temper there.

**One password per run.** Two things in a run can need root: some casks install
through a system installer (`mactex`, `zoom`, `dotnet-sdk`, …), and your own steps —
a `sysfile` (temper places it with `sudo install`) or an `exec` script that declares
`sudo = true` because it calls `sudo` internally. temper collects all of them before
anything starts and asks **once**, at the keyboard, naming what needs it. Declaring
`sudo = true` is what keeps a script from stopping in the middle of the run to
prompt — a password or fingerprint request buried in a list of results is easy to
miss, and the keyboard may not still be there twenty minutes in. temper asks only
for root it will **really** need: an in-sync `sysfile`, or an `exec` whose `check`
passes, costs no prompt at all, because that work won't happen.

One exception, and it is permanent rather than a rough edge. Deciding a `sysfile` is
in sync means reading the file it targets, and `drift` runs unprivileged on purpose.
Where the *parent directory* denies an unprivileged stat — `/etc/sudoers.d` at `0750`
is the case in practice — temper cannot compare, so it reports `unavailable` rather
than guessing, and the converge writes the file and escalates to do it. That is one
password per run for that step, for as long as it is declared. Everything under a
world-readable parent (which is nearly all of `/etc`) resolves normally and stays
silent once converged.

> **Where one prompt isn't possible.** Reusing a credential across processes depends
> on how this machine's sudo caches it. With `timestamp_type=tty` (sudo's documented
> default) or global caching, temper's single up-front prompt covers everything. Where
> credentials are cached per **parent process** (`ppid` — the effective default on
> some Fedora builds regardless of what `man 5 sudoers` states), a script's own `sudo`
> has a different parent and must authenticate again; no amount of asking early can
> change that. temper measures this rather than assuming, and says so plainly instead
> of promising a quiet run it can't deliver. The sudoers fix depends on whether there
> is a terminal: `Defaults timestamp_type=tty` covers a run you start yourself, and
> **`global`** covers one where there may be no tty at all — an agent session, a
> service, anything driving temper without a terminal. That distinction is load-bearing
> rather than pedantic: `man 5 sudoers` says of `tty` that "if no terminal is present,
> the behavior is the same as ppid", so `tty` collapses into exactly the problem it was
> meant to fix, while `global` keys on the user and holds either way. Steps temper
> escalates *itself* (`sysfile`, and a `block` with `owner`/`group`/`mode`) are
> unaffected, since temper is the parent. Homebrew asks per cask, and
and sudo's timestamp expires (5 min by default) during the multi-GB downloads in
between, so a big converge would otherwise prompt over and over, hours apart.
temper checks up front whether this run will touch any such package, names them,
and asks **once** before anything downloads — then holds the timestamp open for
the rest of the run. Nothing to ask for means no prompt at all: a converged machine,
a spec with no pkg-based casks, and every read-only verb stay password-free, and
so does `--dry-run`. Set `TEMPER_NO_SUDO_KEEPALIVE=1` to opt out (you'll get
Homebrew's per-cask prompts back). App Store prompts are Apple's own and can't be
cached this way — `mas` may still ask per app.

**Something that asks mid-run is named, not drawn over.** When a program temper
runs asks for a password or an answer on the terminal anyway — a `sudo` that cannot
reuse the run's login, polkit, an `ssh` passphrase under `git pull` — the progress
line stops drawing, the question stays on screen, and temper says who is asking and
for what (`sudo is asking for jakob's password, to run \`dnf install -y cowsay\``).
Answer it there; the progress line comes back once it is answered.

**Unattended runs say so instead of dying mysteriously.** Over ssh without a tty, from
cron, or with stdin piped, there is nowhere to type a password — so a run that needs
root warns up front, naming what needs it, rather than looking healthy until the
escalation itself fails with a bare `sudo install … failed`. Same if `sudo` isn't
installed at all. A run needing no root is unaffected and stays silent.

**How temper finds the folder (why you rarely have to tell it).** temper
resolves its home in this order, first hit wins: `$TEMPER_DIR` → walk up from the
cwd → a saved pointer (`temper setup <dir>`) → **auto-scan** for any folder
holding a `temper.toml`, whatever its name: directly in `~`, up to three folders
deep in a dev parent (`~/Developer`, `~/dev`, `~/src`, `~/code`, `~/projects`,
`~/repos`, … in any case), up to two deep in a cloud-sync root (each
`~/Library/CloudStorage/*` client, iCloud Drive, `~/Nextcloud`, `~/Dropbox`,
`~/OneDrive`, `~/ProtonDrive`, `~/Google Drive`, `~/Sync`), and up to three deep
in `/media` and `/run/media/$USER`. It skips hidden folders (except `.temper`)
and does not look inside other git checkouts. So on a fresh box you have three
no-fuss options: clone/sync your folder somewhere the scan reaches (e.g.
`~/Developer/Private/my-fleet`) and it's found automatically; or run
`temper setup` — with no argument it lists what it found and lets you pick one
(Enter takes the first) or paste a path, saving the pointer; without a terminal
it pins a lone match and refuses to choose between several. `temper setup <dir>`
sets one directly. Or export `TEMPER_DIR`. If several folders are found and none
is pinned, temper refuses to guess and tells you to run `temper setup`. If the
saved folder has moved, temper says so before anything else: when the scan finds
exactly one folder it uses it and saves it as the new pointer, and otherwise it
stops and names the old path, so a lost folder is never mistaken for a fresh
machine (`init` also names it before offering to create one). temper only
*locates* the folder — getting it onto the box (git clone, a synced cloud folder,
a USB copy) is not temper's job.

## 2. Stay current (routine maintenance)

**When:** periodically — the safe, boring upgrade.

```sh
temper update
```

Upgrades the declared package set (`brew upgrade` + `flatpak update`), re-applies
`always` config steps (so hand-drift is corrected), and backfills `ensure` steps
that are missing. It never upgrades through rpm-ostree, dnf, apt or pacman: the
OS owns those versions, so keep using `rpm-ostree upgrade`, `dnf upgrade`, `apt
upgrade` or `pacman -Syu` (or the OS's own updater) for them. It does **not** add newly-declared apps wholesale (that's an
`install`), and it never runs `restore-dconf` (reloading a snapshot would clobber live
tweaks). *(RIS: `just update`, which deliberately excludes gnome-restore.)*

The summary reports what the run **changed**, not what the machine declares —
`upgraded 6 packages` (measured by diffing installed versions across the upgrade,
so a failed upgrade can't claim credit) or `packages already current`.
The package managers' own output is captured: a converged machine is near-silent
except for a spinner, warnings and errors always print, and a tool's private
verdict ("Nothing to update.", about *its* remotes) is never shown as temper's.
`-v` streams everything the tools print.

> **Keep temper itself current across the fleet before using a new manifest
> field.** Because unknown fields are rejected (`deny_unknown_fields`), a machine
> on an older temper doesn't *skip* a field it doesn't know — it fails to parse
> the whole manifest, breaking that machine's entire converge, not just the step.
> So a new field (a new `setkey` backend, `template`, `append`, …) sets a version
> *floor*: bump temper everywhere first, and note the floor in the commit/recipe.
>
> temper helps you catch this: it stamps `temper_version` into `temper.toml` on
> every write, so a box running an older temper can tell a *version skew* (the
> folder came from a newer temper) from a genuine typo. On a skew it says so —
> and, on a Homebrew install (macOS or Linuxbrew), offers to run
> `brew upgrade temper` and re-run your command, instead of dumping a cryptic
> `unknown field` error. Without Homebrew, re-run the install script (`curl
> -fsSL https://raw.githubusercontent.com/jakobhviid/temper/main/install.sh |
> sh`), which puts the latest release over the old binary. Tune this with
> `temper configure set update.mode <off|warn|prompt|auto>` (default `prompt`).
> `auto` upgrades unattended — **only temper**, never your other packages.
> (`temper upgrade` is an alias for `temper update`.)

## 3. Settle a machine (the core habit)

**When:** drift lists extras — you installed or tried something by hand — or you
just pulled a fleet change. This is the loop you run most.

```sh
temper settle
```

settle asks one question per extra (installed here, declared nowhere), then makes
the machine match what was agreed:

```text
settle atlas: 2 extra(s) on this machine, not in the spec
  Enter answers no. Later leaves it in place this run, and settle asks again next time.

  brew jq — on this machine, not in the spec
    keep it? [y] yes, add it to the spec · [N] no, remove it · [l] decide later y

  flatpak "Flatseal" (com.github.tchx84.Flatseal) — on this machine, not in the spec
    keep it? [y] yes, add it to the spec · [N] no, remove it · [l] decide later l
```

- **yes** adds it to this machine's own spec — its Brewfile, or the matching
  list in its `[[machine]]` block — where `reconcile` writes. Never a bundle.
- **no** (Enter) removes it, with the dependencies only it needed, as `prune`
  does. An extra something installed still needs is marked as a dependency
  instead (it leaves with what needs it), and the question says so; a tap is
  untrusted.
- **later** leaves it installed and out of the spec for this run. `drift` keeps
  listing it, and the next settle asks again — the answer for something you are
  trying out.

Where this machine has nowhere to declare an extra — a brew package on a machine
with no `brewfile` — the question offers only no and later, and says why.

Then one plan and one confirm:

```text
settle atlas
add to the spec
  + brew "jq"  → brewfiles/atlas
remove
  - brew cowsay
left for later
  · flatpak "Flatseal" (com.github.tchx84.Flatseal)
then it converges the machine as `temper install` does: missing packages, config.
⚠ `temper undo` reverts the spec edits and what the converge installs — not the removals.

settle atlas? this adds 1 to the spec, uninstalls 1 package(s) [y/N]
```

The run writes the spec edits, converges exactly as `install` does (repos,
missing packages, config, one password ask), then prunes everything not agreed.
If the converge changes what a removal frees, the new work is listed and asked
about before it happens. On a git-backed home the spec edit is committed as
`save` would when `[git].auto_commit` is on, and reminded about otherwise.

What settle does not ask about:

- **Declared items.** They are agreed already: a missing package is installed and
  drifted config re-applied. To drop a declaration you removed on purpose, run
  `temper reconcile`.
- **What the spec already removes.** A file a dropped step left behind, and a
  retired path or package, are in the plan's remove list, never asked about.
- **Desktop keys.** dconf drift is `reconcile` (absorb) or `restore-dconf` (reset).
- **Ignoring.** "Not mine to manage" is a different question from "do I want
  this?", and offered beside it, it is the one answer that hides bloat for good.
  Silence an extra with `[machine.ignore]`, or `reconcile`'s `i`.
- **What it cannot see.** A package manager that is `unavailable` contributes no
  questions and no removals.

**Without prompts.** `--add NAME` and `--later NAME` answer one extra each
(repeatable; a name as `prune` takes it — `jq`, `brew jq`, a uuid, a tap).
`--yes` answers no to every other extra and skips the confirm. `--dry-run` shows
the questions and the plan and changes nothing. A name that matches no extra
stops the run before anything happens.

```sh
temper settle --dry-run
temper settle --add jq --later com.github.tchx84.Flatseal --yes
```

`--json` without `--yes` is a preview: `questions` — each with `item`, `list`,
`answer`, `answered` (false: no one answered, so it defaults to no) and
`declare` (the file a yes writes) — and the `prune` plan. With `--yes` it runs
and adds `applied`, `install`, `removed`, `failed` and `reboot`.

**One run, one undo.** The spec edits and the converge are one run in the
journal, so `temper undo` reverts both. Removals cannot be undone, and the plan
says so before you confirm.

settle is `reconcile`'s add answer, `install` and `prune --later` in the one order
that does not undo itself. Run apart, the order is yours to get right:
`reconcile --csw` before `install` drops everything the fleet added that this box
has not installed yet, and `prune` before deciding removes what you meant to keep.

## 3b. The drift loop (reading each finding)

**When:** anytime you want to know "is this machine what I said it should be?" —
read-only, so run it freely.

```sh
temper drift
```

The report groups findings by app, surfaces out-of-sync items in red, collapses
in-sync apps, and ends with **Next steps** — the exact command for each way out
of the drift. You pick a direction and run what it prints:

- **Config drifted** (a file/key/assert): `temper install` re-applies
  it, or `temper undo` reverts the last run.
- **Packages missing:** `temper install --packages-only` (add them, no
  config churn) — the additive "install-missing" flow.
> **"changed" is a measured claim.** An `exec` with no `check` hook has no drift
> story: temper ran it and genuinely cannot tell whether it did anything, so it
> reports `ran (no drift-check)` and stays out of the changed count. That is why a
> converged machine can report `0 changed` even with such steps. Give the step a
> `check` hook and it becomes measurable. Repository files — rpm repos, apt
> sources, pacman repos and their keys — are written outside the journal, so they
> are counted apart: `… 0 changed, 2 repo file(s) written`.

- **Packages installed but not declared (extras):** `temper settle` decides
  each one — keep it, remove it, or decide later — and enforces the answers
  (§3). Or take one direction for all of them:
  - converge spec→machine: `temper prune` (uninstall them, asks first — `c`
    at the confirm chooses per item);
  - absorb spec←machine: `temper reconcile` (interactively add/drop).
    or `temper reconcile --csw` to take the machine's state for every item
    at once (see §5);
  - or neither: `[ignore].<manager>` (fleet) / `[machine.ignore]` (this box).
    An ignored package is not just unreported — it is **protected**, and `prune`
    leaves it alone. That matters because `brew bundle cleanup` decides for
    itself what to remove, so temper has to name the ignored packages in the
    file it hands over rather than merely filtering them out of the report.
  - An extra is what someone **asked for**, never what it pulled in. Install
    `jq` by hand and drift, `reconcile` and `prune` name `jq`; `oniguruma`, which
    Homebrew installed for it, is not an extra and is never offered to the
    spec. `prune` removes `jq` and lists `oniguruma` beside it as "a dependency
    only the packages above needed". A formula Homebrew already held as
    unneeded before — what `brew autoremove` would take — is left alone and
    counted. dnf, apt and pacman work the same way (§9c).
  - An extra something declared still needs is kept. `brew bundle install`
    marks every formula a Brewfile names as asked for, so deleting a line —
    `brew "oniguruma"` from a Brewfile that also declares `jq` — leaves a formula
    Homebrew holds as asked for that nothing declares. drift lists it with what
    needs it (`jq needs it`); `reconcile` declares it again; `prune` keeps it
    installed and marks it as a dependency (`mark brew oniguruma as a
    dependency`, counted as "kept and marked as dependencies"), so it leaves
    with `jq`. That is how to slim a Brewfile that lists dependencies: delete
    the lines, then `temper prune`.

> **An empty prune says why it is empty.** A manager that is installed and
> failing cannot be asked what it holds, and its silence is not the same as
> having nothing. `prune` names it — `unavailable` in `--json`, a yellow line on
> the terminal — so "nothing to remove" is never mistaken for a converged
> machine. Nothing it holds is ever proposed for removal; an unexamined manager
> contributes no drops at all.

> **And it says what it cannot remove.** An undeclared flatpak is removed from
> whichever installation holds it — the system one `install` writes to, or
> yours. One in a custom installation (`/etc/flatpak/installations.d/`) needs
> `--installation=NAME`, which temper does not choose for you, so it is reported
> and never counted: `unremovable` in `--json`, a yellow line on the terminal,
> and absent from the "remove N item(s)?" total. To act on one, declare it, or
> remove it yourself.

> **System-wide flatpaks over ssh are not supported.** Installing or removing a
> flatpak in the system installation is authorized by polkit, which lets an
> administrator at the desktop through without a password, and over ssh or from
> cron wants one it has no way to ask for. Run `install` and `prune` at the
> desktop for those. In an ssh session temper says so before it starts, and a
> step that fails there names the command that works from it —
> `sudo flatpak install --system <ids>` or `sudo flatpak uninstall --system <ids>`.

> **Prune some, leave the rest for later.** The confirm is `[y/N/c]`: `c` goes
> through the plan one item at a time — each package, tap, extension, layered
> rpm, remote and file, the grain `reconcile` asks at — and Enter leaves the item
> for later. Flatpaks and App Store apps are named as they show themselves
> (`flatpak "Flatseal" (com.github.tchx84.Flatseal)`). `--later NAME` makes the
> same choice without asking, and is how a `--json` run makes it; it is
> repeatable, and takes a package by name (`jq`) or as the preview lists it
> (`brew jq`), a tap, an extension uuid, a remote or a path. A `--later` that
> names nothing in the plan stops the run before anything is removed.
>
> ```sh
> temper prune --later jq --later org.gnome.Boxes
> ```
>
> The answers are the confirm: what you said `y` to is removed without a second
> question. Keeping one item can rework the rest, because what a removal frees
> depends on everything removed with it, so the plan is worked out again from
> what you keep, and anything you were not shown is said under "What you kept
> changes the rest of the plan":
>
> ```
>   · brew oniguruma stays — something you kept needs it
>   + mark brew libfoo as a dependency (it stays installed)
> ```
>
> A `·` line is something staying, with why: a dependency only what you kept
> needed, the rpm repo files a kept layered rpm re-resolves from on every
> deployment, the keys a kept pacman repo file is checked against. Those are
> said and not asked. A `+` line is work the first preview did not show, and
> prune asks again before doing it. Freed dependencies, a package manager's
> autoremove and pacman keys follow from the rest and are never asked about one
> by one; `--later oniguruma` says to leave what frees it for later.
>
> Later is for this run only. Nothing is written to the spec, `drift` still
> reports the item, and the next `prune` offers it again — the answer for a
> package you are trying out. The summary says so and names the ways to decide
> it for good: `settle` (keep, no or later) or silence it (`[machine.ignore]`).
> `--json` lists what stayed under `kept`, as `{list, item, why}` — `list` is the
> key the item would otherwise be under, and `why` is null for what you chose.
- **dnf / apt / pacman:** an extra is only what was installed by name since the
machine's baseline — the image's own packages never are. `prune` removes it with
the dependencies only it needed (all listed in the preview), and keeps one that
something installed still needs, marked as a dependency. drift also flags a
declared package the package manager holds only as a dependency, which `install`
marks as yours. §9c has the whole loop.
- **GNOME extensions installed but not declared:** like packages —
`temper settle` asks keep, no or later; or `temper reconcile` declares it for
**this machine** (its own `gnome_extensions` list), `temper prune` uninstalls it
(asks first), or `[ignore].gnome_extensions` silences it.
- **A GNOME extension is installed but switched off:** that is a state the
declaration carries, so it drifts. A bare uuid means *installed and enabled*, so
a switched-off one reports `gnome-extension-enable` and `install` turns it on.
If you switched it off on purpose, `temper reconcile` offers to record that —
"`x` is disabled, the spec says enabled — record disabled?" — and writes it into
this machine's own list:

```toml
gnome_extensions = [{ uuid = "CoverflowAltTab@palatis.blogspot.com", enabled = false }]
```

A bundle's list is shared, so an extension declared there is not offered: one
machine may not flip it for every machine composing that bundle. `drift` names
the file to edit instead.

temper asserts only the uuids it declares, by `enable`/`disable`, and never
rewrites `enabled-extensions` wholesale — so extensions the image ships and the
spec says nothing about are left alone. For the same reason a declared uuid's
membership in `enabled-extensions`/`disabled-extensions` is **not** part of the
dconf snapshot: the declaration owns that fact, and recording it twice made the
two disagree the moment either changed.
- **A machine-scope package declared but not installed:** `temper install
--packages-only` puts it back, or `temper reconcile` drops it — from the
machine's Brewfile *or* its loose `packages` list, whichever declared it. A
package a **bundle** declares is fleet scope: removing that one is a spec edit,
and then every machine's `prune` enacts it.
- **GNOME extensions declared but not installed:** two answers. `temper install
--packages-only` puts it back; `temper reconcile` offers to drop it from this
machine's own `gnome_extensions` list — the answer when you removed it on purpose and
every converge keeps reinstalling it. The prompt defaults to *keep*, so absence
alone never quietly un-declares anything.

Reconcile writes to the machine's own list, never a bundle's — a bundle's
`gnome_extensions` is shared by every machine composing it, so editing there would
change every machine off one machine's state. An extension a *bundle* declares
therefore stays a hand edit in either direction, and drift names the file.

**A package manager that could not answer** reports `package-unavailable` and is
skipped in both directions. This is not drift and does not count as out of sync:
the tool is installed but failed — `mas list` when you are not signed into the
App Store, `brew list` broken by a bad tap, `code` over ssh — so temper does not
know what is there. Fix the tool, or ignore the line; what temper will **not** do
is read the silence as "nothing is installed", because `reconcile --csw` would
then drop every declaration for that manager from your spec.

**A failed `[[assert]]`** has no verb at all: it reports a condition you resolve
yourself — a group membership clears by logging out. `drift` says so instead of
naming a command that cannot work.

If the condition is *pending* rather than *wrong*, mark the assertion
`severity = "notice"` and give it a `message`. It then reports as a cyan ℹ line
and stays out of the out-of-sync count — because a staged system update means the
machine is fine and waiting for a reboot, and a red ✗ that no `install` can ever
clear is both wrong and unactionable.

**Tap-trust drifted** (`[brew].trust`): a declared tap that isn't trusted
  (brew silently skips its formulae) → `temper install`/`update` re-trusts it;
  a tap trusted on the machine but not declared → `temper settle` asks keep, no
  or later; `temper reconcile` absorbs it into this machine's `brew_trust` (or
  `[ignore].tap`), or `temper prune` `brew untrust`s it (the spec→machine mirror). `[ignore].tap` suppresses the extra either way.

  All of that needs the spec to declare **at least one** tap somewhere. A folder
  that never mentions taps has no opinion about them, so drift reports none and
  `prune` untrusts none — the same opt-in a manager gets by having none of its
  packages declared. Without it, `prune` on a tap-silent spec untrusts every tap
  the machine has, including the ones its own formulae come from.

This four-branch package fork is the heart of it (RIS emitted it at the moment of
detection; temper prints it under Next steps, and in `--json` as `remediation`).

## 4. Add something to the spec

**When:** you want a new app/package on a machine going forward.

1. Edit the folder: add the package to a bundle, the machine's loose `packages`,
   or its `brewfile`; add config steps to the app bundle. (The `[[step]]`
   primitives and their fields are in `SPEC.md` / `temper --llm` — e.g. `setkey`
   can resolve `{{ … }}` in a value at apply time with `template = true`, and its
   `json` backend edits JSONC comment-preservingly. `PATTERNS.md` shows how to
   *compose* the primitives for common problem shapes.)
2. Apply it:

```sh
temper install                 # add packages + apply the new config
# or, packages only, no config re-run:
temper install --packages-only
```

## 5. Absorb ad-hoc changes back into the spec

**When:** you changed something on the machine on purpose and want the spec to
say so, without converging or removing anything (spec←machine). For extras,
`settle` (§3) asks the same question and then enforces the answer; `reconcile` is
the spec-only half, and the verb for what settle does not ask about — a
declaration you removed on purpose, an extension switched off, desktop keys, an
extra to route to `[machine.ignore]`. It is per item, so nothing lands in the
spec without you saying so.

```sh
temper reconcile   # the go-to: interactively add extras / drop missing entries /
                   #   route a flatpak extra to [ignore] / reconcile tap-trust /
                   #   absorb changed desktop keys, per section
temper adopt       # optional first look: just list the extras, mutate nothing
temper reconcile --current-state-wins   # take the machine's state for everything
temper reconcile --csw                  #   (same thing, shorter)
```

`reconcile` prompts per item (missing entries default to keep, extras default to
skip, and any extra can be ignored instead) and edits only what belongs to **this
machine** — its Brewfile and the lists in its own `[[machine]]` block
(`gnome_extensions`, `flatpak_remotes`, `rpm_ostree`, `dnf`, `apt`, `pacman`,
`brew_trust`, `[machine.ignore]`) — never a shared bundle, so it's safe to run
often. For dnf, apt and pacman the extras are what was installed by name since
the baseline, and a machine entry the machine holds only as a dependency is
offered for dropping (§9c). Absorbed entries are
written back in canonical order (taps → brews → casks → mas, alphabetical within
each group) so the Brewfile stays sorted instead of growing an unsorted tail.

`reconcile` also reconciles **tap-trust** the same way: a tap trusted on the
machine but not declared can be absorbed into this machine's `brew_trust` (or
routed to its `[machine.ignore].tap`), and one of its own declared taps that isn't
currently trusted can be dropped (default keep — `install`/`update` would
re-trust it). The fleet `[brew].trust` is written only with `--include-trust`. `adopt` is the read-only preview.

### `--current-state-wins` (`--csw`) — absorb everything, no prompts

When you know the machine is right and you'd rather review a diff than answer
forty questions: `--csw` answers every item with "take the machine". Extras get
added, declared-but-absent entries get dropped, changed desktop keys take the
live value. It still prints the full plan and **confirms once** — the per-item
prompts *were* the review step, so removing them without leaving anything would
land a bulk write in your spec unreviewed. `--yes` waives that last confirm.

Unlike the old wholesale dump, it makes the same surgical edits `reconcile`
always makes: only the machine's own Brewfile, `[ignore]` respected, canonically
sorted, comments intact, journaled and undoable. Taps ride along as ordinary
Brewfile entries — a `tap "user/repo"` present on the machine but undeclared is
absorbed (and sorted to the top), one declared but absent is dropped.

> **Converge before you absorb.** `--csw` reads "declared but not installed" as
> "not wanted", and on a machine that hasn't run `install` yet those are the same
> thing — so it would strip the spec down to whatever happens to be present. Run
> `temper drift` first: if it lists *missing* packages, converge (`temper install
> --packages-only`) before absorbing, or you'll adopt an incomplete machine as the
> spec. The preview and `temper undo` are your backstop either way.

> **`--csw` writes machine-scoped files only.** The fleet `[brew].trust` and
> `[ignore]` live in `temper.toml` at **fleet** scope — absorbing into them from
> one machine would silently change every other machine. So `--csw` records a
> trusted tap in this machine's `brew_trust`, and touches the fleet list only with
> `--include-trust`. An extra is always *added*, never routed to an ignore list
> (ignoring is a judgement, not a state — that stays interactive).
>
> **`--include-trust` adds, and only adds.** It records taps *this* machine
> trusts that the fleet doesn't declare — real knowledge. It will **never remove**
> a declared tap: a declared-but-untrusted tap almost always means the machine
> hasn't run `install` yet (on a brand-new box it has trusted *nothing*), and
> deleting on that basis would break every other machine in the fleet. Removing a
> tap is a fleet decision, so it stays an interactive one — reported every time,
> never automatic.

It never goes quiet about what it skipped:

```
! 2 tap-trust difference(s) NOT absorbed (fleet-scope — affects every machine):
    ublue-os/tap                 trusted here, not in [brew].trust
    jakobhviid/tap               declared, not trusted here
  → temper reconcile                          decide each interactively
  → temper reconcile --csw --include-trust    take the machine's state too
```

## 6. Capture / restore desktop (GNOME + Ptyxis) state

**When:** you tuned the desktop and want it in the spec, or you're resetting a
machine to the snapshot — both on a fresh bring-up **and** mid-life when live
GNOME/Ptyxis state has drifted and you want it back to known-good.

Desktop state is **first-class drift**: `temper drift` compares each declared
`[[machine.dconf]]` subtree against a live dump and reports it key by key, so
you find out the desktop moved without having to capture-and-diff blind.

```sh
temper drift       # per-key: missing / extra / changed, grouped per snapshot
temper reconcile   # absorb per section (= per extension) — the surgical default
temper snapshot-dconf # capture whole subtree(s) into the spec (spec←machine)
temper restore-dconf  # load the snapshot(s) back into live dconf (spec→machine)
```

Both captures run through the `strip` filter (bookkeeping + per-monitor keys
that would corrupt a round-trip), and so does *each side* of a drift compare —
a stripped key never reads as drift.

> **Absorbing writes only files this machine owns.** An extension's settings
> belong to whatever declared the extension, so one declared in a bundle several
> machines compose has a *group-scope* settings file. Capturing this box's live
> desktop into it would make whatever this box happens to hold the target every
> other machine converges towards — so `snapshot-dconf` names it and skips it,
> and `reconcile` reports its keys without offering to absorb them. Pass
> `--include-shared` to author the group's settings from here on purpose.
> Restoring and drift are unrestricted: a shared file is *meant* to be applied to
> and compared against every machine that composes the bundle.

> **A `missing` desktop key means "at the schema default".** dconf only stores
> non-default values, so absorbing one *removes* it from the snapshot — right
> after you reset something deliberately and re-tuned a few keys, wrong on a box
> where `restore-dconf` has never run. temper can't tell those apart, so `--csw` groups
> removals by section in the preview (`extensions/just-perfection — 31 removed`)
> rather than burying them one per line, and interactive `reconcile` defaults to
> keeping them.

`reconcile` prompts **per section**, which is the unit dconf itself defines: for
a snapshot rooted at `/org/gnome/shell/extensions/` that means one ask per
extension. A key holding a list (`enabled-extensions`, `favorite-apps`) is one
key, so it is one ask, shown as a member-level `+2 −1` delta rather than two
walls of GVariant. `snapshot-dconf` is the wholesale sibling when you'd rather
diff-then-trim in git than answer prompts.

A snapshot rooted at `/org/gnome/shell/` carries `enabled-extensions`, which is
also what an extension's `enabled` field asserts. **The declaration wins:**
`restore-dconf` re-asserts the declared uuids once the load is done, so the
result does not depend on whether you ran it before or after `install`. Only the
declared ones — whatever the snapshot restored for the image-baked extensions
stands.

`restore-dconf` is confirm-gated and never part of `update` (so a routine `update`
never clobbers live tweaks) — it's a deliberate, on-demand reset. It is
**journaled**: `temper undo` resets the subtree and reloads your prior state,
guarded so it skips rather than clobbers if the desktop moved since.
`temper restore-dconf --dry-run` previews which snapshots would load, touching nothing. *(RIS: `gnome-backup`/`gnome-restore`,
`ptyxis-backup`/`-restore`.)*

## 7. Undo a run

**When:** a run did something you didn't want.

```sh
temper undo --list           # revertible runs, newest first
temper undo                  # revert the most recent
temper undo <run-id>         # revert a specific one
temper undo --dry-run        # show what would revert, touch nothing
```

A drifted `setkey` names **both values** — `want 0.99, have 0.47` — under the
finding, and carries them in `--json` as `detail`. A bare "drifted" can't tell a
real difference from a formatting artefact, which is what once made a dconf
double-comparison bug take a hand-audit to find.

Reverts file writes (`copy`/`block`/`setkey` json/toml/ini), `setkey(dconf)`
values, and a whole-subtree `restore-dconf` (undo resets the subtree and reloads your
prior dump — a bare reload would leave behind every key the restore introduced).
`setkey(defaults)`, `sysfile`, and `exec` aren't journaled — undo skips them.
You find that out **before** the run rather than after: `temper install
--dry-run` lists each step it would change that `undo` could not revert, with the
reason (`assets/setup.sh — an \`exec\` runs arbitrary code; temper cannot know
what to undo`), so "can I take this back?" is answered while the run is still a
forecast.
Package installs are reverted too: what the run installed is un-installed — brew
formulae and casks, flatpaks, App Store apps, GNOME extensions, and layered rpms
(which stages a deployment, as layering did). A brew revert takes the formulae
the run installed and the formulae that leaves unneeded, and nothing Homebrew
held as unneeded before: its own whole-system autoremove after `brew uninstall`
is switched off for the run. For dnf, apt and pacman it is the packages the run
installed by name, with the dependencies only they needed; one that something
installed since has come to need is kept, marked as a dependency, and a package
the run only marked as yours is marked back (§9c). Where a package manager cannot
say which dependencies only those packages needed, its own autoremove runs
instead. An *upgrade* by
`update` is not revertible, and neither is a repo, source, tap-trust or remote
the run wrote — the run says so before it starts.

Every revert is guarded: if the target changed since, it's skipped, not
clobbered. For a subtree the guard is the **strip-filtered** dump, so ordinary
desktop churn in stripped keys doesn't quietly disqualify the undo.

A run whose changes were *all* unrevertible is still recorded, and `undo` lands
on it and says so. It has to: with nothing recorded there would be no run, and
`temper undo` would reach past it to the previous one and revert that instead —
which is the opposite of what you asked for.

A run written by a *newer* temper than the one reverting keeps its
still-understood entries revertible: an unrecognized op is skipped and counted,
not treated as a corrupt journal.

Each item is named as it goes — `✓ <path>` for a revert, and a skip says **why**
(`changed since temper wrote it`, `gone since temper wrote it`), because that is
the thing you need before deciding what to do next. `--dry-run` lists the same
items as `· would revert <path>` and touches nothing. `install --dry-run` names
the steps behind its count the same way (`· would apply zsh  copy ~/.zshrc`),
and lists any change `undo` would not be able to revert.

**`prune` reports what it did, not what it planned.** A removal that fails — a
root-owned file it could not escalate for, a flatpak installed system-wide, a
formula Homebrew did not remove — is listed as still present rather than counted
as done, and `--json` carries the
same list under `failed`. So "3 item(s) removed" means three fewer things exist,
a package kept as a dependency is counted apart ("1 kept and marked as
dependencies"), and so is what you kept ("2 left in place").

## 8. Retire something across the fleet

**When:** a config file, or a package, must be *gone* — not merely undeclared.

Not declaring something and declaring you don't want it are different. An
undeclared package is an **extra**: silent until `prune`, and re-absorbable by
`reconcile --csw`. A retired one is **drift**, every run, until it is gone.

```toml
[[machine]]                       # …or a bundle, for a group
retire = ["~/.config/old-app"]    # paths that must not exist
retire_packages = ['brew "old"']  # packages that must not be installed
```

`drift` reports each as `retired-present` / `retired-package`, and `temper prune`
enacts them with the confirm every destructive thing gets — a directory as
readily as a file, escalating only if the unprivileged removal is refused.
`[ignore]` does **not** silence a retirement: ignoring is "don't tell me",
retiring is "get rid of it". A retired formula or cask that something declared
needs is one Homebrew keeps, so `prune` cannot remove it while that stays
declared: `drift` says so, and `prune` lists it as something it cannot remove
rather than promising it.

```sh
temper retired      # every tombstone, and whether it is still doing work
```

Nothing expires on a date. A date would mean two machines on the same commit
behaving differently, and a box offline past it skipping the retirement
silently — so tombstones are **reviewed** instead, oldest first, with `temper
retired`. Delete the entry once the fleet is clean.

Files temper itself deployed usually need no tombstone at all: it records what
it wrote, so dropping a `copy`/`sysfile`/`block` step makes the file *residue*,
which `drift` reports and `prune` removes — provided it is still byte-identical
to what temper left. Edit it and temper reports it instead, and never deletes
your work. `retire` covers what that structurally cannot: files deployed before
the ledger existed, and things temper never put there.

## 9. Declare where flatpaks come from

**When:** an app comes from a remote the machine may not have.

```toml
[[machine]]
flatpak_remotes = ["vendor https://example.com/vendor.flatpakrepo"]
```

The **name** is the identity. Declared by its repository url, a remote is also
checked by url, and one configured under a different url is reported and
re-pointed. Declared by a `.flatpakrepo` file, as vendors publish them, it is
matched by name alone: the file's url is not the repository's — flatpak stores
the `Url=` inside the file — so there is nothing to compare it with.
Remotes are added *before* the packages that come from them, for the same reason
tap-trust runs before brew, and to the **system** installation, because that is
where `install` puts every flatpak and an app can only come from a remote in its
own installation. One the image provides there (flathub) already satisfies a
declaration. temper adds a remote as root, through the same one password ask as
a repo file, so it works over ssh too.

temper remembers the remotes it added, and only those are ever extras: drop a
declaration and `prune` removes the remote — after the apps — while an
undeclared remote temper did not add, flathub above all, is never reported or
touched. flatpak itself refuses to delete a remote that installed apps still use,
and `prune` reports that rather than forcing it.

## 9b. Declare where rpm packages come from

**When:** an `rpm_ostree` or `dnf` package needs a repo the machine does not have.

```toml
[[machine]]
dnf       = ["gh"]
rpm_repos = [{ repo = "assets/rpm-repos/gh-cli.repo" }]
```

The rpm-side sibling of `flatpak_remotes`, at the same two scopes. For one box,
declare it in `[[machine]]`. For every machine that composes an app, declare it
in that app's bundle, which gates it with the bundle; a bundle's entry is edited by
hand, never by `reconcile`. Ship the `.repo` file the vendor publishes — the
declaration points at an asset, not at dnf fields, because a repo file often has
to be byte-faithful. A disabled repo is one whose bytes say `enabled=0`.

**`key` is only for a repo that names its key as a file.** If the `.repo` says
`gpgkey=file:///etc/pki/rpm-gpg/RPM-GPG-KEY-vendor`, ship that key beside it as
`key = "assets/rpm-repos/RPM-GPG-KEY-vendor"`. If it says `gpgkey=https://…`
(GitHub CLI, Brave and most vendors), dnf fetches the key itself and there is
nothing to ship. SPEC's `rpm_repos` entry covers the `repo_gpgcheck=1` case.

Repos are installed **before** any package converge, so a clean machine
resolves its packages on the **first** run: dnf fetches a new repo's metadata
the first time it reads it (measured with GitHub CLI's repo on Fedora 44, Alma 8
and 9, and Rocky 10), and rpm-ostree re-reads the directory on every
transaction. The key lands before the
repo that cites it. Both go to fixed destinations
(`/etc/yum.repos.d/`, `/etc/pki/rpm-gpg/`) and take no `to`.

Layering stages a deployment, so a run that layered anything asks you to reboot —
that is rpm-ostree's model, and temper reports it rather than working around it.
One converge stages one deployment: the repo is in place for the call that
resolves against it, so the packages land on the same pass that writes it.

Removal runs the other way round: `prune` un-layers the packages first and only
then removes the repo file, because un-layering re-resolves everything still
layered. A repo temper deployed and the spec no longer declares is residue —
reported, and removed if you have not edited it. Repos the *image* provides are
never touched, and never reported, so there is no ignore list to maintain.

## 9c. Install with the distro's own package manager (dnf, apt, pacman)

**When:** a box runs Fedora or an EL rebuild (dnf), Debian or Ubuntu (apt), or
Arch (pacman), and you want packages from its own repositories. (Vendor
repositories: `rpm_repos`, §9b, `apt_sources`, §9d, and `pacman_repos`, §9e.)

```toml
# apps/cli.toml — one bundle, a list per family
os     = "linux"
dnf    = ["fd-find", "ripgrep", "tmux"]
apt    = ["fd-find", "ripgrep", "tmux"]
pacman = ["fd", "ripgrep", "tmux"]
```

```toml
# temper.toml — one machine's own additions, which reconcile also writes
[[machine]]
name = "atlas"
os   = "linux"
apps = ["cli"]
apt  = ["htop"]
```

**Which list applies where.** Package names differ between families, so each
manager has its own list, and a list applies only on a host that installs with
its manager. Elsewhere it is inert: a Debian box ignores the `dnf` and `pacman`
lines, so one bundle serves a mixed fleet. A machine's *own* list for a manager
its host does not have is a mistake and is reported `unavailable`. On an
image-based Fedora (Silverblue, Bazzite, CoreOS) dnf is present but cannot
install, so a bundle's `dnf` list is inert there too, and a `[[machine]].dnf`
list reports `unavailable`, naming `rpm_ostree` — layer it there instead.

**What temper touches, and what it leaves to the package manager.** Every
package manager records whether a package was asked for by name or pulled in as a
dependency, and its own clean-up trusts that record. temper only ever does four
things through it: install a package the spec names, mark a named package as
yours, remove a named package nothing else needs — together with the
dependencies the package manager says only that package needed — or mark a named
package as a dependency again. It never decides what a dependency is, never
upgrades (the OS owns versions), and does not run a whole-system autoremove,
which would also take unneeded packages that have nothing to do with the spec —
except as the fallback below, which the preview announces.

**`install`.** Repos and sources are written first, then one batched install per
manager, as root (one password for the whole run). apt refreshes its package
lists first. pacman installs against its sync database as it stands and never
runs `-Sy`, which would be a partial upgrade; a package it cannot find or
download usually means a stale database, and `sudo pacman -Syu` is yours to run.
Entries are package names: a group, a pattern or a provide (`vim` for
`vim-enhanced`) installs nothing of its own name, so it stays missing and the run
says so. A declared package that is already installed, but only as another
package's dependency, is marked as yours — no package changes — because
otherwise the package manager's autoremove takes it along with whatever pulled
it in. What the run installed and marked is journaled for `undo`.

**Extras start at the baseline.** The first time temper manages a package
manager on a machine — `init`, or the first `install` that declares it — it
records what had already been installed by name. Only what is installed by name
after that is an extra: `drift` reports it, `prune` removes it, `reconcile`
absorbs it. The image's own packages are never extras, and dependencies never
are. Until a baseline exists, the extras direction reports `unavailable` rather
than listing the base system. Nothing re-takes it — not `undo`, `prune` or a
later `install` — because re-taking it would fold every hand install since into
"was already here". After a distribution upgrade (Debian 13 to 14, Fedora 44 to
45), review `drift`: a package the upgrade installed by name shows up as an
extra, and you can ignore it, absorb it, or delete the baseline entry so the
next `install` records a fresh one. There is no way yet to declare that a
distro package must *not* be installed; `retire_packages` takes Brewfile tokens
only (ROADMAP).

**What drift reports.** Findings are grouped under `dnf`, `apt` or `pacman`:

```
$ temper drift
drift · m

  apt
    ✗ bc        extra  [apt-extra]
    ✗ libonig5  extra  [apt-extra]
    … 1 more in sync
```

| kind | status | meaning | answer |
|---|---|---|---|
| `apt` | `missing` | declared, not installed | `install`; or drop it from the machine's list (`reconcile`), or from the bundle by hand |
| `apt` | `installed as a dependency` | declared, but held as another package's dependency | `install` marks it as yours; or `reconcile` drops a machine entry |
| `apt` | `installed` | all N declared packages are present (one in-sync check) | — |
| `apt` | `unavailable — …` | the machine's own list on a host that cannot install with it, or the package manager failed to answer | status-only; the reason is in the line |
| `apt-extra` | `extra` | installed by name since the baseline, declared nowhere | `prune` removes it; `reconcile` absorbs it into `[[machine]].apt`, or `[machine.ignore].apt` silences it |
| `apt-extra` | `unavailable — …` | no baseline yet, or the package manager could not say what was installed by name | the next `install` records a baseline; otherwise the reason is in the line |

The same for `dnf` / `dnf-extra` and `pacman` / `pacman-extra`.

**`prune`.** The package manager simulates each removal before anything is
confirmed, and the preview shows exactly what will happen:

- `remove apt package cowsay`: an extra nothing installed needs. It goes, and so
  do the dependencies only it needed, each listed as `remove apt libcow — a
  dependency only the packages above needed`. That list is the package manager's
  own answer: dnf's "unused dependencies", pacman's `-Rs`, apt's autoremove
  computed before and after. At removal time it is worked out again, and only
  what is in both answers goes, so a run never removes more than it showed.
- `mark apt libfoo as a dependency`: an extra something installed still needs.
  It is not removed. It stays as a dependency, and the package manager removes it
  once nothing needs it. A package temper only ever marked as yours is only ever
  marked back like this.
- unremovable: the package manager could not simulate removing it, so it is left
  alone, with the reason.

Unneeded packages that are *not* from this prune — a kernel the OS replaced, a
leftover from your own removals — are only counted ("the package manager lists
N other package(s) as no longer needed") with the command that removes them.
Whether to run it is yours. On dnf 4 (EL 8, 9 and 10), working out the freed
dependencies needs root, so `prune` asks for the password before its preview,
`--dry-run` included. If the package manager cannot say which dependencies only
the removed packages needed, its own autoremove runs after the removal instead —
whole-system, so it also takes anything else it holds as unneeded. The preview
says so before you confirm (`run apt's autoremove — it could not say which
dependencies only the packages above needed…`), and `--json` lists the package
manager under `autoremove`.

What it looks like, on a Debian box where `bc` was installed by hand and an
old orphan was already there:

```
$ temper prune
  - remove apt package bc
  - remove apt libreadline8t64 — a dependency only the packages above needed
  - remove apt readline-common — a dependency only the packages above needed
  → the package manager lists 1 other package(s) as no longer needed — not from this run; `sudo apt autoremove` removes them
prune m: 3 item(s) removed
```

`prune --json` lists the removals under `dnf`, `apt` and `pacman` as bare package
names. `dependencies` (freed) and `demote` (kept as dependencies), brew's
included, hold `"<manager> <name>"` strings, `autoremove` names the package managers
whose own autoremove will run, `unremovable` holds `{manager, name, why}`
objects, `unavailable` names package managers it could not ask, `kept` what you
chose to leave in place (§3b), and `failed` names anything that did not go as
planned.

**`undo`.** It reverts an install the same way: it removes what the run
installed by name, with the dependencies only those packages needed. It marks
back what the run marked as yours. If something installed since needs one of
them, it is kept as a dependency instead. `undo --dry-run` shows all of it,
dependencies included.

**`reconcile`.** It offers each extra for `[[machine]].<manager>` (or `i` for
`[machine.ignore].<manager>`), and offers to drop a machine entry that is not
installed, or is installed only as a dependency. A bundle's list is never edited
from one machine. `reconcile --current-state-wins` takes the machine's side for
all of these.

**Where temper keeps this.** In its state directory — `$TEMPER_STATE_DIR` if set,
else `$XDG_STATE_HOME/temper`, normally `~/.local/state/temper/`: `baseline/<machine>.json`
holds each package manager's baseline, and `marked/<machine>.json` the packages
temper marked as yours without installing them. Delete a package manager's
baseline entry to have the next `install` record a fresh one.

## 9d. Declare where apt packages come from

**When:** an `apt` package comes from a vendor's repository (GitHub CLI, Docker,
VS Code) rather than Debian's or Ubuntu's.

```toml
# apps/gh.toml
apt         = ["gh"]
apt_sources = [
    { source = "assets/apt/github-cli.sources", key = "assets/apt/githubcli-archive-keyring.gpg" },
]
```

```
# assets/apt/github-cli.sources — GitHub's apt source, in deb822 form
Types: deb
URIs: https://cli.github.com/packages
Suites: stable
Components: main
Signed-By: /etc/apt/keyrings/githubcli-archive-keyring.gpg
```

`rpm_repos`' sibling, at the same two scopes and converged at the same point:
the key lands in `/etc/apt/keyrings/`, then the source in
`/etc/apt/sources.list.d/`, then apt refreshes its lists and installs — one run
on a clean machine. Ship the vendor's own files in the folder: the source, with
its `Signed-By:` pointing at `/etc/apt/keyrings/<the key's file name>`, and the
key as the vendor publishes it (an armored `.asc` works on apt 2.4 and later —
Debian 12, Ubuntu 22.04 — a dearmored `.gpg` everywhere). A source whose
`Suites:` names a release codename (`noble`, `trixie`) is per-release, and
bundles cannot be gated by release: put it on the machine (`[[machine]]
apt_sources`), or in a bundle only machines on that release list in `apps`.
On a host without apt, a bundle's sources are inert and a machine's own report
`unavailable`.

Vendors publish either a deb822 `.sources` file or a one-line `.list`
(`deb [signed-by=/etc/apt/keyrings/…] https://… stable main`). apt reads both
from `sources.list.d`, so ship whichever the vendor publishes, unchanged. temper
does not pin: when Debian or Ubuntu carries the same package, apt installs the
highest version across all sources. For one machine only, declare the source in
`[[machine]]`, as for `rpm_repos`.

Removal mirrors `rpm_repos`: drop the declaration and the files temper wrote
are residue — `deployed-file-extra` in `drift`, `residue` in `prune --json` —
that `prune` removes after the packages, if you have not edited them. Never name a source after one the image ships (`debian.sources`,
`ubuntu.sources`): temper would overwrite it, and dropping the declaration
later would delete it. To add a component or a mirror, ship a file of your own
name.

## 9e. Declare where pacman packages come from

**When:** a `pacman` package comes from a repository `pacman.conf` does not
name — a vendor's, or one that builds the AUR, such as Chaotic-AUR.

```toml
# apps/vendor.toml
pacman       = ["vendor-tool"]
pacman_repos = [
    { repo = "assets/pacman/vendor.conf", key = "assets/pacman/vendor.asc" },
]
```

```
# assets/pacman/vendor.conf — the repo's section, as the vendor documents it
[vendor]
Server = https://repo.example.com/$repo/$arch
```

The same two scopes and the same point in the converge as `rpm_repos`, with two
differences pacman makes. pacman reads repositories from `pacman.conf`, so the
first `install` adds `Include = /etc/pacman.d/temper/*.conf` there as a marked
region, beside a comment-only `00-temper.conf` (pacman refuses its whole
configuration when an `Include` matches no file), and each repo is a file in that
directory — its name must end in `.conf`. And pacman trusts a key from its own
keyring, not from a file, so the `key` — an exported public key, `gpg --export
--armor <id>`, shipped in the folder — is imported and locally signed before the
repo is written. Then `install` fetches that repo's database alone and installs:
one run on a clean machine. It does not sync the other databases; that, without
an upgrade, is the partial upgrade Arch does not support, and upgrading is
`sudo pacman -Syu`, yours to run.

`drift` reports each repo file, the `Include`, and each key: `missing from
pacman's keyring` or `not locally signed` when it is not trusted. Drop the
declaration and the repo file is residue that `prune` removes after the
packages, and `prune` deletes the keys temper imported once no declared repo uses
them — never a key the machine had before. A repo file that stays on disk keeps
the keys, because pacman checks a repo against its keyring and one whose key is
gone fails every sync: an edited file, which `prune` reports and leaves, holds
them back in the plan (listed under `kept`, with why), and a file `prune` fails
to remove holds them back in the run (reported as not removed). The `Include` and `00-temper.conf`
stay: inert without repo files, and removing them in the wrong order would leave
pacman unable to read its configuration. On a host without pacman, a bundle's
repos are inert and a machine's own report `unavailable`. The AUR itself is not
a repository — it builds from source through a helper — so `pacman_repos` reaches
it only through a repo that builds it.

## 10. Per-machine versions of the fleet lists

**When:** you want something on one box only.

Every category exists at both scopes, because "on this machine only" is an
ordinary thing to want. Declared in a bundle, a thing belongs to the group and
`reconcile` will never edit it from one machine; declared on the machine, that
machine's `reconcile` owns both directions — for every category `reconcile`
reaches. The exceptions are `rpm_repos`, `apt_sources` and `pacman_repos`: they have both scopes
like the rest, and you edit them by hand at either, because absorbing a repo means copying a file *into*
the folder rather than adding a token to a list. The matrix in
`ARCHITECTURE.md` is the per-category answer.

```toml
[[machine]]
brew_trust  = ["me/personal-tap"]   # unioned with the fleet [brew].trust
rpm_ostree  = ["proton-vpn"]        # unioned with its bundles' lists
apt         = ["htop"]              # likewise, for this box's package manager
[machine.ignore]
flatpak = ["org.example.JustHere"]  # unioned with the fleet [ignore]
```

The fleet forms stay what they are: a group decision, changed by editing the
shared spec and committing — after which every machine's `prune` enacts it. That
is why `reconcile --csw` refuses to absorb them from one box, and reports what it
skipped instead of quietly widening its remit.

## Save spec changes to git (so the folder doesn't drift)

`init`, `reconcile`, `snapshot-dconf` and `settle`'s "yes" answers — and any hand
edit — change the temper-home *folder*. If that folder is a git repo, temper helps
you persist those changes so it doesn't silently drift:

- Whenever the folder is left dirty, **any** command hints — the spec-writing
  verbs above *and* the read/apply ones (`drift`, `install`, `update`, `prune`,
  `adopt`, `restore-dconf`), so a stray hand edit surfaces whatever you run next:
  `ⓘ my-spec has uncommitted spec changes — temper save …` (it names your folder).
- **`temper save`** = `pull → add -A → commit → push`, with an
  auto-generated message (`reconcile chronos-redux: +2 -1 ~0`) unless you pass
  `-m "…"`. `--no-push` to hold. Works after hand edits too (message from the
  changed paths).
- **`temper refresh`** (alias `pull`) = `git pull` in the home — the pull-side
  counterpart to `save`. Run it from **anywhere**: temper resolves the folder, so
  you never have to find it or `cd` in just to grab a fleet change. Explicit, so
  it pulls even when `auto_pull` is off; `--rebase` (or `[git].auto_rebase`)
  rebases instead of fast-forward. A non-git home just says so.
- Prefer hands-off? Turn on the `[git]` toggles so temper auto-commits (and
  optionally pushes, and pulls before a run):
  **`temper configure set git.auto_commit true`** (then `git.auto_push`,
  `git.auto_pull`, and `git.auto_rebase` — the last makes `auto_pull` use
  `--rebase` instead of `--ff-only`, so a pull still lands when the box has
  un-pushed local commits). `temper configure list` shows the current values;
  `temper configure unset git.auto_commit` reverts a toggle to its default.
- On a **non-git** folder (Nextcloud / USB / plain dir) all of this is a silent
  no-op — syncing that folder is git/Nextcloud's job, not temper's (Principle #9).

`auto_pull` (and `save`'s pre-push pull) keep you from committing onto a stale
spec; if it can't pull (offline, diverged) it warns and continues — never blocks.
With `auto_rebase` a diverged local is replayed on top instead of warned past.

While it runs you see what it is doing (`⠹ pulling ~/Developer/my-spec`), and it
reports the **effect**: `✓ spec updated (2 commits)` when work landed — which is
also the explanation for a plan that differs from last time — and nothing at all
when the spec was already current. Inside `install`/`update` the pull is a
precondition, not the point, so "already current" is not news; in `temper refresh`,
where the pull *is* the deliverable, it says so explicitly.

**Per-run override.** `auto_pull` is the persistent default; two global flags
override it for a single run on **any** verb: **`--pull`** forces a pull even
when `auto_pull` is off (handy after a known fleet change), and **`--no-pull`**
skips it even when on (handy offline). **`temper status`** shows the home's
state + settings in one view: path, git state, resolved machine, `[git]` toggles,
and the `[update]` self-update mode.

The whole git surface, then, is symmetric: **pull** = `auto_pull` (default) ·
`--pull`/`--no-pull` (per-run) · `temper refresh` (explicit); **push** =
`auto_commit`/`auto_push` (default) · `temper save` (explicit); **status** =
`temper status`.

## Fleet: author once, run per-machine

temper acts on the **machine it runs on**. The machine *argument* selects which
**spec** to read; execution is always local. So the fleet model is:

- **Author centrally.** Edit this one folder; it travels to each machine by
  git/Nextcloud/USB. On each box, `temper setup <dir>` records where it lives.
- **Run per-machine, no argument.** On a machine, `temper install` / `update` /
  `drift` with **no machine name** resolves *this* machine by hostname. Drive
  remotes over ssh — `ssh atlas 'cd ~/my-spec && temper drift'` — so atlas resolves
  and converges *itself*.
- **The machine argument selects a spec, not a remote target.** `temper drift
  atlas` on another box checks *this* box's live state against *atlas's* spec
  (useful while authoring). A live `temper install atlas` from a different host
  **asks you to confirm** — because it would apply atlas's spec to the box you're
  on, not to a remote atlas (`--yes` skips the prompt; `--json` refuses without
  it; a differing OS is still hard-refused). To converge atlas for real, ssh in
  and run `temper install` there — with no name it resolves *itself* by hostname,
  no prompt. Installing by an explicit name is for the deliberate case (e.g.
  imaging a box whose hostname isn't set yet).

## Presence-gating in practice (why config "just works" per machine)

Steps can carry `when = { <probe> }` (skip unless present) or `needs =
{ <probe> }` (error unless present). So composing a desktop bundle on a server,
or an app whose binary is image-baked vs brew-installed, behaves correctly under
one rule — `install`/`update` print `⚠ skipped: <probe> absent`, and `drift`
reports the gated-out step status-only. You rarely think about it; it's why a
machine's app list can be generous without config landing where it shouldn't.

## Which verb touches which kind of state

The single most common surprise: running one verb and finding drift left over.
temper manages several *kinds* of state, and they do not all have the same verbs
— desktop dconf is the only one with a wholesale verb in **both** directions,
which is why it has verbs of its own.

| kind of state | onto the machine | into the spec |
|---|---|---|
| app config (`copy`/`block`/`setkey`/`sysfile`) | `install` / `update` | you author it by hand |
| macOS profiles (`profile`) | `install` only — its apply is a System Settings dialog, so `update` skips it rather than re-asking every run | you author it by hand (the `.mobileconfig` too) |
| packages (brew, cask, tap, flatpak, mas, vscode, rpm) | `install` (remove: `prune`) | `reconcile`, or `reconcile --csw` |
| GNOME extensions | `install` (remove: `prune`) | `reconcile` — both directions, on this machine's own list — or `[ignore].gnome_extensions` |
| desktop dconf subtrees | `restore-dconf` | `snapshot-dconf`, or `reconcile` per key — a bundle-owned settings file needs `snapshot-dconf --include-shared` |
| flatpak remotes | `install` (remove: `prune`) | `reconcile` — machine scope |
| rpm-ostree layered packages | `install` (remove: `prune`, which stages a deployment) | `reconcile` — machine scope |
| dnf / apt / pacman packages | `install` (remove: `prune`, for what was installed by name since the baseline) | `reconcile` — machine scope |
| rpm repos (`rpm_repos`) | `install`, before any package (remove: `prune`, after the un-layer) | you author it by hand — absorbing one means copying a file into the folder |
| apt sources (`apt_sources`) | `install`, before any apt package (remove: `prune`, after the packages) | you author it by hand, as for rpm repos |
| pacman repos (`pacman_repos`) | `install`, before any pacman package (remove: `prune`, after the packages, and the keys temper imported) | you author it by hand, as for rpm repos |
| brew tap-trust | `install` / `update` (remove: `prune`) | `reconcile` — the fleet list needs `--include-trust` |
| deployed-file residue | n/a — it is what a *dropped* step left | `prune` removes it if untouched, reports it if you edited it |
| retirements (`retire`, `retire_packages`) | `prune` enacts them | you author them by hand; `temper retired` reviews them |
| assertions (`[[assert]]`) | nothing — drift-only, you resolve the condition | n/a |

`settle` reaches every row where `prune` removes an extra and `reconcile` absorbs
one — packages, GNOME extensions, flatpak remotes, layered rpms, dnf/apt/pacman
and tap-trust — asking which per item, and converges every row `install` does.

So `snapshot-dconf` captures the **dconf** row and nothing else; a leftover finding
from any other row is not that verb failing. A **profile** is the one row whose
converge is deliberately absent from `update`: `drift` tells you it is missing and
`install` re-offers it, because a dialog can't be re-applied silently the way a
file can. And a failed **assertion** is the one drift no verb converges — a staged
ostree deployment clears on reboot, a group membership by logging out. `drift` says
so rather than naming a command that cannot work.

## Two directions, one table

| You want… | Direction | Command |
|---|---|---|
| Decide each extra, then the machine matches the spec | both, per extra | `settle` |
| Machine to match the spec (packages) | spec→machine | `install --packages-only` / `prune` |
| Machine to match the spec (config) | spec→machine | `install` |
| Spec to match the machine (per item) | spec←machine | `reconcile` |
| Spec to match the machine (everything) | spec←machine | `reconcile --csw` |
| Desktop captured into the spec (wholesale) | spec←machine | `snapshot-dconf` |
| Desktop reset to the snapshot | spec→machine | `restore-dconf` |
| A file a dropped step left behind | spec→machine | `prune` |
| Something gone for good, everywhere | spec→machine | `retire` / `retire_packages`, then `prune` |
| A machine that isn't in the folder yet | spec←machine | `init` (once) |
| Undo the last change | — | `undo` |

## Shell completions

```sh
temper completions zsh  > "${fpath[1]}/_temper"   # or bash / fish / elvish / powershell
```

Prints a completion script for the named shell to stdout; where it belongs is
your shell's business, not temper's. Worth doing once — the verb list is long
enough that completion is how you'll discover `snapshot-dconf` rather than
guessing at `snapshot`.

## Status markers

temper draws `✓` / `✗` / `⚠` / `i` / `→` from a set that renders on any terminal.
If your terminals run a patched font, opt into Nerd glyphs:

```toml
[ui]
icons = "nerd"     # default "unicode"
```

`TEMPER_ICONS=nerd` (or `=unicode`) overrides it for one terminal — font coverage
is a property of the terminal, not of the spec, so the manifest sets the fleet's
norm and the environment handles the exception. The default stays `unicode`
because Nerd glyphs are Private Use Area: an empty box on an unpatched font,
which is a worse failure than a plain `✓`.

Two glyphs are deliberately absent from the Unicode set. `ℹ` is in Unicode's
emoji set, so a colour font renders it double-width — it swallows the following
space and shifts every aligned column after it. The circled `ⓘ` avoids that but
is illegible at terminal sizes. Hence the plain ASCII `i`.

## `--json` everywhere

Every verb takes `--json` (machine output on stdout, progress/errors on stderr),
so these loops script cleanly. `drift --json` includes a `remediation` array (the
Next-steps commands); `reconcile --json` previews the plan without prompting.
