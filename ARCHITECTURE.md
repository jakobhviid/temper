# temper — Architecture

> **This describes the shipped software.** Where a capability is partial or
> absent the feature matrix below says so per column, and `ROADMAP.md` carries
> the parked items — read those two together before concluding temper does
> something. The model here was checked against the **entire** ReinstallScripts
> repo (Mac tree, the 1,399-line Linux justfile, the Linux libs and
> `install-bazzite.sh`), which is where several of the gaps in the matrix come
> from.

## What temper is

`temper` converges a machine to a declared spec. You describe what a machine
should be — its packages and its configuration — in a folder of human-readable
files, and `temper` makes the machine match, reports what's out of sync, and can
revert what it changed.

It is the generalization of the `ReinstallScripts` repo: ~3,900 lines of bash
(two aligned platform trees, `just` + `lib/*.sh`) that install and configure
Jakob's fleet of Macs and Linux boxes. That repo works, but its logic is
temper-private glue, duplicated byte-for-byte across platforms, and inseparable
from Jakob's own machines. `temper` extracts the *engine* into one open tool and
leaves the *data* in a private folder anyone can bring.

> **ReinstallScripts is the acceptance spec.** It is proven on Jakob's live
> fleet, so *it* — not this document — is the authority on **what temper must
> do**. Every RIS recipe must have a temper equivalent: a binary verb, or, only
> where a genuine constraint forbids a verb (the bootstrap paradox), a companion
> script that delivers the same result. Where these docs describe behavior that
> disagrees with a working RIS recipe, treat the **doc as the bug** — correct the
> doc (or temper) to match RIS, never dismiss the RIS behavior. "temper does it
> differently on purpose" is only legitimate once the difference is proven at
> least as good on a real machine; until then, RIS wins.

### The core split: engine vs data

- **The engine is the tool.** Public, on the Homebrew tap
  (`jakobhviid/homebrew-tap`, beside `grove`/`amdl`/`dotsync`), identical for
  everyone. It contains **zero** knowledge of any specific machine, person, or
  app.
- **The data is a folder.** Private, per-person. It holds the manifest and the
  real config files. Jakob keeps his in a **git** repo; his wife keeps hers in
  **Nextcloud**; a stranger uses a **USB disk**, Dropbox, or a plain directory.

This is the same move `dotsync` already made to `machine-sync`: take a private
`just`+`yq` shell tool and ship it as an open, manifest-driven Rust CLI where
the config lives in the user's own folder. `temper` does that for provisioning
instead of dotfile-sync, and reuses dotsync's `adopt` verb and mode-enforcement.

### Delivery-agnostic

**`temper` does not *manage* its config folder with git (or any sync client).**
It operates on "a folder that contains a manifest." How that folder arrived —
git clone, a continuously-synced cloud folder, a mounted USB disk, `rsync` — is
not temper's concern. (An `exec` *step* may still shell out to `git`/`curl` for a
specific job, e.g. cloning a tmux plugin manager — that's a step doing work, not
temper managing the folder.)

Folder discovery (built, `discovery.rs`) — first hit wins:

1. **`$TEMPER_DIR`** — explicit override.
2. **Walk up from the cwd** — you're inside the folder (or a subdir of it).
3. **A saved pointer** — `temper setup <dir>` writes `$XDG_CONFIG_HOME/temper/home`.
   A pointer whose folder has moved falls through to the scan, and every
   answer opens with the old path: a lone match is used and saved as the new
   pointer; several, or none, stop and name `temper setup`.
4. **Auto-scan** — any folder holding a `temper.toml`, whatever it is named:
   directly in `~`; up to three folders deep in a dev parent (a child of `~`
   named, in any case, `Developer`, `dev`, `src`, `code`, `projects`, `repos`,
   `git`, `work`, …); up to two deep in a cloud-sync root (the same set
   `dotsync` probes: each `~/Library/CloudStorage/*` client, iCloud Drive,
   `~/Nextcloud`, `~/Dropbox`, `~/OneDrive`, `~/ProtonDrive`, `~/Google Drive`,
   `~/Sync`); and up to three deep in `/media` and `/run/media/$USER`. Hidden
   folders are skipped except `.temper`, and a git checkout is not descended
   into — a `temper.toml` inside some other repo's examples is that repo's, not
   this machine's.

   These docs show the folder as `~/Developer/steel`: `steel` is the author's
   own fleet spec, which is private. Its public sibling is
   [alloy](https://github.com/jakobhviid/alloy), a readable folder for a stock
   Bazzite desktop, for anyone who wants to see a whole one rather than the
   fragments these docs quote. Read the path as "wherever your folder lives".

So a folder cloned or synced to `~/Developer/Private/my-fleet`,
`~/src/github.com/<you>/<repo>` or `~/Nextcloud/Apps/temper` is found with **no
configuration**. One match is used; several make temper refuse to guess and ask
for `temper setup`. A fresh box with none says where it looked and tells you to
`temper setup <dir>` or set `$TEMPER_DIR`. (Discovery only *locates* the folder —
temper never clones or syncs it; that's git/Nextcloud/rsync's job.)

### Humans and LLMs both compose it

The folder is a browsable tree of **real files** — a real Brewfile, a real
`starship.toml`, a real dconf dump — plus one manifest that ties them together.
The bar is "as readable as a Brewfile." The CLI carries the `amdl` house style:
`--json` on every command, an `--llm` guide, a global `-v/--verbose`,
journaled `undo`, human output to stdout / progress + errors to stderr.

---

## Scope decides the verb set

This is the rule the rest of the model hangs off. It is mechanical: given a
declaration's scope, which verbs may touch it is a lookup, not a judgement.

| | **fleet / group scope** | **per-machine scope** |
|---|---|---|
| what it is | a group the machine belongs to — its `os`, its `role`, a bundle it composes | this machine's own declarations |
| drift | ✅ | ✅ |
| install (conform) | ✅ | ✅ |
| prune | ✅ — but only ever for what is **un**declared | ✅ — same |
| reconcile **add** | ❌ never write a shared file from one box | ✅ |
| reconcile **remove** | ❌ | ✅ |

**Fleet is drift + install. Conform.** **Machine is drift + install + prune +
reconcile, both directions.**

The scopes do not differ in whether something can be *removed* — they differ in
**who is allowed to change the declaration**:

- **Fleet:** the declaration changes in the shared spec (a commit — a group
  decision). Every machine's `prune` then enacts it.
- **Machine:** the declaration changes on that box, via `reconcile`. That
  machine's `prune` then enacts it.

So `prune` is the **universal enactment mechanism** in both cases, and
`reconcile` is precisely "edit *this machine's* declarations". The fleet
equivalent of `reconcile` is `git commit`. An item deployed from fleet scope and
later removed from the group becomes undeclared like any other, and prune cleans
it up — that is how a fleet-scope retirement lands on every machine.

`settle` adds no cell to this table. It asks, per extra, which existing cell the
extra lands in — reconcile **add** at machine scope for "keep it", prune for
"no", neither this run for "later" — then runs `install` and the prune in one
journal run. What is declared at either scope is already agreed, so settle never
offers reconcile **remove**; that stays `reconcile`'s.

**Scope is a property of the declaration, not of the kind.** The finding
registry answers per kind, so it can say "a missing extension is absorbed by
`reconcile`" — and be wrong for the half of them a *bundle* declares, because
reconcile's candidates are machine-scope only. A drift finding therefore carries
the file where its declaration actually lives, and names that instead of a verb
with no code path for it. `gnome-extension`, `rpm-ostree` and `flatpak-remote`
answer this per item, naming the declaring file in the finding's detail.

`rpm-repo` answers it one step further up, in the finding's **app**: a repo is a
file the spec deploys to a path, so the bundle that declared it is the group the
report files it under, exactly as a `sysfile` step is filed under its bundle.
The two shapes are not interchangeable. An item that composes into a
whole-machine set — a package, an extension, a remote — has no single owner once
three bundles declare it, so attribution there is advisory and belongs in the
detail. A repo dedups by destination with one declaration winning, so the owner
is a fact, and the group is the file a reader opens. The rule that decides which
you are holding: can two declarations of this produce one converged item that
neither of them solely owns?

A corollary for anything that reports an in-sync state rather than only drift: a
finding group is not an app. The aggregate categories group under a provider
label, and the "in sync" summary counts apps the machine composes — so a label
never enters it, and a count that names a file the folder does not contain is
impossible rather than merely unlikely.

Getting this wrong is the tool's recurring defect. Every category that was built
before this rule was written down re-decided its own verb set, and each got it
wrong differently: `gext` could be added but never removed, `[brew].trust` and
`[ignore]` existed only at fleet scope yet `reconcile` edited them from a single
machine, and `rpm-ostree` had no machine scope at all.

**Every category needs both scopes**, because "I want this on this box only" is
an ordinary thing to want. A category that exists at only one scope is not
finished.

## The feature interface

A *feature* is a kind of state temper manages — `brew`, `cask`, `brew-tap`,
`brew-trust`, `flatpak`, `mas`, `vscode`, `gnome-extensions`, `rpm-ostree`,
`dnf`, `apt`, `pacman`, `dconf`, and the file primitives. A new one (`zypper`,
`npm`, `cargo`) becomes possible by answering the same eleven questions, so the building blocks
are identical for everyone and "did we finish it?" stops being a matter of
opinion.

Each column has **one definition**, below, so every implementer means the same
thing. A column may be answered `Unsupported`, but only with a **written
reason** — the awkwardness is the point, because it is the moment to ask whether
the thing simply has not been built.

| # | column | definition |
|---|---|---|
| 1 | **fleet declaration** | which file/key declares it for a group, and what gates it (`os`/`role`) |
| 2 | **machine declaration** | which file/key declares it for one machine. Required — without it the feature has no spec column and cannot be reconciled |
| 3 | **observe** | how it enumerates what is present. Must distinguish *"the tool answered, and the answer is none"* from *"I could not ask"*. The second is `unavailable`, **never** absent |
| 4 | **install / conform** | how it makes the machine match the declaration, and what it reports when it can observe but cannot converge |
| 5 | **prune** | removes what is installed but declared at neither scope |
| 6 | **reconcile add** | absorbs an undeclared item into **machine** scope |
| 7 | **reconcile remove** | drops a **machine**-scope declaration. Never a fleet one |
| 8 | **ignore** | how an item is permanently silenced, and at which scope |
| 9 | **drift** | reports both directions, and names the file the declaration lives in |
| 10 | **revertible** | journaled, or explicitly not — and if not, the user learns *before* confirming |
| 11 | **residue** | what happens to what it deployed when the declaration goes away (see "Retirement") |

The table is also **data**, in `interface.rs`: each provider records how it
answers each column, and tests hold that against the finding registry —
a provider claiming it can prune must have a kind that actually names `temper
prune`, claiming reconcile requires a machine scope to write to, and a declined
column must carry a reason. **A kind belongs to exactly one provider** — while
brew, flatpak and mas shared one `package` kind, each inherited the others'
answers, so no provider could be answered for on its own and a new row with those
kinds and every column `Yes` passed the whole suite with no code behind it. That is the feature-level version of "advice is a
mutation" (Principle #8), which nothing was checking: the finding registry made a
missing *finding* answer loud, while a *provider* could still claim a capability
with nothing behind it.

The table is also **read at runtime**, not merely asserted about: `install`
derives what a run cannot take back from the `revertible` column rather than
restating it, so a provider that becomes journaled stops being reported without
anyone remembering to look. A capability table only its own tests consult is a
comment with a test suite.

It is the registry half, not the dispatch half. Providers still have their own
function signatures; harmonising those behind a real trait is the remaining work,
deliberately sequenced after enough providers fill their columns to shape it.

### Where each feature stands

Filled in so the gaps are *readable* rather than re-argued every time someone
touches one. ✅ done · ⚠ present but wrong · ❌ absent. Columns are numbered as
above.

| feature | 1 fleet | 2 machine | 3 obs | 4 inst | 5 prune | 6 r+ | 7 r− | 8 ign | 9 drift | 10 rev | 11 res |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `brew` / `cask` / `brew-tap` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | n/a |
| `brew-trust` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | n/a |
| `flatpak` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | n/a |
| `flatpak-remote` | n/a | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | n/a |
| `mas` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | n/a |
| `gnome-extensions` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | n/a |
| `rpm-ostree` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | n/a |
| `dnf` / `apt` / `pacman` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | n/a |
| `rpm-repo` | n/a | ✅ | ✅ | ✅ | n/a | n/a | n/a | n/a | ✅ | ❌ | ✅ |
| `apt-source` | n/a | ✅ | ✅ | ✅ | n/a | n/a | n/a | n/a | ✅ | ❌ | ✅ |
| `pacman-repo` | n/a | ✅ | ✅ | ✅ | n/a | n/a | n/a | n/a | ✅ | ❌ | ✅ |
| `dconf` | ✅ | ✅ | ✅ | ⚠ | ❌ | ✅ | ✅ | ⚠ | ✅ | ✅ | ❌ |
| `deployed-files` (`copy` / `sysfile` / `block`) | ✅ | n/a | ✅ | ✅ | ✅ | n/a | n/a | ❌ | ✅ | ⚠ | ✅ |
| `profile` | ✅ | ❌ | ✅ | ⚠ | ❌ | ❌ | ❌ | ❌ | ⚠ | ❌ | ❌ |

`deployed-files` scores ⚠ on **revertible** because the class is split, and
which half you are in is a property of the target rather than the primitive. A
`copy` and an ordinary `block` journal what they wrote and revert cleanly. A
`sysfile`, and a `block` that declares `owner`/`group`/`mode`, write root-owned
state through `sudo install` and are not journaled — `undo` restores a file with
an unprivileged write, so an entry for a root path would be an undo record
guaranteed to fail, which is worse than none. The run names them at plan time
instead (Principle #7, AGENTS.md question 7), so the limit is known before it is
accepted. Teaching `undo` to escalate is the follow-on and is in `ROADMAP.md`.

An `n/a` in column 1 for `flatpak-remote`, `rpm-repo`, `apt-source` and `pacman-repo` means there
is no fleet-wide list in `temper.toml`. Each is declared in a bundle (group scope,
gated with it) or on the machine, because a remote or repo belongs to the
packages that need it, and an ungated fleet list would write one onto every box.

`rpm-repo` carries four `n/a` columns, which is unusual enough to say why in
prose. A repo is *declared* like a package and *deployed* like a file, so its
removal direction belongs to the ledger rather than to extras: only repos temper
wrote are ever reported, which is what keeps the base image's own — fedora,
updates, rpmfusion — out of the report. That answers columns 5, 8 and 11
together, and it is why there is no `[ignore]` list for repos to need. Column 6
is authoring: absorbing a repo means copying a file *into* the folder, which no
`reconcile` does. `apt-source` is the same row in apt's directories
(`/etc/apt/sources.list.d`, `/etc/apt/keyrings`), for the same reasons: the
image's `debian.sources` is never an extra, and what temper wrote is residue.
`pacman-repo` is the row again for pacman, with its key in pacman's keyring
rather than a file: `prune` deletes the keys temper imported, once no declared
repo uses them, and leaves any the machine had before.

`dnf`, `apt` and `pacman` fill every column, and two of them only because of a
rule the others do not need. **Extras (5, 6) are counted from a baseline.** Each
manager records which packages were asked for by name, apart from what they
pulled in, which is exactly the extras direction — except that a stock image
counts its own base system as asked-for: 106–123 packages on Debian, 211–225 on
Ubuntu, 39 on Fedora, about 20 on EL and 17 on Arch, measured on clean images.
Diffing that against a spec would offer `prune` the base system. So the first
time temper manages one of them on a machine (`init`, or the first `install`
declaring it), it records what was already asked for, and only what is asked for
after that is an extra. It is the line the ledger draws for files — temper-era or
not — one step wider: it also catches what a person installed by hand since.

**temper names only what the spec names; dependencies are the manager's.** Each
manager records whether a package was asked for or pulled in, and its clean-up
trusts that record. temper keeps it true for the packages it names, so a run does
four things at most: install a named package, mark one as asked-for, remove one
nothing else would go with, or mark one as a dependency again. What counts as a
dependency is always the manager's answer, never temper's.

A removal does take the dependencies it frees — the ones the manager says only
the removed packages needed — because a removal that leaves its libraries behind
is not finished. It does not run the manager's plain autoremove when the manager
can answer more narrowly, because that is whole-system: with one unrelated orphan
on the box it took that orphan too, on every family measured — Homebrew's runs
after every `brew uninstall` — and on a long-lived machine it would take old
kernels and earlier leftovers that nothing in the spec is about. Each manager
scopes the question itself — dnf's own remove lists "unused dependencies",
pacman's `-Rs` takes only its targets' — and apt and brew, which have no scoped
form, answer it as the difference between their autoremove before and after.
Unneeded packages that are not the run's are counted and named, never touched.
Only where a manager cannot answer the narrow question does its autoremove run
instead, and the preview says so before anything is confirmed: leaving the
dependencies behind would leave the junk the removal was meant to clear.

- `install` journals the names it installed, read back, not every package that
  appeared during the run: an unattended upgrade waiting on the same lock would
  otherwise be journaled, and undone. A group or a provide installs nothing of
  its own name, so it is journaled as nothing.
- A declared package the manager holds as a dependency is marked as asked-for, as
  `apt install` of it would do (dnf and pacman do not, measured on all three), or
  autoremove takes it with whatever pulled it in.
- Removal (5, and `undo`) is simulated by the manager itself (`rpm -e --test`,
  `apt-get -s remove`, `pacman -Rp`) at plan time, and the dependencies it frees
  are listed then, so the preview is the effect. At removal they are worked out
  again and only those in both answers go, by name, with each manager's own
  clean-up switched off — a run cannot remove more than it showed. Where
  something needs a package, it is marked as a dependency again rather than
  removed, and a package temper only marked is only marked back.

A list for a manager the host cannot install with is **inert**, not
unavailable — one bundle carries a `dnf`, an `apt` and a `pacman` list for a
mixed fleet, as one carries `packages_mac` and `packages_linux`. Observing and
converging are separate facts (question 2b): an atomic Fedora reads its rpm
database through dnf and cannot install with it, so a bundle's `dnf` list is inert
there too. A machine's *own* list for such a manager cannot mean anything else, so
it is reported `unavailable`, naming `rpm_ostree` where that applies. Repos and
sources follow the same rule: a bundle's `rpm_repos` on a host nothing would read
them on, or its `apt_sources` or `pacman_repos` on a host without that manager, are
inert; the machine's own are `unavailable`.

The ordering is the feature, in both directions. Repos converge **before** any
package, because `rpm-ostree install` and `dnf install` resolve against
`/etc/yum.repos.d` as it stands when the call is made. `prune` takes them **after** the un-layer, because
un-layering recomposes a deployment and re-resolves everything still layered —
so removing a repo first can strand a package nobody asked to remove. One
invariant, stated once: repos go first on the way in and last on the way out.

**One command per type, not one per item.** Nearly every provider's CLI takes a
list — `gext install UUID [UUID…]`, `mas install <id>…`,
`rpm-ostree install <pkg>…`, `brew bundle`, `flatpak install` — so a converge
issues one invocation per provider. (`flatpak remote-add` and `remote-delete` are
the exceptions: both take exactly one name, so remotes are converged one at a
time.) That is not only faster than N process spawns: for anything needing
root it is the difference between one password prompt and one per item, which is
what decides whether a converge can be walked away from.

The unit is one call **per item set**, not per run, and flatpak removal shows the
difference: an undeclared app is an extra in the system installation or the user
one, and the scope flags do not compose — `flatpak uninstall --user --system` on
an app present in both refuses as an ambiguous match. So `prune` groups the
extras by the installation holding each (the `installation` column of one `list`
call) and issues one batched uninstall per installation. Two calls carrying every
item in their scope is the principle; two calls per *app* would be the violation.
An installation temper cannot name — a custom one from
`/etc/flatpak/installations.d/`, which needs `--installation=NAME` — is reported
rather than guessed at.

The per-item loops that batching replaced were buying something real, though, and
it is kept: a batch that fails says nothing about *which* item failed, and one
bad entry must not strand the rest. So a failed batch is retried per item, which
isolates the damage and names it (Principle #6). Only what actually lands is
journaled, so a failed install never leaves an undo entry for something that was
never there.

**`undo` is the same shape backwards.** Its uninstall batches and then isolates
too, and reports what it removed rather than what it attempted — a formula that
has become another package's live dependency makes Homebrew refuse the whole
invocation, and without the fallback that one item strands the entire revert.

**Install and uninstall are a pair, in every provider.** `brew install`/
`uninstall`, `flatpak install`/`uninstall`, `gext install`/`uninstall`,
`rpm-ostree install`/`uninstall` — column 5 is just column 4 backwards, and a
provider claiming it cannot prune is usually comparing itself to the wrong
sibling. rpm-ostree looked exceptional because it stages a deployment and needs a
reboot, until you notice its own *install* does exactly that too.

The one real deviation is **brew**, which prunes via `brew bundle cleanup` rather
than `brew uninstall`, because cleanup is dependency-aware: a formula kept only as
another package's transitive dependency must not be removed. That is a
correctness requirement, and it is the documented exception rather than a second
pattern. What cleanup lists still goes through the same rule as every other
package manager: a formula Homebrew holds as a dependency (`installed_on_request`
false) is never an extra — it is offered by no `reconcile`, seeded by no `init`,
and removed only as a dependency an extra freed, or kept when it was unneeded
already. One Homebrew holds as asked for is an extra even when cleanup keeps it
because something declared needs it, and `prune` marks it as a dependency, as it
does for dnf, apt and pacman: `brew bundle install` marks every declared formula
as asked for and nothing unmarks it, so without that a dependency line deleted
from a Brewfile would be asked for forever, and never leave with what needed it.

**Column 10 was never a real constraint, and saying so cost a release.** "Packages
cannot be journaled" was repeated until someone asked why: the set temper installs
is known *before* the converge — temper computes what is missing in order to
install it — and every provider's uninstall is its own install backwards. `gext`,
`rpm-ostree`, `dnf`, `apt` and `pacman` journal what they installed, and `undo`
removes exactly that.

The one genuinely unrevertible operation is an **upgrade** — reverting one means
pinning a prior version whose bottle or commit may be gone — and that belongs to
exactly two providers, because `update` only ever upgrades **brew** and
**flatpak**. temper never runs `rpm-ostree upgrade`: on an atomic host the OS
owns that, layered packages come along with the deployment, and temper only ever
layers or un-layers. Nor does it upgrade through `dnf`, `apt` or `pacman` — on a
mutable distro the OS owns versions just the same. `gext` likewise only installs.
So for all of those the revert story is unconditional.

**VS Code extensions are deliberately outside this table.** temper converges a
`vscode "…"` token if you declare one, but the probe invariant means a spec that
declares none never runs `code --list-extensions` — Settings Sync stays the sole
registrar. Listing it as a managed provider would claim an ownership temper does
not want.

**Every package provider journals its installs**, so `undo` removes exactly what
a converge added. Which providers those are is an exhaustive match rather than a
list (`packages::journal_provider`), and a test holds it against the uninstall
arms `undo` dispatches to — journaling something that cannot be un-installed is
a promise made at install time and broken at undo time. `tap` is the one
deliberate `None`: a tap is not installed but *tapped*, and it comes and goes
with the Brewfile that names it, which is why no `brew untap` exists anywhere in
the tree. What remains unrevertible is narrow and specific: the
brew/flatpak **upgrade** phase of `update` (reverting one means pinning a prior
version whose bottle or commit may be gone), and the deliberately-unjournaled
`setkey(defaults)` (`defaults read` loses the value's type), `sysfile` and `exec`.

Those limits are named in the **plan**, not the report. `install --dry-run` lists
every step it would change that `undo` could not revert, each with its reason, so
the answer arrives while the run is still a forecast (AGENTS.md question 7). Only
steps that would actually change something are listed: an in-sync `sysfile` costs
nothing and is not a limit anyone has to weigh.

- **col 4, `dconf`** — `restore` is excluded from `install`/`update`, which is a
  symptom of the recording model, not a property of the store (see below).
- **col 4, `profile`** — its apply is a GUI dialog a human must approve, so it
  cannot converge unattended or headless.
- **col 9, files/profile** — one direction only: there is no extras direction,
  because of col 11.
- **`block` residue is the region, not the file.** The file belongs to the user —
  a `.zshrc` — so retiring a block is an *edit*: the marker-delimited region is
  removed and the file stays. `(file, marker)` is also the entry's **identity**,
  so two blocks in one file are two pieces of residue. The ledger hashes the
  region body, so the same "untouched or reported" guard applies to the part
  temper actually wrote. Recording the path and deleting it would have been the
  most destructive thing in the tool.

### Naming: be specific, minimise overlap

A feature is named for the **mechanism**, not the family or the desktop, because
the family will get a second member and the desktop will get a second store.
`rpm-ostree`, not `rpm` — `dnf` installs rpms too, and is a different feature
rather than a variant.
`brew-trust`, not `trust` — flatpak remotes and apt keys are also trust.
`gnome-extensions`, not `extensions` — VS Code extensions are managed here too,
and that collision is already live. `snapshot-dconf`, not `snapshot-gnome` —
dconf is present under KDE, so the desktop was never the right noun.

## Retirement — what happens to residue

Removing a declaration leaves residue, and whether that matters depends on one
property:

> **Enumerable state needs no tombstone. Non-enumerable state does.**

Packages self-clean: drop it from the spec, `prune` sees an extra, it goes.
Nothing accumulates. Files do not — temper keeps a per-run journal for `undo`,
not a ledger of what a spec deployed, so a deleted `copy` step leaves its file on
every machine forever with nothing reporting it.

So retirement is two mechanisms, not one:

- **A deployment ledger** makes file residue enumerable, which gives the file
  primitives a real extras direction and lets `prune` answer it like any package.
  It is hash-guarded exactly as `undo` is: remove it if it is unmodified since
  temper deployed it, **report** it if you have edited it. Most retirements then
  need no tombstone at all.

  Three properties keep it from deleting the wrong thing. Its keys are compared
  **resolved**, so re-spelling a still-declared target is not a retirement. A
  source temper cannot read still yields an entry, with no hash — declared, and
  never removable, because an unknown hash must not read as a matching one. And
  what is removed stops being recorded, so a path prune deleted does not come
  back as drift.

  Until then it stays recorded. A converge records what the spec deploys and
  keeps every entry for something still on disk that the spec no longer
  declares, so a machine that pulls a dropped step and runs `install` before it
  ever runs `prune` still sees the file as residue.
- **An explicit tombstone** — a `retire` list, at bundle or machine scope —
  covers what a ledger structurally cannot: files deployed before the ledger
  existed, and things temper never deployed but that must be gone. It is
  distinct from `[[assert]] absent`, which *reports* a condition you resolve
  yourself; a `retire` entry temper enacts, via `prune`, with the confirm every
  destructive thing gets.

Tombstones are reviewed, not expired — `temper retired` lists every entry and
whether it is still doing work, which is what stops them accumulating unseen. A
date on one would be **metadata a listing sorts by**, never a trigger: behaviour that changes with the wall clock would mean two
machines on the same commit doing different things, and a machine offline past
the date would skip the retirement silently. The review sweep is a verb that
lists tombstones oldest-first — which is what stops them accumulating unseen,
without a second folder to become a junk drawer.

## dconf has three owners, not one store

A desktop key store is not one feature. Measured on a real fleet, **95% of the
keys in a whole-desktop snapshot were extension settings** (262 of 274 on one
machine, 267 of 280 on another); the remainder was five sections, one of them
global shortcuts. Treating that as a single blob made the snapshot a *second
owner* of keys a bundle already declared, kept apart only by a hand-maintained
`strip` list that rots the moment you forget an entry.

Split by who owns the key:

| owner | what it covers | how it is declared |
|---|---|---|
| **the extension** | the extension's own dconf subtree (read from its gschema — *not* the uuid) | `settings = "…"` on the extension — synthesised into a snapshot rooted at its own subtree, so capture, restore, drift and per-section reconcile are the machinery that already existed |
| **policy — always set** | a value the fleet or the machine insists on (global shortcuts, 1Password) | a `setkey` step |
| **policy — always absent** | a key that must not be set | the absence primitive, not a captured value |
| **machine-specific live state** | the residue: genuinely this-box-only settings | a narrowly-rooted `[[machine.dconf]]` |

Three consequences follow, and they are the reason for the split:

- **Settings inherit the scope of the thing that owns them.** An extension
  declared in a bundle carries its settings at fleet scope; one declared on a
  machine carries them per machine. No new scope rule — the existing one, applied
  to a smaller unit.
- **Enabled is a field on the declaration**, not a separate captured fact. A bare
  uuid means installed *and* enabled; `{ uuid = "…", enabled = false }` means
  installed and switched off. temper asserts its own declarations with
  `gnome-extensions enable/disable` — a **union**, never a rewrite of
  `enabled-extensions`, which would drop the image-baked extensions temper does
  not declare.

  A `/org/gnome/shell/` snapshot carries that key too, so `restore-dconf`
  rewrites what the declaration asserts. **The declaration wins**: restore
  re-asserts the declared uuids' state once the load is done, so the result does
  not depend on whether you ran `install` or `restore-dconf` last. Only declared
  uuids — whatever the snapshot restored for the rest stands. Previously these were two unlinked facts, so a uuid enabled in a
  snapshot but declared nowhere got switched on by `restore` and never installed
  by `install`; GNOME fails soft, so nothing said so.
- **`strip` keeps a narrower job.** Its ownership half is **derived** for the
  keys a `setkey` actually declares: temper excludes those from capture and from
  both sides of the drift comparison, and reports how many it left out. What
  remains for `strip` is a noise filter (`monitors/`, `last-selected`) — and one
  thing the derivation deliberately cannot do.

  A `strip` entry naming a **subtree** also hides the unowned siblings of the
  declared keys, and the derivation will not, because nothing declares them.
  Removing such an entry surfaces them as `dconf-extra`, which is honest — an
  unowned key does not survive a rebuild — but it is a decision about what you
  want to own, not a cleanup. Ownership is matched **exactly** — a `setkey` on
  `a/b` does not take `a/bc` with it — because ownership is not a pattern, and
  that exactness is precisely why the subtree case remains `strip`'s.

  An **`append`** step is the exception, and for the same reason: it declares a
  *member* of a list, not the list. Its drift is already subset-shaped, and the
  other members are the user's — the snapshot is the only thing recording them.
  So the key stays captured, and one member's owner does not become the key's.

**Two snapshots must not cover one key, and temper enforces that.** An
extension's `settings` subtree sits *inside* `/org/gnome/shell/extensions/`, so a
`[[machine.dconf]]` rooted at `/org/gnome/shell/` covers it too. The **more specific** snapshot wins: its
subtree is excluded from the shallower one's capture and from both sides of the
drift comparison, exactly as a `setkey`-owned key is.

Deriving it matters because the obvious workaround does not exist. A machine
block cannot simply be re-rooted away from the extensions: the root-level keys it
is there to capture — `favorite-apps`, `app-picker-layout` — live at
`/org/gnome/shell/` itself, and no path takes those without taking
`extensions/` too. The alternative was a hand-maintained `strip` entry per split
extension, which is the ownership list the split exists to delete.

The two kinds of ownership match differently, and both are deliberate: a
`setkey` owns **one key**, exactly (`a/b` does not take `a/bc`), while a deeper
snapshot owns a **subtree**, by prefix.

The derivation **fails closed**. If the folder cannot be resolved — one bundle
with a typo — `setkey_owned` and the snapshot list return an error rather than
"nothing is owned" and "no extension snapshots". Answering with silence there
would silently restore the exact second-owner condition the mechanism exists to
prevent, and write it into the spec.

An extension owns **only its own subtree**. Anything it touches outside that is
shared keyspace — two extensions can both want
`/org/gnome/desktop/interface/gtk-theme` — so an implicit ownership claim there
would be exactly wrong. Out-of-tree keys are declared explicitly as policy:
always-set, or always-absent.

This also bounds the blast radius. "The live dump came back empty, so drop every
captured key" needs a *whole-tree* dump to be dangerous; a per-extension capture
is bounded by an extension you declared and could observe.

## Two scopes

Configuration lives at two scopes, and the distinction is load-bearing. See
"Scope decides the verb set" above for what each scope *permits*; this section is
about how drift is *computed* at each.

### Machine scope — aggregate / snapshot

Things that must be computed *whole* to be correct, or that represent a
machine-wide state:

- **The effective package set** (brew / flatpak / mas / gext / rpm-ostree / dnf /
  apt / pacman).
  Package drift is a dependency-closure computation, not a set subtraction (see
  below), so it can only be evaluated against the *complete* declared set for a
  machine. The declared set = union of composed apps' packages **+ a per-machine
  loose list + minus an ignore/baseline list** (see "Machine model").
- **Whole-desktop dconf** — the entire GNOME shell / Ptyxis state. Captured
  through a configurable **strip-keys** filter (bookkeeping + per-monitor panel
  keys that would corrupt a capture→restore round-trip). The filter is a manifest
  field, not tool-baked knowledge, and it is applied to **both** sides of a drift
  comparison so a stripped key never reads as drift.

Drift at machine scope is a set/snapshot operation. For dconf it is key-level,
grouped by the sections the dump itself defines — which is why a snapshot rooted
at a narrow subtree (`/org/gnome/shell/extensions/`) yields one reconcile prompt
per extension without the engine learning what an extension is. The grain is the
data's, not the tool's; the manifest chooses it by choosing `path`.

### App scope — the composable library

The per-app recipes: a config file to deploy, a key to set, a one-time setup
script to run. The open, composable library. Each machine picks which
app-bundles it wants. Drift at app scope is per-file / per-key / per-assertion.

---

## The taxonomy: four layers, two are code

1. **Primitives — closed set, tool code (Rust).** The atomic operations:
   `copy`, `block`, `setkey`, `profile`, `sysfile`, `exec`. Adding one is a big
   deal (new release, new drift/undo logic).
2. **Providers — open set, tool code, behind an interface.** The converge
   providers: `brew`/`cask`/`brew-tap`/`brew-trust`, `flatpak`, `mas`, `vscode`,
   `gnome-extensions`, `rpm-ostree`, and the settings stores. Adding one is
   neither a big deal nor free — it is **routine**, because it answers the
   eleven-column interface above rather than inventing its own verb set. This
   Filing this tier under (1) is what let each provider decide its own verbs,
   and get it wrong in its own way (Principle #1).
3. **App-bundles — open set, user config (no code).** A named, ordered list of
   primitive steps, each OS/role-gated. Where ghostty and 1Password live. "The
   next ghostty clone" is a new *config file you write*, never a tool release.
4. **Machine registration (`temper.toml`).** Which machines exist (name + OS +
   role) and which bundles + loose packages + ignores each one composes.

### The primitives (closed set) and the providers (open, behind the interface)

Both are listed together below because they are both tool code. The rows for
`brew`, `flatpak`, `mas`, `gnome-extensions`, `rpm-ostree` and `dnf` / `apt` /
`pacman` are **tier 2 — providers**, not primitives: they are the implementations
the eleven-column interface exists to standardise, and a future `npm` joins that
list without touching tier 1.

| Primitive | Scope | What it does |
|---|---|---|
| `copy` | app | deploy one file → one target; a directory source is an error, so N files are N steps. Modes: `verbatim`, `template` (variable + apply-time-probe substitution), `seed` (create-once, then hands-off, excluded from drift). Fields: `to`, `mode` (file perms), `template`. |
| `block` | app | ensure a marker-delimited block / line is present in a user-owned file, idempotently (the grove-`setup` pattern: SSH `Include`, zshrc `source` line). |
| `setkey` | both | set one or more keys in a structured store, preserving siblings. **Backends:** `dconf`, macOS `defaults`, `ini`/`.desktop`, `json`, `toml`. Supports **list-append** (json/toml/dconf array-union, e.g. dconf `custom-keybindings`) and opt-in apply-time value templating (`template = true`, all backends). The `json` backend is **JSONC/comment-preserving** (reads `//` + trailing commas, writes without reformatting). Generalizes the old standalone `dconf`. |
| `brew` | machine | converge the aggregate Brewfile (`brew bundle`); internalizes tap-trust (and drift-checks it both ways vs `brew trust --json`); knows the `vscode` sub-type |
| `flatpak` | machine | converge the flatpak set (with ignore-list); `flatpak override` env/perms is a `setkey`-style op on the override store |
| `mas` | machine | converge Mac App Store apps in a separate, **forgiving** `mas install` loop — skips apps already installed (per `mas list`), mutes Spotlight-reindex noise (`MAS_NO_AUTO_INDEX`), and a MAS failure is warned + skipped, never fatal (see below) |
| `gext` | machine | converge GNOME extensions (install from EGO + `gext update`); distinct from *enabling* them (a dconf key) |
| `rpm-ostree` | machine | layer an rpm that can't be image-baked (proton-vpn); emits a **reboot-required** signal temper reports but never automates |
| `dnf` / `apt` / `pacman` | machine | install packages with the host's own manager, one batched call each; extras counted from a per-machine baseline; a removal takes the dependencies only it needed, and a package something still needs is kept, as a dependency |
| `profile` | app/machine | install a macOS `.mobileconfig` — **weaker contract** on the *apply* side only (a GUI `open` the user approves; not undoable). Drift is real: the file's `PayloadIdentifier` is matched against `system_profiler`'s installed profiles (user **and** device scope, no root, no MDM), giving `missing` / `drifted` (installed but the source moved, per a content stamp) / `in sync`. A **signed** profile is CMS-wrapped, so its identifier can't be read → `unavailable` |
| `sysfile` | app | write one **root-owned** system file (`/etc/…`) with mode/owner/group, escalating internally (`sudo install`) for just that write. Drift compares content + mode + owner; not journaled (system-side) |
| `exec` | app | run a user-supplied script — the escape hatch (see "exec's contract") |

Every primitive is **planned and drift-checked**. The **file-writing** ones
(`copy`, `block`, `setkey` json/toml/ini) are **journaled** for `undo` (the
`plan.rs`/`apply.rs` shape from `dotsync`, the journal from `amdl`), and so is
**`setkey(dconf)`** — dconf values round-trip cleanly, so undo snapshots the
prior value and restores it (or resets a previously-unset key). The same holds a
subtree at a time for **`restore-dconf`**: undo stores the unfiltered prior dump, then
reverts by `dconf reset -f` **then** reload — a bare reload merges, and would
leave behind every key the restore introduced. Its guard is the strip-filtered
dump, since a raw-dump guard would go stale within minutes of desktop churn and
silently disqualify every undo. **`setkey
(defaults)`**, `sysfile`, and `exec` stay **not journaled**: `defaults read`
loses the value's type (an undo couldn't rewrite it faithfully), and `sysfile`/
`exec` mutate root-owned/arbitrary state — so `undo` can't revert them. All the
system-side backends degrade to `unavailable` in drift when their tool is absent
rather than aborting.

### Dynamic (apply-time) values

`template` (`copy`) and `setkey` (opt-in `template = true`) values may be
**resolved from live state at apply time**, not just from declared vars:
`{{ which "ghostty" }}` (absolute path — GNOME's PATH excludes the brew prefix,
so keybinding commands must be resolved on the box), plus `{{ env "…" }}`,
`{{ var "…" }}`, and `{{ brew_prefix }}`. `setkey` is literal by default (static
drift = trivial equality); `template = true` opts a value in and renders its
string leaves on every backend. Drift on a dynamic value compares
**semantically** (does the current value equal the re-resolved probe?), never
byte-for-byte — a byte compare would report permanent false drift.

### Composition modes live in providers, not the schema

There is **no generic `merge` mode**. dconf, ghostty, and Brewfile each need a
different algorithm, so a universal "merge" would be a lie. `copy` is
`verbatim`/`template`/`seed`; structured key-*setting* (preserve siblings) is
`setkey`, parameterized by backend; whole-file/whole-subtree *merges* (dconf
snapshot load order, the extensions-sync union-add) are **provider-internal**.

---

## Package managers = converge + probe

Every package manager is two operations:

- **converge** — aggregate install + whole-set drift: `brew bundle`,
  `flatpak install`-set, `mas install`-set, `gext install`-set, `rpm-ostree`.
- **probe** — "is *this one* present?": `brew list` / `flatpak info` /
  `mas list` / `gext` / `rpm -q` / `command -v` / path-exists.

### Compile-time compose, run-time aggregate (the brew rule)

App-bundles declare packages as **pure data** tokens. `temper` collects the
**union** of a machine's composed apps' packages **+ its loose list, minus its
ignore list**, synthesizes **one** effective Brewfile per manager, and makes
**one** converge call. Composition happens on paper; each manager runs once.

This is required for *correctness*, not speed: `brew bundle cleanup` is
dependency-aware — a formula kept only as another package's transitive dependency
is **not** listed as an extra. Split brew per-app and cleanup can't distinguish a
real orphan from a shared dependency; drift gets **wrong**. (RIS documents this
in `brew_cleanup_extras`: "*a kept entry's deps are NOT listed — which is why
this can't be replaced by naive set subtraction*.")

**MAS.** `mas` is converged **separately** from the aggregate `brew bundle`, in
its own `mas install` loop, because it is the flakiest provider (no App Store
sign-in, an app not tied to the Apple ID). No provider's failure aborts a
converge; what is particular to MAS is that a failure here is an ordinary
*condition* rather than an error — warned to stderr and skipped, with nothing
for the summary to add (Principle #6). Sign in to the App Store first for the
installs to succeed.

### The gate: presence probes config

> **Status: BUILT.** `when`/`needs` presence gating is implemented (`probe.rs`);
> steps also still gate on `os`/`role`.

Config runs in a second phase; each app's steps are **gated on a presence
probe** — "is this actually here? → run my config." The gate checks *reality,
not intent*: on Linux, **Ghostty is baked into the image and in no Brewfile**, so
a gate of `when = { binary = "ghostty" }` fires correctly however it was
installed. Probe vocabulary (declarative, exactly one per probe): `binary` /
`brew` / `cask` / `flatpak` / `mas` / `gext` / `rpm` / `path` / `exec`. `when`
skips the step when the probe fails; `needs` errors (a hard requirement).

**Skips are loud** (Principle #6): install/update print
`⚠ ghostty  copy  ~/.config/ghostty/config — skipped: binary \`ghostty\` absent`
as the phase reaches the step, and `drift` reports the gated-out step status-only
(never as red drift). (The implicit "my declared package is installed" default is
not inferred — declare the probe explicitly.)

### The cask-artifact exception (a named Principle-#2 violation)

App-scope config sometimes patches `.desktop` files that brew records as **cask
artifacts** (1Password, VS Code). The *next* machine-scope `brew bundle` then
refuses to upgrade the modified artifact, so it must be reset to pristine first,
then re-patched. This is a genuine app→machine effect-dependency that no clean
two-phase model absorbs. temper handles it explicitly: a cask can be **annotated
"config patches my artifacts → reset-before-converge,"** and the brew provider
honors it. Documented as an exception rather than pretended away.

---

## Drift is a subsystem, not a diff

Drift is more than "package-set + file-byte + key." It also evaluates
declarative **assertions** and **exec drift-hooks**, and reports **status-only**
items:

- **`assert`** — checks that aren't a converge action: `absent` (must-not-exist —
  `~/.zshrc.local`, retired PWAs), `mode` (root:root 0755 on
  `/etc/1password/…`), `contains-line` (`~/.zshrc` sources `.image`),
  `not-member` (user not in `onepassword` group), `executable-resolves` (a
  keybinding command is on PATH), `json-semantic` (order-independent
  missing-vs-extra — the brave policy), `shell` (default login shell).
- **exec drift-hook** — an `exec` step may supply a companion **check** script
  that reports in/out-of-sync (exit code + message). Without it, anything pushed
  to `exec` loses drift coverage.
- **status-only** — items temper drift-*reports* but has no verb to repair (image
  origin, the image-baked brave policy). Read-only.

This is where a third of `just drift`'s real value lived; the model now has a
home for it.

---

## Lifecycle

Steps declare which flows they participate in; the default derives from the
primitive, so the modifier is written only for exceptions.

| Value | Runs during | Notes |
|---|---|---|
| `always` | install + update | default for `copy`/`template`/`setkey`; re-applied and drift-tracked |
| `install` | install only | default for `seed`, `profile`, one-time `exec`; update skips (reloading whole-desktop dconf clobbers live tweaks, and re-opening System Settings for a declined `profile` would nag every run) |
| `ensure` | install + update, **install-if-missing only** | the corrected "update installs a little": backfill `grove`/`amdl`/`pwtune` and the zsh tool set if absent, without upgrade-churn |
| `manual` | never automated | only when explicitly invoked (`restore-dconf`, `speaker-eq`) |

Enforcement steps that today re-run every `update` (git identity via
`git config`, default shell via `chsh`) are `exec` with `run = always` + a drift
hook, so `update` keeps re-asserting them.

The automated flows:

- **`temper install [machine]`** — full converge: add missing packages, apply
  everything, run one-time setup + profiles + dconf reload.
- **`temper settle`** — the `install` flow, preceded by one question per extra
  (keep it in this machine's spec, remove it, or later) and followed by a prune
  of what was not agreed. Same lifecycle as `install`.
- **`temper update`** — upgrade packages + re-apply `always` + honor `ensure`
  (install-if-missing for the allowlist). Does **not** add newly-declared apps
  wholesale — adding an app is an `install`. *(Corrected from the first draft's
  "update never installs," which the repo disproved.)*

---

## exec's contract

`exec` is the pressure valve, but its execution *context* is now defined, not
assumed:

- **Privilege** — a step may declare it needs `sudo` (the `/etc/1password/…`
  edits, `rpm-ostree`). `plan` shows it; `undo`/journal semantics for privileged
  system mutations are best-effort and labeled as such.
- **One password per run** — root is needed in several unrelated places (a
  pkg-based cask's installer, a `sysfile` write, `rpm-ostree`), each of which
  would otherwise prompt on its own schedule, minutes apart, because sudo's
  timestamp expires during the downloads between them. A mutating run therefore
  determines up front whether it needs root at all (`providers::casks_needing_root`
  — a batched cask-artifact query over just the packages this run would touch),
  asks **once** with a reason if so, and keeps the timestamp warm for the duration
  (`sudo::keep_alive`, a `sudo -n -v` refresh that can never itself prompt).
  Nothing needed → no prompt; `--dry-run` and every read-only verb never ask.
- **Secrets / env** — a step may declare env vars / a `secrets/` source to pass
  through (the `ACOUSTID_KEY` amdl case). The private folder makes a `secrets/`
  dir viable; this is the mechanism that consumes it.
- **Drift hook** — the optional companion check script above.

---

## Engine operations

**The verb reference is generated from the CLI itself** — `temper --help`, or the
COMMAND REFERENCE that opens `temper --llm`, which renders long help for every
subcommand. It is written once, in the code, so it cannot drift from what the
binary does; a second prose copy here could, and did. `WORKFLOWS.md` covers when
to reach for each verb, and `SPEC.md` the fields they read.

One rule is the engine's rather than any single verb's, so it lives here: **a
converge is host-guarded.** `install` refuses to run when the named machine's
`os` differs from the host's — reading a Mac's block on a Linux box and applying
it would deploy the wrong half of every per-OS step. `drift` and `--dry-run` are
not guarded, because inspecting another machine's spec from this one is exactly
how you check it before you travel.

## Folder layout — building your own spec folder

temper *requires* only `temper.toml` at the root; everything else is convention.
The recommended shape (app-first recipes, real files under `assets/`):

```
<your-folder>/           a git repo, a synced cloud folder, or a USB copy
  temper.toml            machines (name/os/role) + apps + loose pkgs + [vars] + [ignore] + [brew] 
  apps/                  one file per app — the composable, code-free recipes
    shell.toml           copy/block/setkey/exec steps, os/role/when-gated
    ghostty.toml
    1password.toml       e.g. setkey keybinding + exec(sudo) NMH setup + a sysfile /etc write
  assets/                the real files the recipes deploy
    starship.toml  ghostty.config  gnome/shell.<machine>.dconf  …
  brewfiles/             optional per-machine Brewfiles (a machine's `brewfile = "brewfiles/<name>"`)
    <machine>
  secrets/               git-ignored; consumed by exec/setkey steps that declare them
```

Get the folder onto a box however you like, then let temper find it (§discovery:
put it anywhere the scan reaches, like `~/Developer/<name>`, or run
`temper setup <dir>`). See `SPEC.md` for the schema of each file, `WORKFLOWS.md`
for the day-to-day loops, and `PRINCIPLES.md` for the guardrails.
