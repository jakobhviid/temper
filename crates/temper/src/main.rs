//! temper — converge a machine to a declared spec kept in a folder of
//! human-readable files.
//!
//! This is the thin CLI layer; all logic lives in `temper-core`. Each command
//! resolves the temper-home folder + this machine's identity, calls into core,
//! and renders the result as a human summary or (`--json`) a machine-readable
//! document.
//!
//! Status: all verbs are live. Read-only paths (drift, dry-run, package probe)
//! are verified against a real machine, and many write paths are now verified
//! live on a Bazzite host (brew-bundle converge, dconf snapshot/restore, dconf
//! setkey journaling+undo, sysfile drift). `defaults`/mas and full flatpak
//! converge await a Mac / a fuller run.

use std::collections::BTreeMap;
use std::io;
use std::io::IsTerminal;
use std::process::ExitCode;

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;

use temper_core::{
    dconf, discovery, git, journal, machine, manifest, packages, plan, providers, reconcile,
    settings, settle, syspkg, ui,
};

const REPO_URL: &str = "https://github.com/jakobhviid/temper";

#[derive(Parser)]
#[command(
    name = "temper",
    version,
    about = "Converge a machine to a declared spec kept in a folder of human-readable files.",
    disable_help_subcommand = true
)]
struct Cli {
    /// Emit machine-readable JSON instead of human output.
    #[arg(long, global = true)]
    json: bool,

    /// Print the full LLM-readable guide (every command + the design) and exit.
    #[arg(long, global = true)]
    llm: bool,

    /// Show the underlying tools' full output (brew/flatpak/mas/gext/rpm-ostree/dnf/apt/pacman)
    /// and stream `exec` scripts live. Runs are quiet by default — only real
    /// installs, changes, warnings, and errors are shown; an idempotent `exec`'s
    /// chatter is captured and surfaced only if the script fails, and every
    /// package converge/upgrade shows a spinner naming what it is working on
    /// right now instead of the package manager's own output (replayed in full if
    /// it fails). A tool's own "already up to date" verdict is never temper's, so
    /// it is not shown.
    #[arg(short = 'v', long, global = true)]
    verbose: bool,

    /// Force a `git pull` of the home before this run, even if `[git].auto_pull`
    /// is off (uses `--rebase` when `[git].auto_rebase`). Applies to any verb.
    #[arg(long, global = true, conflicts_with = "no_pull")]
    pull: bool,

    /// Skip the pre-run `git pull` for this run, even if `[git].auto_pull` is on
    /// (e.g. you're offline). Applies to any verb.
    #[arg(long, global = true)]
    no_pull: bool,

    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Converge a machine to its spec (add packages + apply all config).
    ///
    /// Full converge: add missing packages, apply everything, run one-time
    /// setup. Defaults to this machine (resolved by hostname).
    Install {
        /// Machine name (default: resolved from hostname). Passing a name that
        /// isn't this host is allowed, but a live install asks to confirm first
        /// (temper converges the LOCAL machine).
        machine: Option<String>,
        /// Show what would change without touching anything.
        #[arg(long)]
        dry_run: bool,
        /// Converge only packages (add missing; never remove), skipping the
        /// config-step phase — the additive, no-churn "install-missing" flow.
        #[arg(long)]
        packages_only: bool,
        /// Skip the confirmation when the named machine isn't this host.
        #[arg(long)]
        yes: bool,
    },
    /// Upgrade packages + re-apply `always` config (adds no new apps).
    ///
    /// Re-apply the `always` config steps and upgrade declared packages
    /// (`brew upgrade` + `flatpak update`). Does not add newly-declared apps.
    /// Never upgrades through rpm-ostree, dnf, apt or pacman: the OS owns
    /// those versions.
    #[command(alias = "upgrade")]
    Update,
    /// Show what's out of sync (read-only), with the commands to fix it.
    ///
    /// Read-only: package set, managed files, keys, and assertions. Ends with a
    /// "Next steps" summary — the exact command for each way out of the drift.
    Drift {
        /// Machine name (default: resolved from hostname).
        machine: Option<String>,
    },
    /// Remove installed-but-undeclared packages + untrust undeclared taps.
    ///
    /// Dependency-aware (a kept package's transitive deps are not flagged) and
    /// honors `[ignore]` and `[machine.ignore]`. Also `brew untrust`s any tap
    /// trusted on the machine but not in `[brew].trust` — the machine→spec
    /// mirror of `reconcile` absorbing a trusted tap. Confirms first.
    ///
    /// An extra is a package someone asked for — a formula Homebrew installed
    /// on request, or a dnf, apt or pacman package installed by name since the
    /// machine's baseline. It is removed with the dependencies only it needed,
    /// or — if something installed still needs it — kept and marked as a
    /// dependency. Unneeded packages that are not from this prune are counted,
    /// never removed. Everything is in the preview before you confirm.
    ///
    /// The confirm takes `c` to choose per item — each package, tap, extension,
    /// remote and file, as `reconcile` asks — and `--later` makes the same choice
    /// without asking. The answers are the confirm: prune asks again only for
    /// work they did not cover. What you leave for later stays in place for this
    /// run only: nothing is written to the spec, and the next `prune` offers it
    /// again. To decide each extra for good, run `settle`.
    Prune {
        /// List what would be removed without removing anything.
        #[arg(long)]
        dry_run: bool,
        /// Skip the confirmation prompt (removal is destructive; default asks).
        #[arg(long)]
        yes: bool,
        /// Leave this item in place, this run only. Repeatable. A package by name
        /// (`jq`) or as prune lists it (`brew jq`), a tap, an extension uuid, a
        /// remote or a path. A name that matches nothing is an error.
        #[arg(long, value_name = "NAME", alias = "keep")]
        later: Vec<String>,
    },
    /// Decide each extra, then make the machine match the spec.
    ///
    /// The spec is what this machine has been agreed to hold. For each extra —
    /// installed here, declared nowhere — settle asks one question: keep it (it
    /// is added to this machine's own spec), no (it is removed), or decide later
    /// (left in place this run, asked again next time). Enter answers no. Then it
    /// shows the whole plan, confirms once, and runs it: the spec edits, a
    /// converge exactly as `install` does, and a prune of everything not agreed.
    ///
    /// Declared items are already agreed, so they are installed without asking;
    /// to drop one, use `reconcile`. Files a dropped step left and retired paths
    /// are agreed removals and are listed, not asked about. Desktop keys are not
    /// part of it: `reconcile` absorbs them and `restore-dconf` restores them.
    ///
    /// One run in the journal: `undo` reverts the spec edits and what the
    /// converge installed. Removals cannot be undone, and the plan says so.
    Settle {
        /// Answer "keep it" for this extra without asking. Repeatable; names as
        /// for `prune --later`.
        #[arg(long, value_name = "NAME")]
        add: Vec<String>,
        /// Answer "decide later" for this extra without asking. Repeatable.
        #[arg(long, value_name = "NAME")]
        later: Vec<String>,
        /// Show the questions and the plan without asking or changing anything.
        #[arg(long)]
        dry_run: bool,
        /// Answer "no" for every extra not named by --add or --later, and skip
        /// the confirmation. Under --json, applying needs --yes.
        #[arg(long)]
        yes: bool,
    },
    /// Scaffold THIS machine into the folder, then seed it from live state.
    ///
    /// Adds a `[[machine]]` block (creating `temper.toml` if the folder has
    /// none), wires up `brewfiles/<name>`, and absorbs the machine's current
    /// package + desktop state into it — `reconcile --current-state-wins
    /// --include-trust` under the hood. Previews and confirms once; journaled.
    ///
    /// dnf, apt and pacman are not absorbed: what they already have installed
    /// by name — the base system, on a stock image — is recorded as this
    /// machine's baseline, and only what is installed after it counts as extra.
    ///
    /// This is "put this machine in the folder". To point temper at *which*
    /// folder to use, see `setup`.
    Init {
        /// Machine name. Omit to infer it from this host's hostname.
        name: Option<String>,
        /// "desktop" | "server". Omit to be asked.
        #[arg(long)]
        role: Option<String>,
        /// Skip the confirmations.
        #[arg(long)]
        yes: bool,
    },
    /// Capture the machine's dconf subtree(s) into the folder.
    ///
    /// Each declared `[[machine.dconf]]` is dumped through its `strip` filter to
    /// its file. Spec←machine and wholesale — the mirror of `restore-dconf`, and
    /// the blunt sibling of a per-key `reconcile`. Journaled.
    ///
    /// **dconf only.** Packages and app config are not part of it: those are
    /// `reconcile` and hand-authored recipes respectively.
    ///
    /// Captures only files that belong to this machine. An extension declared in
    /// a bundle carries its settings at group scope, and capturing one box's
    /// desktop into a shared file changes what every machine composing it
    /// converges towards — so those are listed and skipped.
    #[command(name = "snapshot-dconf", aliases = ["snapshot-gnome", "snapshot"])]
    Snapshot {
        /// Machine name (default: resolved from hostname).
        machine: Option<String>,
        /// Also capture settings files owned by a bundle, not by this machine.
        ///
        /// Authoring a group's settings from one box is a real thing to want —
        /// it is just never what you want by accident, because the values this
        /// machine happens to hold become the group's target.
        #[arg(long)]
        include_shared: bool,
    },
    /// List installed packages not in the spec (advisory, non-mutating).
    ///
    /// Report installed extras so you can add them to a bundle, the machine's
    /// loose list, or `[ignore]` — or run `reconcile` to act on them per-item.
    Adopt,
    /// List every path this spec has retired, and whether it is still present.
    ///
    /// The review sweep for tombstones. A `retire` entry never expires on a date
    /// — behaviour that changed with the wall clock would mean two machines on
    /// one commit doing different things — so it stays until someone decides it
    /// has done its job. This is how you decide: oldest-looking first, with the
    /// ones still doing work marked.
    Retired,
    /// Interactively absorb extras / drop missing entries (spec←machine).
    ///
    /// Reconcile this machine's own declarations with reality: add
    /// installed-but-undeclared extras, drop declared-but-absent entries, or
    /// route an extra to the machine's `[machine.ignore]`. Edits only what
    /// belongs to this machine — its Brewfile and its `[[machine]]` lists
    /// (packages, extensions, flatpak remotes, rpm-ostree, dnf, apt, pacman) —
    /// never a shared bundle; `--json` previews the plan without prompting.
    Reconcile {
        /// Machine name (default: resolved from hostname).
        machine: Option<String>,
        /// Take the machine's current state for every item, without prompting.
        ///
        /// Adds every extra (taps included), drops every declared-but-absent
        /// entry, and absorbs every changed desktop key. Machine-scope only: a
        /// trusted tap goes into this machine's `brew_trust`, and the fleet
        /// `[brew].trust` is written only with --include-trust. Still previews
        /// and confirms once.
        ///
        /// Converge before you absorb: on a machine that hasn't run `install`
        /// yet, "declared but not installed" and "not wanted" look identical, so
        /// this would strip the spec down to what happens to be present. Check
        /// `temper drift` for missing packages first.
        #[arg(long, alias = "csw")]
        current_state_wins: bool,
        /// Also record taps this machine trusts into `[brew].trust`.
        ///
        /// Fleet-scope — it affects every machine, which is why it is opt-in.
        /// Adds only: a declared tap that isn't trusted here is never removed
        /// (that usually means this machine hasn't converged yet, not that the
        /// fleet is wrong), and is reported instead.
        #[arg(long, requires = "current_state_wins")]
        include_trust: bool,
        /// Skip the final confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Load dconf snapshot(s) back into live dconf (confirm-gated).
    ///
    /// spec→machine, the mirror of `snapshot-dconf`. Clobbers live desktop
    /// tweaks, so it is never part of `update`. Use after a reinstall, or to
    /// reset the desktop to the captured state.
    ///
    /// **dconf only.** It restores nothing else — packages come back with
    /// `install`.
    #[command(name = "restore-dconf", aliases = ["restore-gnome", "restore"])]
    Restore {
        /// Machine name (default: resolved from hostname).
        machine: Option<String>,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
        /// Show which snapshots would be loaded without touching dconf.
        #[arg(long)]
        dry_run: bool,
    },
    /// Revert the last mutating run.
    Undo {
        /// Run id to revert (default: the most recent).
        run: Option<String>,
        /// List revertible runs instead of reverting.
        #[arg(long)]
        list: bool,
        /// Show what would be reverted without touching anything.
        #[arg(long)]
        dry_run: bool,
    },
    /// Pick or record which temper-home folder to use.
    ///
    /// Provision this machine's temper-home: pick from discovered libraries (or
    /// paste a path) and save it as the default pointer
    /// (`$XDG_CONFIG_HOME/temper/home`), so temper finds it from anywhere. Omit
    /// the dir to choose interactively; a lone match is taken without asking
    /// when there is no terminal to ask on.
    #[command(alias = "use")]
    Setup {
        /// The temper-home to use. Omit to auto-discover and pick.
        dir: Option<String>,
    },
    /// Commit (and push) spec changes to the git-backed home.
    ///
    /// `git add -A && commit && push` in your temper-home, so the folder doesn't
    /// drift after an `init`/`reconcile`/`snapshot` or a hand edit. The commit
    /// message is generated from what changed unless you pass `-m`. Pulls
    /// `--ff-only` before pushing. A no-op if the home isn't a git repo.
    Save {
        /// Commit message (default: auto-generated from the changed files).
        #[arg(short, long)]
        message: Option<String>,
        /// Commit but don't push.
        #[arg(long)]
        no_push: bool,
    },
    /// Pull the latest spec into the git-backed home (from anywhere).
    ///
    /// `git pull` in your temper-home — the pull-side counterpart to `save`, so
    /// you can grab a fleet change without hunting for where the folder lives or
    /// `cd`-ing into it. `--rebase` (or `[git].auto_rebase`) rebases instead of
    /// fast-forward-only. Reports how many commits landed, or that the spec was
    /// already current. A no-op that just says so if the home isn't a git repo.
    #[command(alias = "pull")]
    Refresh {
        /// Pull with `--rebase` instead of `--ff-only` (overrides `[git].auto_rebase`).
        #[arg(long)]
        rebase: bool,
    },
    /// Show the home's state + settings: path, git, resolved machine, update mode.
    ///
    /// Read-only "where do I stand" overview. Reads the fleet-level `[git]` and
    /// `[update]` settings (change them with `temper configure set`).
    Status,
    /// Get/set the home's scalar settings (`[git]` toggles, `[update].mode`).
    ///
    /// One validated key/value surface for the fleet-wide automation knobs, e.g.
    /// `temper configure set git.auto_push true` or `… set update.mode auto`.
    /// Run `temper configure keys` for the full list. Structured config
    /// (`[brew].trust`, `[ignore]`, `[vars]`, machines) is hand-edited or managed
    /// by `reconcile`/`prune`.
    Configure {
        #[command(subcommand)]
        action: ConfigureAction,
    },
    /// Print a shell completion script.
    Completions {
        /// The shell to generate for.
        shell: Shell,
    },
}

#[derive(Subcommand)]
enum ConfigureAction {
    /// Set a setting's value (writes temper.toml, comment-preserving).
    Set {
        /// The setting key (run `temper configure keys` for the list).
        #[arg(value_parser = setting_keys())]
        key: String,
        /// The value (bools: on/off; update.mode: off|warn|prompt|auto).
        value: String,
    },
    /// Print a setting's current value (bare — composes in scripts).
    Get {
        #[arg(value_parser = setting_keys())]
        key: String,
    },
    /// Reset a setting to its default (drop the override).
    Unset {
        #[arg(value_parser = setting_keys())]
        key: String,
    },
    /// List every setting with its current value.
    List,
    /// List every settable key with a one-line description.
    Keys,
}

/// The settable keys, as a clap value-set — validates the `key` argument AND
/// feeds shell completion (so `temper configure set <TAB>` lists every key).
/// Sourced from `settings::SETTINGS` so there's one source of truth.
fn setting_keys() -> clap::builder::PossibleValuesParser {
    clap::builder::PossibleValuesParser::new(settings::keys())
}

fn main() -> ExitCode {
    // `--llm` and `--man` are documentation flags like `--help`: they work from
    // anywhere and need no subcommand, so intercept them before clap enforces
    // one. `--man` is a flag (not a subcommand) so it never leaks into the shell
    // completion list, which hidden subcommands do.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--llm") {
        print!("{}", llm_guide());
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--man") {
        if clap_mangen::Man::new(Cli::command())
            .render(&mut io::stdout())
            .is_err()
        {
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    let cli = Cli::parse();
    let _ = JSON.set(cli.json);
    if let Err(e) = run(cli) {
        // A folder written by a NEWER temper gets a tailored path (and, per
        // `[update].mode`, an offer to self-update) instead of the raw parser
        // error. `handle_skew` may not return — on a taken update it re-execs.
        if let Some(nv) = e.downcast_ref::<manifest::NewerVersion>() {
            handle_skew(&nv.required, nv.mode, true, Some(&nv.parse_error));
            return ExitCode::FAILURE;
        }
        eprintln!("error: {e:#}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// The global `--json` flag, stashed for `handle_skew` (which fires from deep in
/// a command, or from `main`'s error path, and must stay silent/non-interactive
/// under `--json`). Set once at startup.
static JSON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// The per-run pull override from the global `--pull`/`--no-pull` flags:
/// `Some(true)` = force, `Some(false)` = skip, `None` = follow `[git].auto_pull`.
/// Set once in `run` (a CLI parses args once at startup) and read by
/// `find_home_pulling`, so the flags reach the pull without threading an extra
/// parameter through every verb.
static PULL_OVERRIDE: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();

fn run(cli: Cli) -> Result<()> {
    let json = cli.json;
    let verbose = cli.verbose;
    // Before any output: the core's live renderers (progress regions, per-item
    // lines) must know to stay off stdout so `--json` is one document.
    ui::set_json(json);
    // Before any verb runs: root reached through sudo changes root's account, not
    // the user's — explained, and run only when the user agrees.
    if !matches!(cli.cmd, None | Some(Cmd::Completions { .. })) {
        if let Some(user) = temper_core::sudo::elevated_from() {
            sudo_guard(&user, json)?;
        }
    }
    let _ = PULL_OVERRIDE.set(match (cli.pull, cli.no_pull) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    });
    match cli.cmd {
        None => {
            Cli::command().print_help()?;
            println!();
        }
        Some(Cmd::Completions { shell }) => {
            let mut cmd = Cli::command();
            clap_complete::generate(shell, &mut cmd, "temper", &mut io::stdout());
        }
        Some(Cmd::Install {
            machine,
            dry_run,
            packages_only,
            yes,
        }) => cmd_install(machine, dry_run, packages_only, yes, json, verbose)?,
        Some(Cmd::Update) => cmd_update(json, verbose)?,
        Some(Cmd::Drift { machine }) => cmd_drift(machine, json)?,
        Some(Cmd::Undo { run, list, dry_run }) => cmd_undo(run, list, dry_run, json)?,
        Some(Cmd::Prune { dry_run, yes, later }) => cmd_prune(dry_run, yes, &later, json)?,
        Some(Cmd::Settle {
            add,
            later,
            dry_run,
            yes,
        }) => cmd_settle(dry_run, yes, &add, &later, json, verbose)?,
        Some(Cmd::Init { name, role, yes }) => cmd_init(name, role, yes, json)?,
        Some(Cmd::Snapshot { machine, include_shared }) => cmd_snapshot(machine, include_shared, json)?,
        Some(Cmd::Adopt) => cmd_adopt(json)?,
        Some(Cmd::Retired) => cmd_retired(json)?,
        Some(Cmd::Reconcile {
            machine,
            current_state_wins,
            include_trust,
            yes,
        }) => cmd_reconcile(machine, current_state_wins, include_trust, yes, json, None)?,
        Some(Cmd::Restore {
            machine,
            yes,
            dry_run,
        }) => cmd_restore(machine, yes, dry_run, json)?,
        Some(Cmd::Save { message, no_push }) => cmd_save(message, no_push, json)?,
        Some(Cmd::Refresh { rebase }) => cmd_refresh(rebase, json)?,
        Some(Cmd::Status) => cmd_status(json)?,
        Some(Cmd::Configure { action }) => cmd_configure(action, json)?,
        Some(Cmd::Setup { dir }) => cmd_setup(dir, json)?,
    }
    Ok(())
}

/// Save a temper-home as the default (a saved pointer discovery reads).
/// Find the temper-home, pulling first when `[git].auto_pull` is on (so a run
/// works on the latest spec) — `--rebase` if `auto_rebase`, else `--ff-only`. A
/// pull failure only warns.
fn find_home_pulling() -> Result<std::path::PathBuf> {
    let home = discovery::find_home()?;
    // `--pull` forces a pull (honoring auto_rebase) even when auto_pull is off;
    // `--no-pull` skips it even when on; otherwise follow `[git]`.
    let mode = match PULL_OVERRIDE.get().copied().flatten() {
        Some(false) => manifest::PullMode::Off,
        Some(true) if manifest::peek_auto_rebase(&home) => manifest::PullMode::Rebase,
        Some(true) => manifest::PullMode::FastForward,
        None => manifest::peek_pull_mode(&home),
    };
    if mode != manifest::PullMode::Off {
        // A pull reaches the network, so it can take seconds — long enough that
        // silence reads as a hang at the very start of a run. The region names what
        // it is doing and is erased the moment it's done.
        //
        // It must also be strictly scoped: a version skew handled just below may
        // `exec` a freshly upgraded temper, and an exec never runs a destructor —
        // an open progress region would leave the terminal with its cursor hidden.
        let quiet = ui::json_mode();
        let pb = (!quiet).then(|| ui::spinner(&format!("pulling {}", home.display())));
        let outcome = git::pull(&home, mode == manifest::PullMode::Rebase);
        if let Some(pb) = pb {
            pb.finish_and_clear();
        }
        match outcome {
            // Silence when nothing landed: the spec was already current, and the
            // run is about the machine, not about git.
            git::Pull::UpToDate | git::Pull::NotRepo => {}
            git::Pull::Updated(n) if !quiet => {
                let s = if n == 1 { "commit" } else { "commits" };
                println!("  {} spec updated ({n} {s})", ui::green(ui::g_ok()));
            }
            git::Pull::Updated(_) => {}
            git::Pull::Warn(w) => eprintln!(
                "{} couldn't pull — working on a possibly-stale spec: {w}",
                ui::yellow(ui::g_warn())
            ),
        }
    }
    Ok(home)
}

/// Load the fleet manifest, layering the newer-temper check over the core parse.
/// A parse *failure* caused by a version skew surfaces as `manifest::NewerVersion`
/// (handled in `main`); a *successful* parse of a folder that a newer temper
/// nonetheless wrote still gets the `[update]` treatment here — outdated is
/// outdated — but the command carries on afterwards (it parsed, so it works).
fn load_fleet(home: &std::path::Path) -> Result<manifest::TemperToml> {
    let ft = manifest::load_fleet(home)?;
    // The glyph set is a manifest choice with a per-terminal override; set it as
    // soon as the manifest is known, before any renderer draws a marker.
    ui::set_icons(ft.ui.icons.as_deref());
    if let Ok(src) = std::fs::read_to_string(home.join("temper.toml")) {
        if let Some(stamp) = manifest::peek_version_stamp(&src) {
            let mode = manifest::peek_update_mode(&src);
            if mode != manifest::UpdateMode::Off && manifest::version_is_newer(&stamp, manifest::VERSION)
            {
                // Not blocked (it parsed) — offer/auto per mode, then continue.
                handle_skew(&stamp, mode, false, None);
            }
        }
    }
    Ok(ft)
}

/// Explain a "written by a newer temper" skew and act on `[update].mode`. Shared
/// by the blocked path (parse failed — `main`) and the unblocked one (parse ok —
/// `load_fleet`). May not return: on a taken Homebrew upgrade it re-execs the
/// fresh binary. `mode` is never `Off` here (callers gate on it).
fn handle_skew(
    required: &str,
    mode: manifest::UpdateMode,
    blocked: bool,
    parse_error: Option<&str>,
) {
    let running = manifest::VERSION;
    eprintln!(
        "{} this temper-home was written by temper {} — you're running {running}.",
        ui::yellow(ui::g_warn()),
        ui::bold(required)
    );
    if let Some(pe) = parse_error {
        eprintln!("  it uses something this version can't parse:");
        eprintln!("    {}", ui::dim(pe));
    }

    let json = JSON.get().copied().unwrap_or(false);
    let brew = installed_via_brew();
    let already_tried = std::env::var_os("TEMPER_SELF_UPDATED").is_some();
    // Only actually run the upgrade when we can: a Homebrew install, not already
    // retried this run, and not under --json (no interactive/noisy work there).
    let do_update = brew
        && !already_tried
        && !json
        && match mode {
            manifest::UpdateMode::Auto => true,
            manifest::UpdateMode::Prompt => {
                io::stdin().is_terminal()
                    && prompt_yes(&format!(
                        "\nUpdate temper now via Homebrew ({})?",
                        ui::bold("brew upgrade temper")
                    ))
            }
            _ => false, // warn (off never reaches here)
        };

    if do_update {
        match self_update() {
            Ok(()) => reexec_after_update(), // replaces this process on success
            Err(e) => eprintln!("{} self-update failed: {e:#}", ui::yellow(ui::g_warn())),
        }
    }

    // Didn't (or couldn't) update — leave the user a way forward.
    if already_tried {
        eprintln!(
            "\n{} already updated once this run — temper {} may not be on Homebrew yet.",
            ui::cyan(ui::g_info()),
            required
        );
    } else if brew {
        eprintln!(
            "\nUpgrade with: {}",
            ui::bold("brew update && brew upgrade temper -y")
        );
    } else {
        eprintln!("\nUpgrade temper (see {REPO_URL}) to match the folder.");
    }
    if blocked {
        eprintln!("{} this version can't read the folder until then.", ui::dim("·"));
    }
}

/// Whether the running temper is a Homebrew install (macOS **or** Linuxbrew): its
/// symlink-resolved path sits under a `/Cellar/`, and `brew` is on PATH to run
/// the upgrade.
fn installed_via_brew() -> bool {
    let under_cellar = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map(|p| p.to_string_lossy().contains("/Cellar/"))
        .unwrap_or(false);
    under_cellar && brew_on_path()
}

fn brew_on_path() -> bool {
    std::process::Command::new("brew")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// `brew update && brew upgrade temper -y`, inheriting stdio so the user sees
/// Homebrew's progress. `-y` skips Homebrew's newer confirmation prompt.
fn self_update() -> Result<()> {
    use std::process::Command;
    eprintln!("{} brew update …", ui::cyan(ui::g_arrow()));
    if !Command::new("brew").arg("update").status()?.success() {
        anyhow::bail!("`brew update` failed");
    }
    eprintln!("{} brew upgrade temper …", ui::cyan(ui::g_arrow()));
    if !Command::new("brew")
        .args(["upgrade", "temper", "-y"])
        .status()?
        .success()
    {
        anyhow::bail!("`brew upgrade temper` failed");
    }
    Ok(())
}

/// Re-run the original command with the freshly-upgraded binary (found via PATH,
/// since the old Cellar path is gone after the upgrade). A `TEMPER_SELF_UPDATED`
/// sentinel stops a loop if the required version isn't on Homebrew yet. Only
/// returns if it can't exec.
///
/// **Invariant: no live progress region may be open here.** `exec` replaces the
/// process image, so no destructor runs — an unfinished indicatif region would
/// leave the user's terminal with a hidden cursor and no way to know why. Every
/// region in this binary is finished before the call that can reach this point
/// (the pre-run pull clears its own; the phase checklists start later). The
/// self-update itself deliberately keeps the terminal: `brew upgrade temper -y`
/// *is* the operation at that moment, not chatter about someone else's run, and
/// capturing a bottle download would only turn it into dead air.
fn reexec_after_update() {
    eprintln!("{} updated — re-running…\n", ui::green(ui::g_ok()));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let args: Vec<String> = std::env::args().skip(1).collect();
        let err = std::process::Command::new("temper")
            .args(&args)
            .env("TEMPER_SELF_UPDATED", "1")
            .exec();
        eprintln!(
            "{} couldn't re-run automatically ({err}) — re-run your command.",
            ui::yellow(ui::g_warn())
        );
    }
    #[cfg(not(unix))]
    eprintln!("updated — re-run your command.");
}

/// After a spec-writing verb, either auto-commit (per `[git]`) or hint. A no-op
/// on a non-git home. All output goes to stderr so `--json` stdout stays clean.
fn after_repo_change(home: &std::path::Path, gc: &manifest::GitConfig, auto_msg: &str) {
    if !git::is_repo(home) {
        return; // dormant on a non-git folder
    }
    if gc.auto_commit {
        match git::save(home, auto_msg, gc.auto_push, gc.auto_rebase) {
            Ok(r) => {
                if r.committed {
                    eprintln!("{} committed: {}", ui::green(ui::g_ok()), r.message);
                }
                if r.pushed {
                    eprintln!("{} pushed", ui::green(ui::g_ok()));
                }
                if let Some(w) = r.warning {
                    eprintln!("{} {w}", ui::yellow(ui::g_warn()));
                }
            }
            Err(e) => eprintln!("{} auto-commit failed: {e:#}", ui::yellow(ui::g_warn())),
        }
    } else {
        remind_if_dirty(home, gc);
    }
}

/// Nudge to run `temper save` when the git-backed home has uncommitted spec
/// changes. A no-op on a non-git home, when reminders are off, or when
/// auto-commit handles committing instead. Every verb that reads or applies a
/// spec calls this (not just the spec-writing verbs), so any hand-edit sitting
/// uncommitted is surfaced whichever command you happen to run. Goes to stderr
/// so `--json` stdout stays clean.
fn remind_if_dirty(home: &std::path::Path, gc: &manifest::GitConfig) {
    if !git::is_repo(home) || gc.auto_commit || !gc.remind || !git::is_dirty(home) {
        return;
    }
    let name = home
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| home.display().to_string());
    eprintln!(
        "{} {name} has uncommitted spec changes — {} to commit + push (or edit + commit yourself).",
        ui::cyan(ui::g_info()),
        ui::bold("temper save")
    );
}

/// Commit (and push) the home's pending spec changes.
fn cmd_save(message: Option<String>, no_push: bool, json: bool) -> Result<()> {
    let home = discovery::find_home()?;
    if !git::is_repo(&home) {
        if json {
            println!(
                "{}",
                serde_json::json!({ "saved": false, "reason": "not a git repo" })
            );
            return Ok(());
        }
        anyhow::bail!("{} is not a git repo — nothing to save", home.display());
    }
    let msg = message.unwrap_or_else(|| git::message_from_changes(&home));
    let r = git::save(&home, &msg, !no_push, manifest::peek_auto_rebase(&home))?;
    if json {
        println!(
            "{}",
            serde_json::json!({
                "saved": r.committed, "pushed": r.pushed,
                "message": r.message, "warning": r.warning
            })
        );
    } else {
        if r.committed {
            println!("{} committed: {}", ui::green(ui::g_ok()), r.message);
        } else {
            println!("nothing to commit — the folder is clean.");
        }
        if r.pushed {
            println!("{} pushed", ui::green(ui::g_ok()));
        }
        if let Some(w) = r.warning {
            eprintln!("{} {w}", ui::yellow(ui::g_warn()));
        }
    }
    Ok(())
}

/// Pull the latest spec into the home — the pull-side counterpart to `save`, run
/// from anywhere (temper resolves the folder, so you never `cd` to it). Explicit,
/// so it pulls regardless of `[git].auto_pull`; strategy follows `--rebase` /
/// `[git].auto_rebase`. A non-git home just reports that (nothing to pull).
fn cmd_refresh(rebase: bool, json: bool) -> Result<()> {
    let home = discovery::find_home()?;
    if !git::is_repo(&home) {
        if json {
            println!(
                "{}",
                serde_json::json!({ "refreshed": false, "reason": "not a git repo" })
            );
        } else {
            println!(
                "{} is not a git repo — nothing to refresh (syncing a Nextcloud/USB/plain \
                 folder is that tool's job, not temper's).",
                home.display()
            );
        }
        return Ok(());
    }
    let rebase = rebase || manifest::peek_auto_rebase(&home);
    let pb = (!json).then(|| ui::spinner(&format!("pulling {}", home.display())));
    let outcome = git::pull(&home, rebase);
    if let Some(pb) = pb {
        pb.finish_and_clear();
    }
    // `refresh` is the one verb whose deliverable IS the pull, so here "nothing
    // new" is the answer to the question asked — not a stray verdict mid-converge.
    let (ok, pulled, warning) = match outcome {
        git::Pull::UpToDate => (true, Some(0), None),
        git::Pull::Updated(n) => (true, Some(n), None),
        git::Pull::Warn(w) => (false, None, Some(w)),
        git::Pull::NotRepo => (false, None, Some("not a git repo".into())), // unreachable
    };
    if json {
        println!(
            "{}",
            serde_json::json!({
                "refreshed": ok, "commits": pulled,
                "home": home.display().to_string(), "warning": warning
            })
        );
    } else if ok {
        match pulled {
            Some(0) | None => println!(
                "{} {} is already current — nothing new in the spec.",
                ui::green(ui::g_ok()),
                home.display()
            ),
            Some(n) => {
                let s = if n == 1 { "commit" } else { "commits" };
                println!(
                    "{} refreshed {} ({n} {s})",
                    ui::green(ui::g_ok()),
                    home.display()
                );
            }
        }
    } else if let Some(w) = warning {
        eprintln!(
            "{} couldn't refresh {}: {w}",
            ui::yellow(ui::g_warn()),
            home.display()
        );
    }
    Ok(())
}

/// Read-only "where do I stand" overview: home path + git state, the resolved
/// machine, the fleet `[git]` settings, and the `[update]` self-update policy.
fn cmd_status(json: bool) -> Result<()> {
    let home = discovery::find_home()?;
    let is_repo = git::is_repo(&home);
    // load_fleet (wrapper) is skew-aware; a version skew surfaces here too.
    let ft = load_fleet(&home)?;
    let machine = machine::resolve(&ft, None).ok();
    // `configure`-managed fleet settings, as a key→value map.
    let sets: std::collections::BTreeMap<&str, String> = settings::list(&home).into_iter().collect();
    let brew = installed_via_brew();
    // A `[machine.git]` override means the fleet `[git]` shown here isn't the
    // whole story for this machine — say so rather than mislead.
    let machine_git_override = machine.as_ref().map(|m| m.git.is_some()).unwrap_or(false);

    if json {
        println!(
            "{}",
            serde_json::json!({
                "home": home.display().to_string(),
                "git_repo": is_repo,
                "git_status": is_repo.then(|| git::status_line(&home)),
                "machine": machine.as_ref().map(|m| serde_json::json!({
                    "name": m.name, "os": m.os, "role": m.role
                })),
                "settings": sets,
                "machine_git_override": machine_git_override,
                "homebrew": brew,
            })
        );
        return Ok(());
    }

    let git_state = if is_repo {
        git::status_line(&home)
    } else {
        ui::dim("not a git repo — git automation dormant").to_string()
    };
    println!("{:<9}{}  {}", ui::bold("home:"), home.display(), ui::dim(&format!("({git_state})")));
    match &machine {
        Some(m) => {
            let role = m.role.as_deref().map(|r| format!(", {r}")).unwrap_or_default();
            println!("{:<9}{}  {}", ui::bold("machine:"), m.name, ui::dim(&format!("({}{role})", m.os)));
        }
        None => println!("{:<9}{}", ui::bold("machine:"), ui::dim("unresolved (name it, or check [[machine]])")),
    }
    let g = |k: &str| sets.get(k).map(String::as_str).unwrap_or("?");
    let override_note = if machine_git_override {
        ui::dim("  (this machine overrides [git] via [machine.git])").to_string()
    } else {
        String::new()
    };
    println!(
        "{:<9}remind={} auto_commit={} auto_push={} auto_pull={} auto_rebase={}{}",
        ui::bold("git:"),
        g("git.remind"),
        g("git.auto_commit"),
        g("git.auto_push"),
        g("git.auto_pull"),
        g("git.auto_rebase"),
        override_note,
    );
    println!(
        "{:<9}mode={}  {}",
        ui::bold("update:"),
        g("update.mode"),
        ui::dim(&format!("(Homebrew install: {})", if brew { "yes" } else { "no" }))
    );
    println!("{}", ui::dim("change settings with: temper configure set <key> <value>  ·  keys: temper configure keys"));
    Ok(())
}

/// Get/set/unset/list the home's scalar settings (`[git]` toggles, `[update].mode`).
fn cmd_configure(action: ConfigureAction, json: bool) -> Result<()> {
    let home = discovery::find_home()?;
    // `set` and `unset` write temper.toml, so they owe the git hook every other
    // folder-writing verb fires. `get`/`list`/`keys` read only.
    let mut wrote: Option<String> = None;
    match action {
        ConfigureAction::Set { key, value } => {
            let display = settings::set(&home, &key, &value)?;
            wrote = Some(format!("configure: set {key}"));
            if json {
                println!("{}", serde_json::json!({ "key": key, "value": display }));
            } else {
                println!("{} {} = {}", ui::green(ui::g_ok()), key, ui::bold(&display));
            }
        }
        ConfigureAction::Get { key } => {
            let v = settings::get(&home, &key)?;
            if json {
                println!("{}", serde_json::json!({ "key": key, "value": v }));
            } else {
                println!("{v}"); // bare — composes in scripts
            }
        }
        ConfigureAction::Unset { key } => {
            settings::unset(&home, &key)?;
            wrote = Some(format!("configure: unset {key}"));
            if json {
                println!("{}", serde_json::json!({ "unset": key }));
            } else {
                println!("{} unset {} (back to default)", ui::green(ui::g_ok()), key);
            }
        }
        ConfigureAction::List => {
            let items = settings::list(&home);
            if json {
                let map: std::collections::BTreeMap<_, _> = items.into_iter().collect();
                println!("{}", serde_json::json!(map));
            } else {
                for (k, v) in items {
                    println!("  {k} = {v}");
                }
            }
        }
        ConfigureAction::Keys => {
            if json {
                let arr: Vec<_> = settings::SETTINGS
                    .iter()
                    .map(|s| serde_json::json!({ "key": s.key, "description": s.desc }))
                    .collect();
                println!("{}", serde_json::json!(arr));
            } else {
                for s in settings::SETTINGS {
                    println!("  {:<16} {}", s.key, ui::dim(s.desc));
                }
            }
        }
    }
    if let Some(msg) = wrote {
        // Best-effort: a folder whose fleet config can't be loaded still had its
        // setting written, and a failed hook must not turn that into an error.
        if let Ok(ft) = load_fleet(&home) {
            let gc = match machine::resolve(&ft, None) {
                Ok(m) => manifest::effective_git(&ft.git, &m.git),
                Err(_) => manifest::effective_git(&ft.git, &None),
            };
            after_repo_change(&home, &gc, &msg);
        }
    }
    Ok(())
}

fn cmd_setup(dir: Option<String>, json: bool) -> Result<()> {
    // Explicit path → save it directly (scriptable form).
    if let Some(d) = dir {
        return save_and_report(&manifest::expand_tilde(&d), json);
    }

    let candidates = discovery::scan_candidates();
    // A saved folder that is gone is why most people run `setup` a second time,
    // so every answer below names it.
    let stale = discovery::stale_pointer();

    // Non-interactive (piped/`--json`) can't prompt: report candidates for `--json`,
    // otherwise tell the user to pass a path.
    if json {
        let arr: Vec<_> = candidates.iter().map(|p| p.display().to_string()).collect();
        let stale = stale.map(|p| p.display().to_string());
        println!("{}", serde_json::json!({ "candidates": arr, "stale": stale }));
        return Ok(());
    }
    // With nothing discovered, "not a terminal" is the lesser fact: the picker
    // would open on an empty list either way, so leading with the tty makes the
    // reader think a terminal would have helped.
    if let (true, Some(old)) = (candidates.is_empty(), &stale) {
        anyhow::bail!(
            "{} — moved? temper looked for {}, and found nothing.\n\
             \x20 point it at the new place: `temper setup <dir>`",
            discovery::moved_note(old),
            discovery::SCAN_WHERE
        );
    }
    if candidates.is_empty() {
        anyhow::bail!(
            "no temper folder found nearby, so there is nothing to pick (looked for {}).\n\
             \x20 have one? give the path: `temper setup <dir>`\n\
             \x20 starting out? `temper init` scaffolds one here.",
            discovery::SCAN_WHERE
        );
    }
    // One match and no one to ask: it is the folder every other verb would
    // resolve to anyway, so pinning it is not a guess — and it lets a bootstrap
    // script run `temper setup` without knowing where the folder landed.
    if candidates.len() == 1 && !io::stdin().is_terminal() {
        return save_and_report(&candidates[0], json);
    }
    if let Some(old) = &stale {
        eprintln!("{} {} — moved?", ui::yellow(ui::g_warn()), discovery::moved_note(old));
    }
    if !io::stdin().is_terminal() {
        let found = candidates
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        anyhow::bail!(
            "not a terminal, so the picker cannot open — pass the path instead: \
             `temper setup <dir>`. Found: {found}"
        );
    }

    // Interactive picker.
    println!("{}", ui::bold("Set up temper — choose your temper-home:"));
    for (i, c) in candidates.iter().enumerate() {
        println!("  {}) {}", ui::cyan(&format!("{}", i + 1)), c.display());
    }
    println!("  {}) paste a path", ui::cyan("p"));
    println!("  {}) cancel", ui::cyan("q"));
    print!("[1]> ");
    let reply = read_reply();

    // Enter takes the first candidate: the list is in discovery's order, so it
    // is the one `find_home` would reach first.
    let reply = if reply.is_empty() { "1".to_string() } else { reply };
    let chosen = if reply == "q" {
        println!("cancelled — nothing changed.");
        return Ok(());
    } else if reply == "p" {
        print!("path> ");
        let p = read_line_raw();
        if p.is_empty() {
            println!("cancelled — nothing changed.");
            return Ok(());
        }
        manifest::expand_tilde(&p)
    } else if let Ok(n) = reply.parse::<usize>() {
        match candidates.get(n.wrapping_sub(1)) {
            Some(p) => p.clone(),
            None => anyhow::bail!("no candidate {n} (pick 1..{})", candidates.len()),
        }
    } else {
        anyhow::bail!("unrecognized choice `{reply}` — pick a number, `p`, or `q`");
    };
    save_and_report(&chosen, json)
}

/// Save the chosen temper-home as the pointer and report it.
fn save_and_report(target: &std::path::Path, json: bool) -> Result<()> {
    let pointer = discovery::save_pointer(target)?;
    if json {
        println!(
            "{}",
            serde_json::json!({ "home": target.display().to_string(), "pointer": pointer.display().to_string() })
        );
    } else {
        println!("{} temper home set to {}", ui::green(ui::g_ok()), target.display());
    }
    Ok(())
}

/// Say which providers could not finish, and that the run is therefore short of
/// the declared state.
///
/// A converge that partly fails no longer aborts — one bad cask must not skip
/// flatpak, rpm-ostree and every config step. That only makes it better if the
/// summary says so: a run that prints "install m: 30 package(s) declared" and
/// exits 0 with the reason buried in stderr is the quieter half of the same
/// lie, and quieter is not better. So it is a warning, and it names `drift`,
/// because temper does not parse which entries a package manager lost — the
/// probe is what knows, and `drift` is the probe.
fn print_failed_providers(failed: &[&'static str]) {
    if failed.is_empty() {
        return;
    }
    println!(
        "  {} {} could not finish — the machine is short of the spec; run `temper drift` to see what is missing",
        ui::yellow(ui::g_warn()),
        failed.join(" and ")
    );
}

/// How many affected items to name before the rest become a count.
///
/// Enough to identify the usual case at a glance, few enough to stay on one
/// line. Past this the names stop being information and become a wall.
const UNREVERTIBLE_NAMED: usize = 3;

/// Say what `undo` will not cover, in two lines: the items, then why.
///
/// **A notice, not a warning.** This reports a *state* — `exec` runs arbitrary
/// code, `sysfile` writes root-owned `/etc` — and every one of those changes
/// succeeded. Rendered as a yellow warning over one row per item plus a spaced
/// reason legend, a successful eleven-step run ended in fourteen flagged lines
/// and read as a wall of failures. It is the cyan notice the drift report
/// already uses for "a state, not a defect", and it fits on one line.
///
/// Reasons stay, deduplicated onto a second line: the reason belongs to the
/// primitive, not the step, so every `exec` is unrevertible in the same words
/// and repeating it per row made three affected steps look like three different
/// problems. The full list survives in `--json`, which is where something
/// parsing this should look anyway.
fn print_unrevertible(items: &[(String, &'static str)], cannot: &str) {
    if items.is_empty() {
        return;
    }
    // Labels arrive padded for the checklist's columns, which is right in a
    // table and wrong in a sentence: `"a  exec     s.sh"` inline reads as a
    // typo. And the same label can appear many times over — one script composed
    // by several bundles — where repeating it fills the line without adding
    // anything. Squashed and deduplicated, order preserved.
    let mut uniq: Vec<String> = Vec::new();
    for (label, _) in items {
        let flat = label.split_whitespace().collect::<Vec<_>>().join(" ");
        if !uniq.contains(&flat) {
            uniq.push(flat);
        }
    }
    let rest = uniq.len().saturating_sub(UNREVERTIBLE_NAMED);
    let mut list = uniq
        .iter()
        .take(UNREVERTIBLE_NAMED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if rest > 0 {
        list.push_str(&format!(", +{rest} more"));
    }
    println!(
        "  {} `temper undo` {cannot} {} of this run's change(s): {list}",
        ui::cyan(ui::g_info()),
        items.len()
    );
    // Deduplicated, order preserved, joined — two distinct reasons are rare and
    // still fit beside each other; one is the common case.
    let mut seen: Vec<&str> = Vec::new();
    for (_, why) in items {
        if !seen.contains(why) {
            seen.push(why);
        }
    }
    println!("    {}", ui::dim(&seen.join(" · ")));
}

/// How to phrase `undo`'s limits. A dry run is a forecast, so the same list has
/// to read as one — "cannot revert" on a run that has not happened yet invites
/// the reader to go looking for changes nothing made.
fn undo_cannot(dry_run: bool) -> &'static str {
    if dry_run {
        "would not be able to revert"
    } else {
        "cannot revert"
    }
}

fn cmd_install(
    machine: Option<String>,
    dry_run: bool,
    packages_only: bool,
    yes: bool,
    json: bool,
    verbose: bool,
) -> Result<()> {
    let home = find_home_pulling()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, machine.as_deref())?;

    // A live install with an *explicit* name that isn't this host is a footgun:
    // temper converges the LOCAL machine, so it would apply the named machine's
    // spec to whatever box you're on. Allow it (you may mean it — e.g. imaging a
    // renamed box), but confirm first. Read-only/dry-run paths never gate.
    if !dry_run && machine.is_some() {
        let host = machine::hostname();
        let is_this_host = host
            .as_deref()
            .is_some_and(|h| m.name.eq_ignore_ascii_case(h));
        if !is_this_host {
            let host_label = host.as_deref().unwrap_or("an unknown hostname");
            let warn = format!(
                "installing as '{}', but this machine is '{}' — temper converges the \
                 LOCAL box, so this applies {}'s spec here, not to a remote '{}'",
                m.name, host_label, m.name, m.name
            );
            if yes {
                eprintln!("{} {warn} (--yes)", ui::yellow(ui::g_warn()));
            } else if json {
                anyhow::bail!("{warn}; pass --yes to confirm");
            } else {
                eprintln!("{} {warn}", ui::yellow(ui::g_warn()));
                if !prompt_no("proceed anyway?") {
                    println!("aborted — nothing changed.");
                    return Ok(());
                }
            }
        }
    }

    let vars = manifest::effective_vars(&ft.vars, &m);
    let r = plan::run_install(
        &home,
        &m,
        &vars,
        &manifest::effective_trust(&home, &ft.brew.trust, &m)?,
        dry_run,
        packages_only,
        verbose,
    )?;
    if json {
        println!(
            "{}",
            serde_json::json!({
                "machine": m.name, "packages": r.packages,
                "changed": r.steps_changed, "total": r.steps_total,
                "reboot": r.reboot, "dry_run": dry_run, "packages_only": packages_only,
                "repo_files_written": r.repo_files,
                "unrevertible": r.unrevertible.iter()
                    .map(|(label, why)| format!("{label} — {why}"))
                    .collect::<Vec<_>>(),
                "skipped": r.skipped,
                "failed": r.failed
            })
        );
    } else if packages_only {
        let verb = if dry_run {
            "would converge"
        } else {
            "converged"
        };
        let cannot = undo_cannot(dry_run);
        println!(
            "install-missing {}: {verb} {} declared package(s), config skipped{}",
            m.name,
            r.packages,
            repo_files_clause(&r.repo_files, dry_run)
        );
        print_failed_providers(&r.failed);
        print_unrevertible(&r.unrevertible, cannot);
        if r.reboot {
            println!("  ! reboot required (rpm-ostree layered a package)");
        }
    } else {
        let cannot = undo_cannot(dry_run);
        // "applied 11 of 44" read as "applied 11, left 33 alone" — the opposite of
        // what happened: all 44 were applied and 11 of them changed something. Both
        // numbers are worth having, so state each as what it is. A dry run applies
        // nothing at all, so there it *checked*, and the changed count is a forecast.
        let steps = if dry_run {
            format!(
                "checked {} config step(s), {} would change",
                r.steps_total, r.steps_changed
            )
        } else {
            // "ran" is reported apart from "changed": a checkless `exec` ran and
            // temper cannot observe whether it did anything, so folding it into
            // `changed` would claim an effect nobody measured — and would stop a
            // converged machine ever reporting zero.
            let ran = if r.steps_ran > 0 {
                format!(", {} ran (no drift-check)", r.steps_ran)
            } else {
                String::new()
            };
            format!(
                "applied {} config step(s), {} changed{ran}",
                r.steps_total, r.steps_changed
            )
        };
        // `r.packages` is how many declared packages were *considered*, not how
        // many were installed — so a bare "1 package(s)" alongside "0 would
        // change" reads as "installing one package" and means the opposite. The
        // steps half already states what its numbers are; this one did not.
        println!(
            "install {}: {} package(s) declared, {steps}{}",
            m.name,
            r.packages,
            repo_files_clause(&r.repo_files, dry_run)
        );
        print_failed_providers(&r.failed);
        print_unrevertible(&r.unrevertible, cannot);
        if r.reboot {
            println!("  ! reboot required (rpm-ostree layered a package)");
        }
    }
    remind_if_dirty(&home, &manifest::effective_git(&ft.git, &m.git));
    Ok(())
}

/// The repository files a run wrote as root, said beside the step count: they
/// are outside the journal, so a run whose only effect was a repo would read
/// `0 changed` while the next line says one of its changes cannot be undone.
fn repo_files_clause(files: &[String], dry_run: bool) -> String {
    match (files.len(), dry_run) {
        (0, _) => String::new(),
        (n, true) => format!(", would write {n} repo file(s)"),
        (n, false) => format!(", {n} repo file(s) written"),
    }
}

// Steps skipped by a failed `when` gate are announced *live* by the step phase's
// checklist (Principle #6, now naming the step rather than only its probe), so
// there is no after-the-fact replay here. `--json` still carries `skipped`.

fn cmd_update(json: bool, verbose: bool) -> Result<()> {
    let home = find_home_pulling()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, None)?;
    let vars = manifest::effective_vars(&ft.vars, &m);
    let r = plan::run_update(&home, &m, &vars, &manifest::effective_trust(&home, &ft.brew.trust, &m)?, verbose)?;
    if json {
        println!(
            "{}",
            serde_json::json!({
                "machine": m.name, "packages": r.packages,
                // What the run actually changed, beside what the machine declares.
                "upgraded": r.upgraded,
                "reapplied": r.steps_changed, "total": r.steps_total,
                "skipped": r.skipped,
                "failed": r.failed
            })
        );
    } else {
        // The package half of the line reports an effect. "upgraded 210 package
        // set" used to recite the *declared* count, so a run that changed nothing
        // and a run that upgraded a dozen packages printed the same number.
        let pkgs = match r.upgraded {
            _ if r.packages == 0 => "no packages declared".to_string(),
            Some(0) | None => "packages already current".to_string(),
            Some(1) => "upgraded 1 package".to_string(),
            Some(n) => format!("upgraded {n} packages"),
        };
        // Same correction as `install`, plus a second one: these are not only
        // `always` steps — an `ensure` step whose target was missing is applied here
        // too, and calling that "re-applied" describes the wrong thing entirely,
        // since it had never been applied before.
        println!(
            "update {}: {pkgs}, re-applied {} step(s), {} changed",
            m.name, r.steps_total, r.steps_changed
        );
        print_failed_providers(&r.failed);
    }
    remind_if_dirty(&home, &manifest::effective_git(&ft.git, &m.git));
    Ok(())
}

fn cmd_drift(machine: Option<String>, json: bool) -> Result<()> {
    let home = find_home_pulling()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, machine.as_deref())?;
    let vars = manifest::effective_vars(&ft.vars, &m);
    let items = plan::run_drift(&home, &m, &vars, &manifest::effective_ignore(&home, &ft.ignore, &m)?, &manifest::effective_trust(&home, &ft.brew.trust, &m)?)?;
    let out_of_sync = items.iter().filter(|f| !f.ok).count();

    if json {
        let arr: Vec<_> = items
            .iter()
            .map(|f| {
                serde_json::json!({
                    "app": f.app, "kind": f.kind, "target": f.target,
                    "ok": f.ok, "status": f.status, "detail": f.detail,
                })
            })
            .collect();
        let rem: Vec<_> = plan::remediations(&items)
            .iter()
            .map(|r| serde_json::json!({ "label": r.label, "command": r.command }))
            .collect();
        println!(
            "{}",
            serde_json::json!({
                "machine": m.name, "out_of_sync": out_of_sync,
                "items": arr, "remediation": rem
            })
        );
    } else {
        render_drift(&m.name, &items, &m.apps);
    }
    remind_if_dirty(&home, &manifest::effective_git(&ft.git, &m.git));
    Ok(())
}

/// Human drift view: grouped by app, drift surfaced first (red), fully-in-sync
/// apps collapsed to one green line, status-only items (manual / unavailable /
/// no-drift-check) called out separately so they read as neither green nor red.
/// `--json` never reaches here, so ANSI is safe (and gated on a real tty by `ui`).
/// `composed` is the machine's app list — what the "in sync" line is allowed to
/// count. A finding group is not the same thing as an app: the aggregate
/// categories (`packages`, `brew-trust`, `deployed`, a machine's own repos) group
/// under a provider label, and one of them reading as an app in sync means the
/// count is describing a folder the reader does not have.
fn render_drift(machine: &str, items: &[plan::Finding], composed: &[String]) {
    use std::collections::HashMap;

    // Group findings by app, preserving first-seen order.
    let mut order: Vec<&str> = Vec::new();
    let mut groups: HashMap<&str, Vec<&plan::Finding>> = HashMap::new();
    for f in items {
        if !groups.contains_key(f.app.as_str()) {
            order.push(f.app.as_str());
        }
        groups.entry(f.app.as_str()).or_default().push(f);
    }

    println!("{} {}\n", ui::dim("drift ·"), ui::bold(machine));

    // Measured across every row this view may print, before any of it prints — the
    // findings are all in hand here, exactly as the step phase has its plan in hand.
    // `44` caps the target column so one long `setkey` key can't push status and
    // kind off the screen; the target (column 0) is what gives way when narrow.
    let rows: Vec<Vec<String>> = items
        .iter()
        .filter(|f| !f.ok)
        .map(|f| {
            vec![
                f.target.clone(),
                f.status.clone(),
                format!("[{}]", f.kind),
            ]
        })
        .collect();
    let cols = ui::Columns::measure(&rows, 6, &[44, 0, 0], 0);

    // Which groups earn the "in sync" line is `plan`'s rule, next to
    // `status_only()` — the sibling classification it depends on.
    let clean_apps = plan::in_sync_apps(items, composed);
    let mut drifted_groups = 0usize;
    for app in &order {
        let g = &groups[app];
        let drifted: Vec<&&plan::Finding> = g.iter().filter(|f| !f.ok).collect();
        if drifted.is_empty() {
            continue;
        }
        drifted_groups += 1;
        println!("  {}", ui::bold(app));
        for f in &drifted {
            // Same column machinery the step phase uses, so the two views line up
            // instead of each guessing a width — this was a hard-coded `{:<32}`,
            // which every `~/.config/…:key` target overran. `parts` keeps the
            // padding measured on plain text while each cell is still coloured.
            let cells = cols.parts(&[&f.target, &f.status, &format!("[{}]", f.kind)]);
            let mut line = format!("    {} ", ui::red(ui::g_bad()));
            for (i, (cell, pad)) in cells.iter().enumerate() {
                line.push_str(&match i {
                    1 => ui::yellow(cell),
                    2 => ui::dim(cell),
                    _ => cell.clone(),
                });
                line.push_str(&" ".repeat(*pad));
            }
            println!("{line}");
            // What actually disagreed, when the check can say — a bare
            // "drifted" is what made a dconf formatting bug take a hand-audit.
            if let Some(d) = &f.detail {
                println!("      {}", ui::dim(d));
            }
        }
        let in_sync = g.len() - drifted.len();
        if in_sync > 0 {
            println!("    {}", ui::dim(&format!("… {in_sync} more in sync")));
        }
    }

    // A `notice` is information the user should actually read ("reboot to apply
    // the staged update"), so it gets its own visible line rather than being
    // compressed into the terse status-only list with everything else.
    let notices: Vec<&plan::Finding> = items
        .iter()
        .filter(|f| f.status.starts_with("notice"))
        .collect();
    let status_only: Vec<&plan::Finding> = items
        .iter()
        .filter(|f| f.status_only() && !f.status.starts_with("notice"))
        .collect();

    if !notices.is_empty() {
        println!();
        for n in &notices {
            println!(
                "  {} {}",
                ui::cyan(ui::g_info()),
                n.status.strip_prefix("notice — ").unwrap_or(&n.status)
            );
        }
    }

    if !clean_apps.is_empty() {
        if drifted_groups > 0 {
            println!();
        }
        println!(
            "  {} {}",
            ui::green(&format!("{} {} app(s) in sync:", ui::g_ok(), clean_apps.len())),
            ui::dim(&clean_apps.join(", ")),
        );
    }
    if !status_only.is_empty() {
        // Show the reason for actionable ones (an `unavailable` — e.g. a missing
        // secret or an absent backend tool); keep boring ones (no-drift-check /
        // manual) compact as `app:kind`.
        let labels: Vec<String> = status_only
            .iter()
            .map(|f| {
                if f.status.starts_with("unavailable") {
                    format!("{}:{} ({})", f.app, f.kind, f.status)
                } else {
                    format!("{}:{}", f.app, f.kind)
                }
            })
            .collect();
        println!(
            "  {} {}",
            ui::cyan(&format!("{} status-only:", ui::g_info())),
            ui::dim(&labels.join(", "))
        );
    }

    // Footer — always carries the literal "<n> out of sync".
    let out = items.iter().filter(|f| !f.ok).count();
    let so = status_only.len();
    let nt = notices.len();
    let ok = items.len() - out - so - nt;
    // Notices are counted, not just printed: a number that doesn't add up is its
    // own small lie (Principle #6 — no silent caps).
    let notice_tail = if nt > 0 {
        format!(" · {nt} notice")
    } else {
        String::new()
    };
    println!();
    if items.is_empty() {
        // Nothing was checked, which is not the same as everything being fine.
        // A machine block carrying only `name` and `os` — a fresh server, or one
        // `init` has just scaffolded — produced a green "all in sync · 0 checks",
        // and the reader concludes the machine is converged. It is the failure
        // `adopt` had: a verdict from a verb that examined nothing.
        println!(
            "  {} {}",
            ui::yellow(&format!("{} nothing to check", ui::g_info())),
            ui::dim("· this machine declares no packages, config or assertions"),
        );
        println!(
            "{}",
            ui::dim(
                "  add `apps = [\"…\"]`, `packages`, or a bundle to its [[machine]] block \
                 — or run `temper init` to seed it from what is already installed."
            )
        );
    } else if out == 0 {
        println!(
            "  {} {}",
            ui::green(&format!("{} all in sync", ui::g_ok())),
            ui::dim(&format!(
                "· {ok} checks · 0 out of sync · {so} status-only{notice_tail}"
            )),
        );
    } else {
        println!(
            "  {} · {} · {}",
            ui::green(&format!("{ok} ok")),
            ui::red(&format!("{out} out of sync")),
            ui::dim(&format!("{so} status-only{notice_tail}")),
        );
    }

    // "What to run next" — both directions out of the drift, RIS-style: a cyan
    // arrow + label with the exact command dimmed beneath it.
    let rem = plan::remediations(items);
    if !rem.is_empty() {
        println!("\n{}", ui::bold("Next steps"));
        for r in &rem {
            println!("  {} {}", ui::cyan(ui::g_arrow()), r.label);
            println!("    {}", ui::dim(&r.command));
        }
    }
}

fn cmd_prune(dry_run: bool, yes: bool, keep: &[String], json: bool) -> Result<()> {
    let home = find_home_pulling()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, None)?;
    let gc = manifest::effective_git(&ft.git, &m.git);
    // Inner body has several early returns; the closure lets the dirty-spec nudge
    // fire once on every one of them (below), regardless of which path we take.
    let result = (|| -> Result<()> {
        // Compute the plan WITHOUT removing anything, so we can preview + confirm.
        let ignore = manifest::effective_ignore(&home, &ft.ignore, &m)?;
        let trust = manifest::effective_trust(&home, &ft.brew.trust, &m)?;
        let mut prune_plan = plan::run_prune(&home, &m, &ignore, &trust)?;
        // `--later` is matched against the whole plan, so a name that matches
        // nothing stops the run before anything is removed.
        let mut kept = prune_plan.resolve_keep(keep)?;
        if !kept.is_empty() {
            prune_plan = plan::run_prune_keeping(&home, &m, &ignore, &trust, &kept)?;
        }

        if json {
            // No tty to confirm on: JSON is a preview unless `--yes` explicitly opts
            // into the (destructive) removal.
            let removed = yes && !dry_run && !prune_plan.is_empty();
            let failed = if removed {
                plan::commit_prune(&home, &m, &prune_plan, &ignore, &trust)?.failed
            } else {
                Vec::new()
            };
            let mut doc = prune_plan.to_json(&m.name, removed);
            // A consumer that reads `removed: true` and stops has been told a
            // half-truth if some of it is still on disk.
            doc["failed"] = serde_json::json!(failed);
            println!("{doc}");
            return Ok(());
        }

        // App Store ids and flatpak app ids, by the names the user knows them by
        // (lazily; only when the plan holds one), mirroring `drift`.
        let names = package_names(&prune_plan, &kept);
        print_prune_preview(&prune_plan, &names, true);
        // Over ssh, a system-wide flatpak removal needs a polkit password with no
        // way to ask for it — said before the confirm rather than after the failure.
        if providers::over_ssh() {
            let system: Vec<String> = providers::flatpak_app_scopes()
                .unwrap_or_default()
                .into_iter()
                .filter(|(app, inst)| {
                    inst == "system"
                        && prune_plan
                            .packages
                            .iter()
                            .any(|(m, n)| *m == packages::Manager::Flatpak && n == app)
                })
                .map(|(app, _)| app)
                .collect();
            if !system.is_empty() {
                eprintln!(
                    "{}",
                    ui::yellow(&format!(
                        "  {} {} system-wide flatpak(s) over ssh: polkit authorizes their removal \
                         and may have no way to ask for a password here — `sudo flatpak \
                         uninstall --system {}` works where prune does not",
                        ui::g_warn(),
                        system.len(),
                        system.join(" ")
                    ))
                );
            }
        }
        // The confirm, and the per-item walk it offers. The walk's answers are the
        // confirm for everything the user was shown; keeping one item reworks the
        // rest, and only work they were not shown is asked about again.
        let mut question = "listed above";
        loop {
            if prune_plan.is_empty() {
                if prune_plan.kept.is_empty() {
                    println!("prune {}: nothing to remove.", m.name);
                } else {
                    println!(
                        "prune {}: nothing to remove — {} item(s) left in place.",
                        m.name,
                        prune_plan.kept.len()
                    );
                    print_kept_hint(&prune_plan, &names);
                }
                // …but say whether that is an answer or a shrug. A manager that is
                // installed and failing reports nothing, and "nothing to remove" is
                // the wrong conclusion to draw from "I could not look".
                if !prune_plan.unavailable.is_empty() {
                    println!(
                        "{}",
                        ui::yellow(&format!(
                            "  could not ask {} what is installed — whatever it holds \
                             is unexamined, not absent.",
                            prune_plan.unavailable.join(", ")
                        ))
                    );
                }
                return Ok(());
            }
            if dry_run {
                println!(
                    "prune {}: {} item(s) (dry-run, nothing removed)",
                    m.name,
                    prune_plan.len()
                );
                return Ok(());
            }
            if yes {
                break;
            }
            // Removal is destructive (dependency-aware uninstall + untrust) — confirm.
            // A plan may only mark packages as dependencies, so the question names
            // the verb and the effects clause says what it does.
            match prompt_prune(&format!(
                "prune the {} item(s) {question}? this {}",
                prune_plan.len(),
                prune_plan.effects().join(", ")
            )) {
                PruneChoice::All => break,
                PruneChoice::Abort => {
                    println!("aborted — nothing removed.");
                    return Ok(());
                }
                PruneChoice::Each => {
                    let more = choose_what_to_keep(&prune_plan, &names);
                    // Yes to every item is the plan as shown, confirmed item by item.
                    if more.is_empty() {
                        break;
                    }
                    kept.extend(more);
                    let next = plan::run_prune_keeping(&home, &m, &ignore, &trust, &kept)?;
                    let changes = next.changes_from(&prune_plan);
                    prune_plan = next;
                    if !changes.stays.is_empty() || !changes.added.is_empty() {
                        println!("\n{}", ui::bold("What you kept changes the rest of the plan:"));
                        for (list, item, why) in &changes.stays {
                            println!("  · {} stays — {why}", item_label(list, item, &names));
                        }
                        for (list, item) in &changes.added {
                            println!("  + {}", item_action(list, item, &names));
                        }
                    }
                    if changes.added.is_empty() && !prune_plan.is_empty() {
                        break;
                    }
                    question = "with that change";
                }
            }
        }
        let outcome = plan::commit_prune(&home, &m, &prune_plan, &ignore, &trust)?;
        // The count is what happened, not what was planned. A permission error
        // or a directory where a file was expected used to warn and still be
        // reported as removed (Principle #6b: report the effect).
        // A demotion keeps the package, so it is not counted as removed.
        let demoted = prune_plan
            .demote
            .iter()
            .filter(|(pm, n)| !outcome.failed.contains(&format!("{pm} {n}")))
            .count();
        let removed = prune_plan.len() - outcome.failed.len() - demoted;
        let mut said = vec![format!("{removed} item(s) removed")];
        if demoted > 0 {
            said.push(format!("{demoted} kept and marked as dependencies"));
        }
        if !prune_plan.kept.is_empty() {
            said.push(format!("{} left in place", prune_plan.kept.len()));
        }
        println!("prune {}: {}", m.name, said.join(", "));
        if !outcome.failed.is_empty() {
            println!(
                "  {} {} item(s) could NOT be removed and are still here:",
                ui::yellow(ui::g_warn()),
                outcome.failed.len()
            );
            for f in &outcome.failed {
                println!("      {f}");
            }
        }
        if outcome.reboot {
            println!("  ! reboot required (rpm-ostree staged a deployment)");
        }
        // Advice last, after anything that went wrong.
        print_kept_hint(&prune_plan, &names);
        Ok(())
    })();
    remind_if_dirty(&home, &gc);
    result
}

/// What a prune will do, then what it reports and what it leaves in place.
///
/// `chosen` prints what the user chose to leave in place; `settle` lists those
/// under its own headings, so it passes `false`.
fn print_prune_preview(p: &plan::PrunePlan, names: &BTreeMap<String, String>, chosen: bool) {
    for (mgr, name) in &p.packages {
        println!("  - {}", package_label(mgr.as_str(), name, names));
    }
    // Everything that is not a package renders from `items()` — the same list
    // the count and the confirm are derived from, so "prune the N item(s)
    // listed above" cannot list fewer than N again. (Packages keep their own loop
    // above: only there does the preview need the `Manager` to turn an id into
    // an app name.)
    for (list, item) in p.items() {
        if list == "packages" {
            continue;
        }
        println!("  - {}", plan::PrunePlan::describe(list, &item));
    }
    if !p.residue_edited.is_empty() {
        println!(
            "  {} {} file(s) the spec no longer declares were EDITED since \
             temper deployed them — reported, not removed:",
            ui::yellow(ui::g_warn()),
            p.residue_edited.len()
        );
        for path in &p.residue_edited {
            println!("      {path}");
        }
    }
    // Extras this user cannot remove — reported whether or not there is other
    // work, because they are the reason `drift` still lists something prune
    // just walked past. Printed before the emptiness check for exactly that
    // case: a machine whose only extras are system flatpaks has an empty
    // plan, and "nothing to remove" alone reads as "nothing is out of place".
    for (mgr, name, why) in &p.unremovable {
        println!(
            "{}",
            ui::yellow(&format!(
                "  {} {mgr} {name} — {why}; prune cannot remove it",
                ui::g_warn(),
            ))
        );
    }
    for (list, item, why) in &p.kept {
        let name = item_label(list, item, names);
        let line = match why {
            Some(why) => format!("· keep {name} — {why}"),
            None if chosen => format!("· {name} — left for later"),
            None => continue,
        };
        println!("  {}", ui::dim(&line));
    }
}

/// Display names for the packages whose id is not what the user knows them by —
/// App Store ids and flatpak app ids — keyed `<manager> <id>`. Asked for only
/// when the plan, or what was kept from it, holds one.
fn package_names(p: &plan::PrunePlan, kept: &[(&'static str, String)]) -> BTreeMap<String, String> {
    let held = |mgr: packages::Manager| {
        p.packages.iter().any(|(m, _)| *m == mgr)
            || kept.iter().any(|(l, i)| *l == "packages" && i.starts_with(&format!("{} ", mgr.as_str())))
    };
    let mut out = BTreeMap::new();
    if held(packages::Manager::Mas) {
        out.extend(providers::mas_names().into_iter().map(|(id, n)| (format!("mas {id}"), n)));
    }
    if held(packages::Manager::Flatpak) {
        out.extend(providers::flatpak_names().into_iter().map(|(id, n)| (format!("flatpak {id}"), n)));
    }
    out
}

/// A package as the preview names it: by the app's name where the id is not it.
fn package_label(mgr: &str, name: &str, names: &BTreeMap<String, String>) -> String {
    match names.get(&format!("{mgr} {name}")) {
        Some(app) if mgr == "mas" => format!("mas \"{app}\" (id {name})"),
        Some(app) => format!("{mgr} \"{app}\" ({name})"),
        None => format!("{mgr} {name}"),
    }
}

/// One prune item named on its own: `flatpak "Flatseal" (…)`, `apt cowsay`, a path.
fn item_label(list: &str, item: &str, names: &BTreeMap<String, String>) -> String {
    match item.split_once(' ') {
        Some((mgr, n)) if list == "packages" => package_label(mgr, n, names),
        _ => plan::PrunePlan::name(list, item),
    }
}

/// What pruning one item does, as the walk asks it.
fn item_action(list: &str, item: &str, names: &BTreeMap<String, String>) -> String {
    match list {
        "packages" => format!("uninstall {}", item_label(list, item, names)),
        "demote" => format!("mark {item} as a dependency (it stays installed)"),
        _ => plan::PrunePlan::describe(list, item),
    }
}

/// Ask about each item, at the grain `reconcile` asks at, and return what to
/// keep. Enter keeps it: the destructive answer is the one you type.
fn choose_what_to_keep(
    p: &plan::PrunePlan,
    names: &BTreeMap<String, String>,
) -> Vec<(&'static str, String)> {
    println!(
        "\n{}",
        ui::bold("Choose per item — y prunes it, Enter leaves it for later:")
    );
    let mut kept = Vec::new();
    for (list, item) in p.choices() {
        if !prompt_no(&format!("  {}?", item_action(list, &item, names))) {
            kept.push((list, item));
        }
    }
    kept
}

/// What keeping something means next time, and how to settle it for good —
/// said when the user kept something by choice. A kept item is an open
/// decision: a summary that stops at "left in place" leaves them to rediscover
/// it at the next prune.
fn print_kept_hint(p: &plan::PrunePlan, names: &BTreeMap<String, String>) {
    let chosen: Vec<(&str, &str)> = p
        .kept
        .iter()
        .filter(|(_, _, why)| why.is_none())
        .map(|(l, i, _)| (*l, i.as_str()))
        .collect();
    let (verb, them, which) = match chosen.len() {
        0 => return,
        1 => ("stays", "it", "it"),
        _ => ("stay", "them", "one"),
    };
    let labels: Vec<String> = chosen.iter().map(|(l, i)| item_label(l, i, names)).collect();
    println!(
        "  {} {verb} this run — drift still lists {them}, and the next prune asks again.",
        labels.join(", ")
    );
    // A file has no spec entry to absorb it into and no ignore list; an extra has both.
    if chosen.iter().any(|(l, _)| !matches!(*l, "residue" | "retired")) {
        println!(
            "  To decide {which} for good: `temper settle` asks keep, no or later; `[machine.ignore]` silences it."
        );
    }
}

/// Decide each extra — keep it, no, or later — then make the machine match the
/// spec: the spec edits, a converge as `install` does, and a prune of everything
/// not agreed (Principle #14). One journal run, so one `undo`.
fn cmd_settle(
    dry_run: bool,
    yes: bool,
    add: &[String],
    later_args: &[String],
    json: bool,
    verbose: bool,
) -> Result<()> {
    let home = find_home_pulling()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, None)?;
    // Before a single question: answers that lead to a run `install` refuses
    // would be wasted, and the spec edits would already be written.
    if !dry_run && m.os != machine::current_os() {
        anyhow::bail!(
            "refusing to settle '{}' (os={}) on a {} host — run it on that machine, or \
             pass --dry-run to preview",
            m.name,
            m.os,
            machine::current_os()
        );
    }
    let ignore = manifest::effective_ignore(&home, &ft.ignore, &m)?;
    let trust = manifest::effective_trust(&home, &ft.brew.trust, &m)?;
    let rec = reconcile::plan_packages(&home, &m, &ignore, &trust)?;
    let first = plan::run_prune(&home, &m, &ignore, &trust)?;
    let retired = plan::retired_installed(&home, &m)?;
    let qs = settle::questions(&first, &rec, &retired);
    let pre = settle::preanswer(&qs, add, later_args)?;
    let names = package_names(&first, &[]);

    // The questions. Enter is "no": an extra nobody agreed to goes (#14). The
    // confirm below lists every removal before anything happens.
    let interactive = !json && !dry_run && !yes;
    let unasked = pre.iter().filter(|a| a.is_none()).count();
    if interactive && unasked > 0 {
        println!(
            "{} {}",
            ui::bold(&format!("settle {}:", m.name)),
            ui::bold(&format!("{unasked} extra(s) on this machine, not in the spec"))
        );
        println!(
            "{}",
            ui::dim("  Enter answers no. Later leaves it in place this run, and settle asks again next time.")
        );
    }
    let mut answers: Vec<settle::Answer> = qs
        .iter()
        .zip(&pre)
        .map(|(q, p)| match p {
            Some(a) => *a,
            None if interactive => prompt_settle(q, &names),
            None => settle::Answer::Remove,
        })
        .collect();

    // A remote is declared with its url, which only the machine has.
    let live_remotes = if qs
        .iter()
        .zip(&answers)
        .any(|(q, a)| *a == settle::Answer::Add && matches!(q.declare, Some(settle::Declare::Remote(_))))
    {
        providers::flatpak_remotes_installed().unwrap_or_default()
    } else {
        Vec::new()
    };
    let (edits, undeclarable) = settle::edits(&qs, &answers, &rec, |name| {
        live_remotes
            .iter()
            .find(|(n, u)| n == name && !u.trim().is_empty())
            .map(|(_, u)| u.clone())
    });
    for i in undeclarable {
        if !json {
            println!(
                "  {} could not read {}'s url, so it cannot be declared — left for later",
                ui::yellow(ui::g_warn()),
                qs[i].item
            );
        }
        answers[i] = settle::Answer::Later;
    }

    // The plan the run follows: prune leaves in place what was agreed and what
    // was left for later, worked out again because what a removal frees depends
    // on everything removed with it.
    let kept = settle::kept_from_prune(&qs, &answers);
    let shown = if kept.is_empty() {
        first
    } else {
        plan::run_prune_keeping(&home, &m, &ignore, &trust, &kept)?
    };
    let picked = |want: settle::Answer| -> Vec<&settle::Question> {
        qs.iter().zip(&answers).filter(|(_, a)| **a == want).map(|(q, _)| q).collect()
    };
    let (adding, deferring) = (picked(settle::Answer::Add), picked(settle::Answer::Later));
    let nothing = edits.is_empty() && shown.is_empty();

    if json && (dry_run || !yes) {
        let mut doc = settle_json(&m.name, &qs, &answers, &pre, &rec, &shown);
        doc["dry_run"] = serde_json::json!(dry_run);
        doc["applied"] = serde_json::json!(false);
        println!("{doc}");
        return Ok(());
    }

    if !json {
        print_settle_plan(&m.name, &adding, &deferring, &shown, &rec, &names, nothing);
    }
    if dry_run {
        println!("settle {}: dry-run, nothing changed.", m.name);
        return Ok(());
    }
    if !nothing && !yes {
        let mut effects = Vec::new();
        if !adding.is_empty() {
            effects.push(format!("adds {} to the spec", adding.len()));
        }
        effects.extend(shown.effects());
        if !prompt_no(&format!("\nsettle {}? this {}", m.name, effects.join(", "))) {
            println!("aborted — nothing changed.");
            return Ok(());
        }
    }

    // One run in the journal for the whole of it.
    journal::one_run();
    // Root is asked for the way `install` asks — once, up front, inside the
    // converge — and `prune` reuses it as it does after any converge. Held warm
    // across both, so the gap between them cannot let it lapse.
    let _sudo = temper_core::sudo::keep_alive();
    if !edits.is_empty() {
        reconcile::write(&home, &m.name, &rec, &edits, false)?;
    }
    // The spec just changed, so everything downstream reads it again.
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, None)?;
    let gc = manifest::effective_git(&ft.git, &m.git);
    let ignore = manifest::effective_ignore(&home, &ft.ignore, &m)?;
    let trust = manifest::effective_trust(&home, &ft.brew.trust, &m)?;
    let vars = manifest::effective_vars(&ft.vars, &m);
    let r = plan::run_install(&home, &m, &vars, &trust, false, false, verbose)?;

    // The converge can change what a removal frees. Anything the user was not
    // shown needs their yes, as in `prune`.
    let mut later = settle::later(&qs, &answers);
    let mut next = plan::run_prune_keeping(&home, &m, &ignore, &trust, &later)?;
    let changes = next.changes_from(&shown);
    if !changes.added.is_empty() && !json {
        println!("\n{}", ui::bold("The converge changed what pruning does:"));
        for (list, item) in &changes.added {
            println!("  + {}", item_action(list, item, &names));
        }
        if !yes && !prompt_no("prune these too?") {
            later.extend(
                changes
                    .added
                    .iter()
                    .filter(|(l, _)| !plan::PrunePlan::CONSEQUENCES.contains(l))
                    .cloned(),
            );
            next = plan::run_prune_keeping(&home, &m, &ignore, &trust, &later)?;
        }
    }
    let outcome = if next.is_empty() {
        None
    } else {
        Some(plan::commit_prune(&home, &m, &next, &ignore, &trust)?)
    };
    let failed: Vec<String> = outcome.as_ref().map(|o| o.failed.clone()).unwrap_or_default();
    let demoted = next
        .demote
        .iter()
        .filter(|(pm, n)| !failed.contains(&format!("{pm} {n}")))
        .count();
    let removed = next.len() - failed.len() - demoted;
    let reboot = r.reboot || outcome.as_ref().is_some_and(|o| o.reboot);
    let msg = format!(
        "settle {}: +{} -{} later:{}",
        m.name,
        adding.len(),
        removed,
        deferring.len()
    );

    if json {
        let mut doc = settle_json(&m.name, &qs, &answers, &pre, &rec, &next);
        doc["dry_run"] = serde_json::json!(false);
        doc["applied"] = serde_json::json!(true);
        doc["install"] = serde_json::json!({
            "packages": r.packages, "changed": r.steps_changed, "total": r.steps_total,
            "repo_files_written": r.repo_files, "failed": r.failed, "skipped": r.skipped,
            "unrevertible": r.unrevertible.iter()
                .map(|(label, why)| format!("{label} — {why}"))
                .collect::<Vec<_>>(),
        });
        doc["removed"] = serde_json::json!(removed);
        doc["failed"] = serde_json::json!(failed);
        doc["reboot"] = serde_json::json!(reboot);
        println!("{doc}");
        after_repo_change(&home, &gc, &msg);
        return Ok(());
    }

    let mut said = vec![
        format!("{} added to the spec", adding.len()),
        format!("{removed} removed"),
    ];
    if demoted > 0 {
        said.push(format!("{demoted} kept and marked as dependencies"));
    }
    if !deferring.is_empty() {
        said.push(format!("{} left for later", deferring.len()));
    }
    println!("{} settle {}: {}", ui::green(ui::g_ok()), m.name, said.join(", "));
    let ran = if r.steps_ran > 0 {
        format!(", {} ran (no drift-check)", r.steps_ran)
    } else {
        String::new()
    };
    println!(
        "  converged: {} package(s) declared, {} config step(s) applied, {} changed{ran}{}",
        r.packages,
        r.steps_total,
        r.steps_changed,
        repo_files_clause(&r.repo_files, false)
    );
    print_failed_providers(&r.failed);
    print_unrevertible(&r.unrevertible, undo_cannot(false));
    if !failed.is_empty() {
        println!(
            "  {} {} item(s) could NOT be removed and are still here:",
            ui::yellow(ui::g_warn()),
            failed.len()
        );
        for f in &failed {
            println!("      {f}");
        }
    }
    if reboot {
        println!("  ! reboot required (rpm-ostree staged a deployment)");
    }
    if !deferring.is_empty() {
        println!(
            "  left for later: {} — drift still lists them, and the next settle asks again.",
            deferring
                .iter()
                .map(|q| item_label(q.list, &q.item, &names))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    after_repo_change(&home, &gc, &msg);
    Ok(())
}

/// The plan `settle` confirms: what joins the spec, what goes, what is left for
/// later, and what `undo` will not bring back.
fn print_settle_plan(
    machine: &str,
    adding: &[&settle::Question],
    deferring: &[&settle::Question],
    shown: &plan::PrunePlan,
    rec: &reconcile::ReconcilePlan,
    names: &BTreeMap<String, String>,
    nothing: bool,
) {
    println!("\n{}", ui::bold(&format!("settle {machine}")));
    if !adding.is_empty() {
        println!("{}", ui::bold("add to the spec"));
        for q in adding {
            if let Some(d) = &q.declare {
                println!(
                    "  {} {}  {}",
                    ui::green("+"),
                    d.entry(rec),
                    ui::dim(&format!("{} {}", ui::g_arrow(), d.target(rec)))
                );
            }
        }
    }
    if !shown.is_empty() || !shown.residue_edited.is_empty() || !shown.unremovable.is_empty() {
        println!("{}", ui::bold("remove"));
        print_prune_preview(shown, names, false);
    }
    if !deferring.is_empty() {
        println!("{}", ui::bold("left for later"));
        for q in deferring {
            println!("  {} {}", ui::dim("·"), item_label(q.list, &q.item, names));
        }
    }
    if nothing {
        println!("{}", ui::dim("nothing to add or remove — this converges as `temper install` does."));
    } else {
        println!(
            "{}",
            ui::dim("then it converges the machine as `temper install` does: missing packages, config.")
        );
    }
    if !shown.is_empty() {
        println!(
            "{}",
            ui::yellow(&format!(
                "{} `temper undo` reverts the spec edits and what the converge installs — not the removals.",
                ui::g_warn()
            ))
        );
    }
    if !shown.unavailable.is_empty() {
        println!(
            "{}",
            ui::yellow(&format!(
                "could not ask {} what is installed — nothing it holds is asked about or removed.",
                shown.unavailable.join(", ")
            ))
        );
    }
}

/// `settle --json`: the questions with their answers, and the plan.
fn settle_json(
    machine: &str,
    qs: &[settle::Question],
    answers: &[settle::Answer],
    pre: &[Option<settle::Answer>],
    rec: &reconcile::ReconcilePlan,
    plan: &plan::PrunePlan,
) -> serde_json::Value {
    let questions: Vec<_> = qs
        .iter()
        .zip(answers)
        .zip(pre)
        .map(|((q, a), p)| {
            serde_json::json!({
                "item": plan::PrunePlan::name(q.list, &q.item),
                "list": q.list,
                "answer": a.as_str(),
                // Unanswered means "no" by default — said, so a preview is not
                // read as a set of choices someone made.
                "answered": p.is_some(),
                "declare": q.declare.as_ref().map(|d| d.target(rec)),
            })
        })
        .collect();
    serde_json::json!({
        "machine": machine,
        "questions": questions,
        "prune": plan.to_json(machine, false),
    })
}

/// One extra's question. Enter is "no"; anything unrecognised asks again rather
/// than guessing, because one of the answers removes something.
fn prompt_settle(q: &settle::Question, names: &BTreeMap<String, String>) -> settle::Answer {
    println!(
        "\n  {} {}",
        ui::bold(&item_label(q.list, &q.item, names)),
        ui::dim("— on this machine, not in the spec")
    );
    if q.list == "demote" {
        println!(
            "    {}",
            ui::dim("something installed still needs it, so no keeps it as a dependency")
        );
    }
    if q.declare.is_none() {
        println!(
            "    {}",
            ui::dim(&format!("it cannot be added here: {}", settle::why_not_declarable(q)))
        );
    }
    loop {
        if q.declare.is_some() {
            print!(
                "    keep it? [y] yes, add it to the spec · [N] no, {} · [l] decide later ",
                q.no_does()
            );
        } else {
            print!("    keep it? [N] no, {} · [l] decide later ", q.no_does());
        }
        match read_reply().as_str() {
            "" | "n" | "no" => return settle::Answer::Remove,
            "l" | "later" => return settle::Answer::Later,
            "y" | "yes" if q.declare.is_some() => return settle::Answer::Add,
            _ => {
                let choices = if q.declare.is_some() { "y, n or l" } else { "n or l" };
                println!("    answer {choices}");
            }
        }
    }
}

/// Scaffold this machine into the folder, then seed it from live state.
///
/// Two steps, each journaled: the scaffold (temper.toml + the `[[machine]]`
/// block + an empty Brewfile), then the `--current-state-wins` seed. They are
/// separate journal runs, so a full rollback is two `temper undo`s.
fn cmd_init(name: Option<String>, role: Option<String>, yes: bool, json: bool) -> Result<()> {
    // Resolve the folder, or create one here. `find_home` needs a temper.toml,
    // so a brand-new folder can't be discovered — that's the case init exists
    // to bootstrap, and the cwd is the only place it could sensibly mean.
    let (home, fresh) = match discovery::find_home() {
        Ok(h) => (h, false),
        Err(_) => {
            // An explicit TEMPER_DIR names the folder even when it has no
            // manifest yet — that's precisely the folder being bootstrapped.
            // Otherwise the cwd is the only place `init` could sensibly mean.
            let cwd = match std::env::var("TEMPER_DIR") {
                Ok(d) => std::path::PathBuf::from(d),
                Err(_) => std::env::current_dir()?,
            };
            if !yes {
                if json {
                    anyhow::bail!(
                        "no temper folder found — run `temper init` from the folder you want \
                         to create, and pass --yes to confirm creating temper.toml there"
                    );
                }
                println!(
                    "{} no temper folder found.\n  {}",
                    ui::yellow(ui::g_warn()),
                    ui::dim(&format!("would create {}/temper.toml", cwd.display()))
                );
                // A machine that had a folder and lost it wants it back, not a
                // second, empty one.
                if let Some(old) = discovery::stale_pointer() {
                    println!(
                        "  {} — if it moved, `temper setup <dir>` points temper at it instead",
                        discovery::moved_note(&old)
                    );
                }
                if !prompt_no("create it here?") {
                    println!("aborted — nothing changed.");
                    return Ok(());
                }
            }
            (cwd, true)
        }
    };

    // Name: explicit, else this host's hostname (the same rule every other verb
    // uses to decide which machine it is talking about).
    let name = match name {
        Some(n) => n,
        None => machine::hostname().ok_or_else(|| {
            anyhow::anyhow!("could not infer a machine name from `hostname` — pass one explicitly")
        })?,
    };
    let os = if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let role = match role {
        Some(r) => Some(r),
        None if yes || json => None,
        None => {
            print!("role for `{name}`? [desktop/server, blank to omit] ");
            let r = read_reply();
            (!r.is_empty()).then_some(r)
        }
    };
    if let Some(r) = &role {
        if r != "desktop" && r != "server" {
            anyhow::bail!("role must be \"desktop\" or \"server\" (got \"{r}\")");
        }
    }

    let tt_path = home.join("temper.toml");
    let before = if fresh {
        String::new()
    } else {
        std::fs::read_to_string(&tt_path)
            .map_err(|e| anyhow::anyhow!("reading {}: {e}", tt_path.display()))?
    };
    // Refuses on a machine that already exists — rewriting a hand-authored block
    // would lose intent, and absorbing its state is `reconcile`'s job.
    let brewfile_rel = format!("brewfiles/{name}");
    let after = reconcile::append_machine(&before, &name, os, role.as_deref(), &brewfile_rel)?;
    let after = manifest::stamp_version(&after)?;

    let bf_path = home.join(&brewfile_rel);
    // Under --json the scaffold document is HELD until the seed has run, because
    // the seed prints a document of its own and two of them on one stdout is not
    // a document at all (Principle #6b). The scaffold facts are merged into the
    // seed's object below.
    if !json {
        println!(
            "\n{} {}",
            ui::bold("init"),
            ui::dim(&home.display().to_string())
        );
        println!("  {} machine {}  ({os}{})", ui::green("+"), name,
            role.as_ref().map(|r| format!(", {r}")).unwrap_or_default());
        println!("  {} {}", ui::green("+"), brewfile_rel);
        if fresh {
            println!("  {} temper.toml", ui::green("+"));
        }
    }
    if !yes && !json && !prompt_no("\nwrite this?") {
        println!("aborted — nothing changed.");
        return Ok(());
    }

    let mut jrnl = journal::Journal::begin();
    jrnl.record_write(
        &tt_path,
        (!fresh).then_some(before.as_bytes()),
        after.as_bytes(),
    )?;
    std::fs::write(&tt_path, &after)
        .map_err(|e| anyhow::anyhow!("writing {}: {e}", tt_path.display()))?;
    if !bf_path.exists() {
        if let Some(p) = bf_path.parent() {
            std::fs::create_dir_all(p)?;
        }
        jrnl.record_write(&bf_path, None, b"")?;
        std::fs::write(&bf_path, "")
            .map_err(|e| anyhow::anyhow!("writing {}: {e}", bf_path.display()))?;
    }
    jrnl.commit()?;

    if !json {
        println!(
            "\n{} scaffolded — seeding from this machine's current state…",
            ui::green(ui::g_ok())
        );
    }
    // The seed IS a reconcile: same planner, same writes, same journal, same
    // preview. init just answers every prompt with "the machine" and opts into
    // the fleet-scope tap-trust absorb, since establishing the spec is the point.
    let seeded = cmd_reconcile(
        Some(name.clone()),
        true,
        true,
        yes,
        json,
        Some(serde_json::json!({
            "home": home.display().to_string(), "os": os,
            "role": role, "brewfile": brewfile_rel, "created_manifest": fresh
        })),
    );

    // The host package managers are adopted here too. What this machine already
    // asked its package manager for becomes the baseline, so only what is
    // installed after `init` is ever reported as an extra — seeding all of it
    // into the spec instead would put the base system on `prune`'s path.
    for &pm in syspkg::SysPm::ALL {
        if !syspkg::caps(pm).converge {
            continue;
        }
        if let Ok(true) = syspkg::record_baseline(&name, pm) {
            if !json {
                let n = syspkg::baseline(&name, pm).map_or(0, |b| b.len());
                println!(
                    "  {} recorded the {} baseline: {n} package(s) already installed by name \
                     are treated as the system's own",
                    ui::dim(ui::g_arrow()),
                    pm.name()
                );
            }
        }
    }

    // The scaffold is a folder write in its own right, and `reconcile` returns
    // early when there is nothing to absorb — so without this, `init` on an
    // already-converged machine would leave temper.toml + the Brewfile
    // uncommitted with no auto-commit and no dirty hint. Safe when clean: a
    // clean tree neither commits nor reminds.
    if let Ok(ft) = load_fleet(&home) {
        if let Ok(m) = machine::resolve(&ft, Some(&name)) {
            let gc = manifest::effective_git(&ft.git, &m.git);
            after_repo_change(&home, &gc, &format!("init {name}: scaffold machine"));
        }
    }
    seeded
}

/// Capture the machine's declared dconf subtrees into the folder — the
/// spec←machine mirror of `restore`, and the wholesale sibling of `reconcile`.
fn cmd_snapshot(machine: Option<String>, include_shared: bool, json: bool) -> Result<()> {
    let home = find_home_pulling()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, machine.as_deref())?;

    // Every snapshot this machine has, not just the blocks it declares itself:
    // an extension's `settings = "…"` synthesises one too. Gating on `m.dconf`
    // made those unreachable — drift reported `dconf-uncaptured` and named
    // `temper snapshot-dconf`, which then said there was nothing to capture.
    if temper_core::dconf::all_snapshots(&home, &m)?.is_empty() {
        if json {
            println!(
                "{}",
                serde_json::json!({ "machine": m.name, "captured": [] })
            );
        } else {
            println!(
                "snapshot-dconf {}: no `[[machine.dconf]]` declared for this machine.",
                m.name
            );
        }
        return Ok(());
    }

    let written = plan::run_snapshot(&home, &m, include_shared)?;
    let paths: Vec<String> = written.iter().map(|p| p.display().to_string()).collect();
    if json {
        println!(
            "{}",
            serde_json::json!({ "machine": m.name, "captured": paths })
        );
    } else {
        println!(
            "{} snapshot-dconf {}: captured {} subtree(s).",
            ui::green(ui::g_ok()),
            m.name,
            paths.len()
        );
        // Scope, said out loud: "captured 2 subtrees" invited "…so I'm done",
        // and a leftover drift report then read as this verb having failed.
        println!(
            "{}",
            ui::dim("  dconf only — packages and app config are not part of a snapshot.")
        );
        for p in &paths {
            println!("  → {p}");
        }
    }
    let gc = manifest::effective_git(&ft.git, &m.git);
    let msg = format!("snapshot-dconf {}: {} dconf subtree(s)", m.name, paths.len());
    after_repo_change(&home, &gc, &msg);
    Ok(())
}

fn cmd_retired(json: bool) -> Result<()> {
    let home = discovery::find_home()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, None)?;
    let entries = manifest::effective_retire(&home, &m)?;
    let rows: Vec<(String, bool)> = entries
        .into_iter()
        .map(|p| {
            let present = manifest::expand_tilde(&p).exists();
            (p, present)
        })
        .collect();
    if json {
        let arr: Vec<_> = rows
            .iter()
            .map(|(p, present)| serde_json::json!({ "path": p, "present": present }))
            .collect();
        println!(
            "{}",
            serde_json::json!({ "machine": m.name, "retired": arr })
        );
        return Ok(());
    }
    if rows.is_empty() {
        println!("retired {}: nothing declared retired.", m.name);
        return Ok(());
    }
    println!("{}", ui::bold(&format!("retired · {}", m.name)));
    for (p, present) in &rows {
        if *present {
            println!("  {} {p}  still present — `temper prune` removes it", ui::red("✗"));
        } else {
            println!("  {} {p}", ui::dim("· gone"));
        }
    }
    // The "worth deleting" advice is about entries that have ALREADY done their
    // job. Printing it when none have invited the opposite reading — deleting
    // the tombstone that has not worked yet, which abandons the removal.
    let done = rows.iter().filter(|(_, p)| !*p).count();
    let tail = if done == 0 {
        "none are gone yet — `temper prune` enacts them".to_string()
    } else if done == rows.len() {
        "all gone — these entries have done their job, and one nobody can still \
         be migrating from is worth deleting"
            .to_string()
    } else {
        format!(
            "{done} of {} gone — an entry nobody can still be migrating from is \
             worth deleting; the rest wait for `temper prune`",
            rows.len()
        )
    };
    println!("\n  {}", ui::dim(&tail));
    Ok(())
}

fn cmd_adopt(json: bool) -> Result<()> {
    let home = find_home_pulling()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, None)?;
    let extras = plan::run_adopt(&home, &m, &manifest::effective_ignore(&home, &ft.ignore, &m)?)?;
    if json {
        let arr: Vec<_> = extras
            .iter()
            .map(|(mgr, name)| serde_json::json!({ "manager": mgr.as_str(), "name": name }))
            .collect();
        println!(
            "{}",
            serde_json::json!({ "machine": m.name, "adoptable": arr })
        );
    } else if extras.is_empty() {
        // Scoped deliberately. `adopt` looks at installed packages and nothing
        // else, so "matches its spec" was a claim about the whole machine made
        // by a verb that had only checked one row of it — and it read as
        // "you're done" while `drift` was listing desktop keys and a failing
        // assertion in the same breath.
        println!(
            "adopt {}: no installed packages missing from the spec.",
            m.name
        );
        println!(
            "{}",
            ui::dim("  packages only — run `temper drift` for the rest.")
        );
    } else {
        println!(
            "adopt {}: {} installed package(s) not in the spec:",
            m.name,
            extras.len()
        );
        for (mgr, name) in &extras {
            println!("  {} \"{}\"", mgr.as_str(), name);
        }
        println!(
            "\nAdd the ones you want to a bundle or the machine's loose `packages`, \
             and the rest to `[ignore].<manager>` in temper.toml — or run \
             `temper reconcile` to add/drop them interactively."
        );
    }
    remind_if_dirty(&home, &manifest::effective_git(&ft.git, &m.git));
    Ok(())
}

/// Interactive spec←machine reconcile, or a non-interactive "the machine's
/// current state wins" absorb (`--current-state-wins`).
///
/// Under `--json` it previews the plan and prompts for nothing — it only applies
/// when the answers need no prompting *and* the confirm is waived
/// (`--current-state-wins --yes`), mirroring `prune`.
fn cmd_reconcile(
    machine: Option<String>,
    csw: bool,
    include_trust: bool,
    yes: bool,
    json: bool,
    // Set when `init` has just scaffolded this machine: it carries the scaffold
    // facts to merge into whichever document this prints, and it turns on seed
    // mode in the planner. Two JSON documents on one stdout is not a document.
    scaffold: Option<serde_json::Value>,
) -> Result<()> {
    let seed = scaffold.is_some();
    // One place that prints the reconcile document, so the scaffold half cannot
    // be forgotten on one of the three exits.
    let emit = |mut doc: serde_json::Value| {
        if let (Some(o), Some(extra)) = (doc.as_object_mut(), scaffold.as_ref()) {
            if let Some(e) = extra.as_object() {
                for (k, v) in e {
                    o.insert(k.clone(), v.clone());
                }
            }
        }
        println!("{doc}");
    };
    let home = find_home_pulling()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, machine.as_deref())?;
    let plan = reconcile::plan(&home, &m, &manifest::effective_ignore(&home, &ft.ignore, &m)?, &manifest::effective_trust(&home, &ft.brew.trust, &m)?, seed)?;

    // Tap-trust is FLEET-scope (temper.toml, every machine) while everything
    // else here is machine-scope, so `--current-state-wins` leaves it alone
    // unless asked — but never silently: whatever is skipped is reported below.
    //
    // `--include-trust` absorbs only the ADDS. A trusted-but-undeclared tap is
    // real knowledge this machine has. A declared-but-untrusted one is almost
    // always the opposite — a machine that hasn't run `install` yet, most
    // acutely under `init`, where it has trusted nothing at all. Dropping on
    // that basis deletes a tap the rest of the fleet needs, so no single
    // machine's state ever removes one; that stays an interactive decision.
    // Nothing is skipped any more. Both tap-trust directions now land in the
    // machine's own `brew_trust`, which is exactly what `--csw` exists to
    // absorb — the old skip existed because an absorb had nowhere to go but the
    // FLEET list, and one machine must never write that unasked. `--include-trust`
    // keeps its meaning as the explicit opt-in that ALSO records the tap fleet-wide.
    let fleet_trust_writes = if include_trust { plan.trust_adds.len() } else { 0 };
    // Extensions are NOT tap-trust, and `--csw` takes both directions.
    //
    // Tap-trust drops are refused because `[brew].trust` is FLEET scope — one
    // machine's state must not delete a tap the rest of the fleet needs. A
    // machine's own `extensions` list is machine scope, which is precisely what
    // `--csw` exists to absorb, so borrowing the trust rule here would be
    // reasoning from the wrong precedent. It would also manufacture drift no
    // verb clears: refuse the drop and the next `drift` reports the extension
    // missing again, with `install` offered to put back the thing the user just
    // said they had removed.
    //
    // What makes this safe is not refusing the drop, it is refusing to *guess*:
    // `gext_machine_absent` returns nothing unless `gnome-extensions` actually
    // ran and answered, so absence is only ever acted on where it was observed.
    // And because the candidate set is the machine's OWN list, `init` — which
    // seeds via `--csw` on a machine block it just created empty — has nothing
    // to drop by construction.

    if json && !(csw && yes) {
        // Derived from the plan's own item list, so a new candidate list reaches
        // this document by existing rather than by being remembered here.
        let mut doc = plan.to_json(&m.name);
        doc["fleet_trust_writes"] = serde_json::json!(fleet_trust_writes);
        println!("{doc}");
        return Ok(());
    }

    // Derived from `items()`, so a list added later cannot be forgotten here.
    // It was forgotten once, and the feature it belonged to became unreachable
    // behind a message saying there was nothing to do.
    if plan.is_empty() {
        // `--csw --yes` skips the JSON branch above, so this needs its own
        // guard: one unguarded line makes stdout unparseable (Principle #6b).
        if json {
            emit(serde_json::json!({
                "machine": m.name, "applied": false,
                "added": 0, "dropped": 0, "ignored": 0, "dconf_keys": 0,
                "fleet_trust_writes": fleet_trust_writes,
            }));
        } else {
            println!(
                "reconcile {}: nothing for reconcile to absorb or drop.",
                m.name
            );
        }
        return Ok(());
    }

    // The package half needs somewhere to write; without a `brewfile` it is
    // skipped (say so — silence would read as "no package drift") and only the
    // tap-trust and desktop halves run.
    if plan.brewfile_rel.is_none() && !json {
        println!(
            "{}",
            ui::dim(
                "note: this machine declares no `brewfile`, so package reconcile is \
                 skipped — declare one to absorb packages here."
            )
        );
    }

    // What gets absorbed. `--current-state-wins` answers every one of these
    // with "the machine", skipping the prompts; the final confirm still stands.
    let mut e = reconcile::Edits::default();

    if csw {
        // Machine-scope only. `[ignore]` routing is a judgement, not a state, so
        // an extra is ADDED rather than ignored; tap-trust is fleet-scope and
        // needs --include-trust (and is reported below either way).
        e.drops = plan.drops.clone();
        e.adds = plan.adds.iter().map(|a| a.token.clone()).collect();
        // Machine-scoped, so `--csw` takes both directions: they land in this
        // machine's own `extensions`, never in a shared bundle. See the note
        // above on why the tap-trust "never drop automatically" rule does not
        // transfer here.
        e.gext = plan.gext_adds.clone();
        e.gext_drops = plan.gext_drops.clone();
        e.gext_flips = plan.gext_enable_flips.clone();
        e.package_drops = plan.package_drops.clone();
        e.remote_adds = plan.remote_adds.clone();
        e.remote_drops = plan.remote_drops.clone();
        e.rpm_adds = plan.rpm_adds.clone();
        e.rpm_drops = plan.rpm_drops.clone();
        e.system_adds = plan.system_adds.clone();
        e.system_drops = plan.system_drops.clone();
        e.trust_adds = plan.trust_adds.clone();
        e.trust_drops = plan.trust_drops.clone();
        for (i, dp) in plan.dconf.iter().enumerate() {
            let all: Vec<dconf::KeyDiff> = dp
                .sections
                .iter()
                .flat_map(|(_, ds)| ds.iter().cloned())
                .collect();
            if !all.is_empty() {
                e.dconf.push((i, all));
            }
        }
    } else {
        // Missing → keep/drop (default KEEP).
        if !plan.drops.is_empty() {
            println!(
                "\n{}",
                ui::bold("Declared in the Brewfile but not installed:")
            );
            for line in &plan.drops {
                if !prompt_yes(&format!("  keep `{}` in the Brewfile?", line.trim())) {
                    e.drops.push(line.clone());
                }
            }
        }

        // Extras → add / (flatpak) ignore / skip (default SKIP).
        if !plan.adds.is_empty() {
            println!("\n{}", ui::bold("Installed but not in the spec:"));
            for a in &plan.adds {
                match prompt_add(&a.token, true) {
                    AddChoice::Add => e.adds.push(a.token.clone()),
                    AddChoice::Ignore => e.ignores
                        .push((a.ignore_key.to_string(), a.ignore_value.clone())),
                    AddChoice::Skip => {}
                }
            }
        }

        // Tap-trust drops (declared but not trusted) → keep/drop, default KEEP
        // (keeping lets `install`/`update` re-trust it — dropping abandons the tap).
        if !plan.trust_drops.is_empty() {
            println!(
                "\n{}",
                ui::bold("Declared in [brew].trust but not currently trusted:")
            );
            for tap in &plan.trust_drops {
                if !prompt_yes(&format!("  keep `{tap}` in [brew].trust?")) {
                    e.trust_drops.push(tap.clone());
                }
            }
        }

        // Tap-trust adds (trusted but not declared) → add / ignore / skip, default
        // SKIP — mirrors the flatpak extra choice (add to spec, or `[ignore].tap`).
        if !plan.trust_adds.is_empty() {
            println!("\n{}", ui::bold("Trusted but not in [brew].trust:"));
            for tap in &plan.trust_adds {
                match prompt_add(tap, true) {
                    AddChoice::Add => e.trust_adds.push(tap.clone()),
                    AddChoice::Ignore => e.tap_ignores.push(tap.clone()),
                    AddChoice::Skip => {}
                }
            }
        }

        if !plan.remote_drops.is_empty() {
            println!(
                "\n{}",
                ui::bold("Declared in this machine's `flatpak_remotes` but not configured:")
            );
            for token in &plan.remote_drops {
                if !prompt_yes(&format!("  keep `{token}` in [[machine]].flatpak_remotes?")) {
                    e.remote_drops.push(token.clone());
                }
            }
        }
        if !plan.remote_adds.is_empty() {
            println!("\n{}", ui::bold("Flatpak remotes not in the spec:"));
            for name in &plan.remote_adds {
                match prompt_add(name, true) {
                    // The url is what a declaration needs, and only the machine
                    // has it — so it is read back from the live remote list.
                    AddChoice::Add => {
                        // No url, no declaration. `unwrap_or_default` wrote
                        // `"<name> "`, which `parse_remote` rejects — so the
                        // absorbed entry was invisible to `effective_remotes`,
                        // the remote stayed an extra, and reconcile offered it
                        // again on every run. Refusing loudly is the honest
                        // answer to "I could not read what you asked me to
                        // record".
                        match providers::flatpak_remotes_installed()
                            .unwrap_or_default()
                            .into_iter()
                            .find(|(n, u)| n == name && !u.trim().is_empty())
                        {
                            Some((_, url)) => {
                                e.remote_adds.push(format!("{name} {url}"))
                            }
                            None => println!(
                                "  {} could not read {name}'s url — not absorbed",
                                ui::yellow(ui::g_warn())
                            ),
                        }
                    }
                    AddChoice::Ignore => {
                        e.ignores.push(("flatpak_remote".to_string(), name.clone()))
                    }
                    AddChoice::Skip => {}
                }
            }
        }
        if !plan.rpm_drops.is_empty() {
            println!(
                "\n{}",
                ui::bold("Declared in this machine's `rpm_ostree` but not layered:")
            );
            for pkg in &plan.rpm_drops {
                if !prompt_yes(&format!("  keep `{pkg}` in [[machine]].rpm_ostree?")) {
                    e.rpm_drops.push(pkg.clone());
                }
            }
        }
        if !plan.rpm_adds.is_empty() {
            println!("\n{}", ui::bold("Layered rpms not in the spec:"));
            for pkg in &plan.rpm_adds {
                match prompt_add(pkg, true) {
                    AddChoice::Add => e.rpm_adds.push(pkg.clone()),
                    AddChoice::Ignore => {
                        e.ignores.push(("rpm_ostree".to_string(), pkg.clone()))
                    }
                    AddChoice::Skip => {}
                }
            }
        }
        if !plan.system_drops.is_empty() {
            println!(
                "\n{}",
                ui::bold(
                    "Declared in this machine's own package lists, but not installed — \
                     or installed only as another package's dependency:"
                )
            );
            for (pm, pkg) in &plan.system_drops {
                if !prompt_yes(&format!("  keep `{pkg}` in [[machine]].{}?", pm.name())) {
                    e.system_drops.push((*pm, pkg.clone()));
                }
            }
        }
        if !plan.system_adds.is_empty() {
            println!(
                "\n{}",
                ui::bold("Installed by name since temper's baseline, and not in the spec:")
            );
            for (pm, pkg) in &plan.system_adds {
                match prompt_add(&format!("{} {pkg}", pm.name()), true) {
                    AddChoice::Add => e.system_adds.push((*pm, pkg.clone())),
                    AddChoice::Ignore => {
                        e.ignores.push((pm.name().to_string(), pkg.clone()))
                    }
                    AddChoice::Skip => {}
                }
            }
        }

        // The loose-list twin of the Brewfile drops above: same question, same
        // default, different file.
        if !plan.package_drops.is_empty() {
            println!(
                "\n{}",
                ui::bold("Declared in this machine's `packages` but not installed:")
            );
            for token in &plan.package_drops {
                if !prompt_yes(&format!("  keep `{token}` in [[machine]].packages?")) {
                    e.package_drops.push(token.clone());
                }
            }
        }

        // Declared by THIS machine but not installed → keep/drop, default KEEP
        // (the `drops`/`trust_drops` shape). Keeping lets the next converge
        // reinstall it; dropping says "I removed this on purpose" — which had no
        // verb at all before, so an extension absorbed once could never be
        // un-absorbed and every `install` put it back.
        if !plan.gext_drops.is_empty() {
            println!(
                "\n{}",
                ui::bold("Declared for this machine but not installed:")
            );
            for uuid in &plan.gext_drops {
                if !prompt_yes(&format!("  keep `{uuid}` in [[machine]].extensions?")) {
                    e.gext_drops.push(uuid.clone());
                }
            }
        }

        // An extension the machine has switched on or off against what its own
        // declaration says. The absorb is an edit to that declaration, so it is
        // offered only where the machine owns it — a bundle's list is shared,
        // and `drift` says so for those rather than offering anything here.
        if !plan.gext_enable_flips.is_empty() {
            println!(
                "\n{}",
                ui::bold("GNOME extensions switched against their declaration:")
            );
            for (uuid, enabled) in &plan.gext_enable_flips {
                let is = if *enabled { "enabled" } else { "disabled" };
                let says = if *enabled { "disabled" } else { "enabled" };
                if prompt_yes(&format!(
                    "  `{uuid}` is {is}, the spec says {says} — record {is}?"
                )) {
                    e.gext_flips.push((uuid.clone(), *enabled));
                }
            }
        }

        // Installed GNOME extensions no bundle or machine declares → add to THIS
        // machine's `extensions` (default SKIP, like every other extra).
        if !plan.gext_adds.is_empty() {
            println!(
                "\n{}",
                ui::bold("Installed GNOME extensions not in the spec:")
            );
            println!(
                "{}",
                ui::dim(
                    "  adding one declares it for THIS machine only — a bundle's list is shared."
                )
            );
            for uuid in &plan.gext_adds {
                match prompt_add(uuid, true) {
                    AddChoice::Add => e.gext.push(uuid.clone()),
                    AddChoice::Ignore => e.ignores
                        .push(("gnome_extensions".to_string(), uuid.clone())),
                    AddChoice::Skip => {}
                }
            }
        }

    // Desktop keys → per SECTION, because that is the unit dconf itself defines.
        // For a snapshot rooted at a narrow subtree (`…/shell/extensions/`) each
        // section is one extension, so this is a per-extension ask without temper
        // knowing what an extension is. A one-key section (`enabled-extensions`) is
        // a single prompt, not a section prompt plus a key prompt.
        for (i, dp) in plan.dconf.iter().enumerate() {
            println!(
                "\n{} {}",
                ui::bold("Desktop keys that differ —"),
                ui::bold(&dp.name)
            );
            let mut picked: Vec<dconf::KeyDiff> = Vec::new();
            for (section, diffs) in &dp.sections {
                let label = if section.is_empty() { "/" } else { section };
                // `absorb` takes the machine's value; a key the machine no longer
                // sets can only be absorbed by DROPPING it from the snapshot.
                let verb = |d: &dconf::KeyDiff| {
                    if d.live.is_some() {
                        "absorb"
                    } else {
                        "drop from the snapshot"
                    }
                };
                if diffs.len() == 1 {
                    let d = &diffs[0];
                    println!(
                        "\n  {}  {}",
                        ui::bold(&dconf::key_id(section, &d.key)),
                        ui::dim(&dconf::describe(d))
                    );
                    if prompt_no(&format!("  {}?", verb(d))) {
                        picked.push(d.clone());
                    }
                    continue;
                }
                println!(
                    "\n  {} {}",
                    ui::bold(label),
                    ui::dim(&format!("({} keys differ)", diffs.len()))
                );
                for d in diffs {
                    println!("    {:<26} {}", d.key, ui::dim(&dconf::describe(d)));
                }
                match prompt_section() {
                    SectionChoice::All => picked.extend(diffs.iter().cloned()),
                    SectionChoice::PerKey => {
                        for d in diffs {
                            if prompt_no(&format!("    {} `{}`?", verb(d), d.key)) {
                                picked.push(d.clone());
                            }
                        }
                    }
                    SectionChoice::Skip => {}
                }
            }
            if !picked.is_empty() {
                e.dconf.push((i, picked));
            }
        }
    }

    // A fleet write is never silent: `--include-trust` changes every machine in
    // the fleet, so say so rather than folding it into the count.
    let report_fleet_trust = || {
        if fleet_trust_writes == 0 || json {
            return;
        }
        println!(
            "\n{} {}",
            ui::yellow(ui::g_warn()),
            ui::bold(&format!(
                "{fleet_trust_writes} tap(s) also recorded in the FLEET [brew].trust — \
                 this changes every machine"
            ))
        );
    };

    if e.is_empty()
    {
        if json {
            emit(serde_json::json!({
                "machine": m.name, "applied": false,
                "added": 0, "dropped": 0, "ignored": 0, "dconf_keys": 0,
                "fleet_trust_writes": fleet_trust_writes,
            }));
        } else {
            println!("\nNothing selected — nothing changed.");
            report_fleet_trust();
        }
        return Ok(());
    }

    // Preview — human-only; --json reports the same facts as one document.
    if !json {
        // Preview.
        let bf_label = plan.brewfile_rel.clone().unwrap_or_default();
        println!("\n{}", ui::bold("Proposed changes"));
        for t in &e.adds {
            println!(
                "  {} {}  {}",
                ui::green("+"),
                t,
                ui::dim(&format!("{} {bf_label}", ui::g_arrow()))
            );
        }
        for d in &e.drops {
            println!(
                "  {} {}  {}",
                ui::red("-"),
                d.trim(),
                ui::dim(&format!("{} {bf_label}", ui::g_arrow()))
            );
        }
        for (list, value) in &e.ignores {
            println!(
                "  {} {} {}  {}",
                ui::yellow("~"),
                list,
                value,
                ui::dim(&format!(
                    "{} [machine.ignore].{list} in temper.toml",
                    ui::g_arrow()
                ))
            );
        }
        for tap in &e.trust_adds {
            println!(
                "  {} trust {}  {}",
                ui::green("+"),
                tap,
                ui::dim(&format!("{} [brew].trust in temper.toml", ui::g_arrow()))
            );
        }
        for tap in &e.trust_drops {
            println!(
                "  {} trust {}  {}",
                ui::red("-"),
                tap,
                ui::dim(&format!("{} [brew].trust in temper.toml", ui::g_arrow()))
            );
        }
        for tap in &e.tap_ignores {
            println!(
                "  {} trust {}  {}",
                ui::yellow("~"),
                tap,
                ui::dim(&format!("{} [ignore].tap in temper.toml", ui::g_arrow()))
            );
        }
        for uuid in &e.gext {
            println!(
                "  {} extension {}  {}",
                ui::green("+"),
                uuid,
                ui::dim(&format!("{} [[machine]].extensions in temper.toml", ui::g_arrow()))
            );
        }
        for t in &e.remote_adds {
            println!(
                "  {} remote {}  {}",
                ui::green("+"),
                t,
                ui::dim(&format!("{} [[machine]].flatpak_remotes", ui::g_arrow()))
            );
        }
        for t in &e.remote_drops {
            println!(
                "  {} remote {}  {}",
                ui::red("-"),
                t,
                ui::dim(&format!("{} [[machine]].flatpak_remotes", ui::g_arrow()))
            );
        }
        for pkg in &e.rpm_adds {
            println!(
                "  {} rpm-ostree {}  {}",
                ui::green("+"),
                pkg,
                ui::dim(&format!("{} [[machine]].rpm_ostree in temper.toml", ui::g_arrow()))
            );
        }
        for pkg in &e.rpm_drops {
            println!(
                "  {} rpm-ostree {}  {}",
                ui::red("-"),
                pkg,
                ui::dim(&format!("{} [[machine]].rpm_ostree in temper.toml", ui::g_arrow()))
            );
        }
        for (pm, pkg) in &e.system_adds {
            println!(
                "  {} {} {}  {}",
                ui::green("+"),
                pm.name(),
                pkg,
                ui::dim(&format!("{} [[machine]].{} in temper.toml", ui::g_arrow(), pm.name()))
            );
        }
        for (pm, pkg) in &e.system_drops {
            println!(
                "  {} {} {}  {}",
                ui::red("-"),
                pm.name(),
                pkg,
                ui::dim(&format!("{} [[machine]].{} in temper.toml", ui::g_arrow(), pm.name()))
            );
        }
        for token in &e.package_drops {
            println!(
                "  {} {}  {}",
                ui::red("-"),
                token,
                ui::dim(&format!("{} [[machine]].packages in temper.toml", ui::g_arrow()))
            );
        }
        for (uuid, enabled) in &e.gext_flips {
            println!(
                "  {} extension {} enabled={}  {}",
                ui::green("+"),
                uuid,
                enabled,
                ui::dim(&format!("{} [[machine]].gnome_extensions in temper.toml", ui::g_arrow()))
            );
        }
        for uuid in &e.gext_drops {
            println!(
                "  {} extension {}  {}",
                ui::red("-"),
                uuid,
                ui::dim(&format!("{} [[machine]].extensions in temper.toml", ui::g_arrow()))
            );
        }
        // Grouped by section, because a flat list buries the thing you most need
        // to see: `--csw` removing thirty keys under one extension looked
        // identical to thirty unrelated lines. Small sections still list every
        // key; larger ones collapse to counts so a big removal is legible.
        for (i, picked) in &e.dconf {
            let dp = &plan.dconf[*i];
            for (section, keys) in dconf::group_by_section(picked) {
                let label = if section.is_empty() { "/" } else { &section };
                let removed = keys.iter().filter(|d| d.live.is_none()).count();
                let set = keys.len() - removed;
                if keys.len() <= 3 {
                    for d in &keys {
                        let (mark, verb) = match d.live {
                            Some(_) => (ui::green("+"), "set"),
                            None => (ui::red("-"), "remove"),
                        };
                        println!(
                            "  {} {} {}  {}",
                            mark,
                            verb,
                            dconf::key_id(&d.section, &d.key),
                            ui::dim(&format!("{} {}", ui::g_arrow(), dp.file_rel))
                        );
                    }
                    continue;
                }
                let mut parts = Vec::new();
                if removed > 0 {
                    parts.push(ui::red(&format!("{removed} removed")));
                }
                if set > 0 {
                    parts.push(ui::green(&format!("{set} set")));
                }
                println!(
                    "  {} {}  {}  {}",
                    ui::yellow("~"),
                    ui::bold(label),
                    parts.join(", "),
                    ui::dim(&format!("{} {}", ui::g_arrow(), dp.file_rel))
                );
            }
        }

    }

    report_fleet_trust();

    // The per-item prompts WERE the review step, so `--current-state-wins` still
    // confirms once — otherwise a bulk write lands in the spec unreviewed.
    // `--yes` waives that one confirm.
    if !yes && !prompt_no("\napply these changes?") {
        println!("aborted — nothing changed.");
        return Ok(());
    }

    // Through the journal, so `temper undo` reverts a reconcile like any run.
    reconcile::write(&home, &m.name, &plan, &e, include_trust)?;
    let keys: usize = e.dconf.iter().map(|(_, p)| p.len()).sum();
    let added = e.adds.len()
        + e.trust_adds.len()
        + e.gext.len()
        + e.rpm_adds.len()
        + e.system_adds.len()
        + e.gext_flips.len();
    let dropped = e.drops.len()
        + e.trust_drops.len()
        + e.gext_drops.len()
        + e.package_drops.len()
        + e.rpm_drops.len()
        + e.system_drops.len()
        + e.remote_drops.len();
    let ignored = e.ignores.len() + e.tap_ignores.len();
    if json {
        // Only reachable via --current-state-wins --yes (nothing prompted).
        emit(serde_json::json!({
            "machine": m.name, "applied": true,
            "added": added, "dropped": dropped, "ignored": ignored,
            "dconf_keys": keys,
            "fleet_trust_writes": fleet_trust_writes,
        }));
        let gc = manifest::effective_git(&ft.git, &m.git);
        let msg = format!(
            "reconcile {}: +{} -{} ~{} dconf:{}",
            m.name, added, dropped, ignored, keys
        );
        after_repo_change(&home, &gc, &msg);
        return Ok(());
    }
    let keys_note = if keys > 0 {
        format!(", {keys} desktop key(s) captured")
    } else {
        String::new()
    };
    println!(
        "{} reconcile {}: {} added, {} dropped, {} ignored{}.",
        ui::green(ui::g_ok()),
        m.name,
        added,
        dropped,
        ignored,
        keys_note
    );
    let gc = manifest::effective_git(&ft.git, &m.git);
    let msg = format!(
        "reconcile {}: +{} -{} ~{} dconf:{}",
        m.name, added, dropped, ignored, keys
    );
    after_repo_change(&home, &gc, &msg);
    Ok(())
}

/// Load dconf snapshots back into live dconf. Confirm-gated (clobbers live
/// desktop state); `--yes` or `--json` skips the prompt, `--dry-run` touches
/// nothing. Journaled, so `temper undo` reverts it.
fn cmd_restore(machine: Option<String>, yes: bool, dry_run: bool, json: bool) -> Result<()> {
    let home = find_home_pulling()?;
    let ft = load_fleet(&home)?;
    let m = machine::resolve(&ft, machine.as_deref())?;
    let gc = manifest::effective_git(&ft.git, &m.git);
    // Inner body has several early returns; the closure lets the dirty-spec nudge
    // fire once on every one of them (below), regardless of which path we take.
    let result = (|| -> Result<()> {
        // As with snapshot: an extension's `settings` snapshot is restorable
        // even on a machine that declares no `[[machine.dconf]]` of its own.
        if temper_core::dconf::all_snapshots(&home, &m)?.is_empty() {
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "machine": m.name, "restored": [] })
                );
            } else {
                println!(
                    "restore {}: no dconf snapshots declared for this machine.",
                    m.name
                );
            }
            return Ok(());
        }

        if !yes && !json && !dry_run {
            println!(
                "{}",
                ui::bold(&format!(
                    "restore {} — loads snapshots into LIVE dconf:",
                    m.name
                ))
            );
            // Everything that will actually load — an extension's own settings
            // subtree included. Previewing only `m.dconf` under-reported what
            // the confirm was about to clobber.
            for snap in temper_core::dconf::all_snapshots(&home, &m)? {
                println!("  {} {}  {}", ui::cyan(ui::g_arrow()), snap.path, ui::dim(&snap.file));
            }
            println!(
                "{}",
                ui::yellow("This overwrites live desktop tweaks under those paths.")
            );
            println!("{}", ui::dim("`temper undo` reverts it."));
            if !prompt_no("apply?") {
                println!("aborted — nothing changed.");
                return Ok(());
            }
        }

        let loaded = plan::run_restore(&home, &m, dry_run)?;
        let paths: Vec<String> = loaded.iter().map(|p| p.display().to_string()).collect();
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "machine": m.name, "dry_run": dry_run, "restored": paths
                })
            );
        } else if dry_run {
            println!("restore {} (dry run) — would load:", m.name);
            // `paths` comes back from `all_snapshots`, so zipping it against
            // `m.dconf` mislabelled every row once an extension contributed one.
            for (snap, p) in temper_core::dconf::all_snapshots(&home, &m)?.iter().zip(&paths) {
                println!("  {} {}  {}", ui::cyan(ui::g_arrow()), snap.path, ui::dim(p));
            }
        } else {
            println!(
                "{} restore {}: loaded {} snapshot(s).",
                ui::green(ui::g_ok()),
                m.name,
                paths.len()
            );
        }
        Ok(())
    })();
    remind_if_dirty(&home, &gc);
    result
}

enum AddChoice {
    Add,
    Ignore,
    Skip,
}

/// Read a reply from stdin (flushing the prompt first), trimmed + lowercased.
fn read_reply() -> String {
    use std::io::Write;
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    s.trim().to_lowercase()
}

/// Like `read_reply` but case-preserving — for pasted paths, which are
/// case-sensitive and must not be lowercased.
fn read_line_raw() -> String {
    use std::io::Write;
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    s.trim().to_string()
}

/// `[Y/n]` — default yes.
fn prompt_yes(msg: &str) -> bool {
    print!("{msg} [Y/n] ");
    !read_reply().starts_with('n')
}

/// `[y/N]` — default no.
/// temper started as root through `sudo` (or `doas`): say what that changes, and
/// run only if the user agrees.
///
/// temper works on the account it runs as — the files in its home, its Homebrew,
/// its undo record and package baseline — and asks for root by itself, one command
/// at a time, where a step needs it. As root it works on root's account instead,
/// or writes root-owned files into the user's home where sudo keeps HOME, and files
/// its record where the user's own `undo` and `drift` cannot see it. A real root
/// login is a different thing: nothing was elevated, so it is not stopped, and the
/// message says how to get one. Without a terminal there is no one to ask, so it
/// refuses unless `TEMPER_ALLOW_SUDO` is set — `--yes` is not an answer to this.
fn sudo_guard(user: &str, json: bool) -> Result<()> {
    let home = std::env::var("HOME").unwrap_or_default();
    let roots_home = home == "/root" || home.starts_with("/root/") || home.starts_with("/var/root");
    let account = if roots_home {
        format!("it configures root's account ({home}), not {user}'s")
    } else {
        format!("the files it writes into {home} belong to root, and {user} cannot edit them")
    };
    eprintln!("{} temper is running as root through sudo.", ui::yellow(ui::g_warn()));
    eprintln!(
        "  temper works on the account it runs as, and asks for root by itself, one command at a time, where a step needs it. Run as root:"
    );
    eprintln!("    · {account};");
    eprintln!(
        "    · its undo record and package baseline go to {}, where `temper undo` and `temper drift` run as {user} do not look;",
        journal::state_root().display()
    );
    eprintln!("    · Homebrew refuses to run as root, so its package steps fail.");
    eprintln!("  Run it as {user}, without sudo. To work on root's own account, log in as root (`su -`) and run it there.");
    if std::env::var_os("TEMPER_ALLOW_SUDO").is_some() {
        eprintln!("  TEMPER_ALLOW_SUDO is set: running as root.");
        return Ok(());
    }
    if json || !io::stdin().is_terminal() {
        anyhow::bail!("not run: temper refuses to run as root through sudo without a terminal to ask on — set TEMPER_ALLOW_SUDO=1 to run anyway");
    }
    eprint!("Run as root anyway? [y/N] ");
    if read_reply().starts_with('y') {
        Ok(())
    } else {
        anyhow::bail!("not run — run it as {user}, without sudo")
    }
}

fn prompt_no(msg: &str) -> bool {
    print!("{msg} [y/N] ");
    read_reply().starts_with('y')
}

enum PruneChoice {
    All,
    Each,
    Abort,
}

/// `[y/N/c]` — default no, `c` asks about each item. The whole plan stays one
/// keystroke; choosing is the escape, as `k` is for a dconf section.
fn prompt_prune(msg: &str) -> PruneChoice {
    print!("{msg} [y/N/c]  (c = choose per item) ");
    let r = read_reply();
    if r.starts_with('y') {
        PruneChoice::All
    } else if r.starts_with('c') {
        PruneChoice::Each
    } else {
        PruneChoice::Abort
    }
}

enum SectionChoice {
    All,
    PerKey,
    Skip,
}

/// `[y/N/k]` — default skip, `k` drills into the section's individual keys.
/// Sections are the unit dconf itself defines, so this is the natural grain:
/// one prompt per extension / per settings group, with per-key as the escape.
fn prompt_section() -> SectionChoice {
    print!("  absorb this whole section? [y/N/k]  (k = choose per key) ");
    let r = read_reply();
    if r.starts_with('y') {
        SectionChoice::All
    } else if r.starts_with('k') {
        SectionChoice::PerKey
    } else {
        SectionChoice::Skip
    }
}

/// `[y/N]` (or `[y/N/i]` for flatpak) — default skip.
fn prompt_add(token: &str, flatpak: bool) -> AddChoice {
    if flatpak {
        print!("  add `{token}`? [y/N/i]  (i = add to [ignore]) ");
        let r = read_reply();
        if r.starts_with('y') {
            AddChoice::Add
        } else if r.starts_with('i') {
            AddChoice::Ignore
        } else {
            AddChoice::Skip
        }
    } else {
        print!("  add `{token}`? [y/N] ");
        if read_reply().starts_with('y') {
            AddChoice::Add
        } else {
            AddChoice::Skip
        }
    }
}

fn cmd_undo(run: Option<String>, list: bool, dry_run: bool, json: bool) -> Result<()> {
    if list {
        let runs = journal::list_runs()?;
        if json {
            println!("{}", serde_json::json!({ "runs": runs }));
        } else if runs.is_empty() {
            println!("undo: no revertible runs");
        } else {
            println!("revertible runs (newest first):");
            for r in &runs {
                println!("  {r}");
            }
        }
        return Ok(());
    }
    let (reverted, skipped) = journal::undo(run.as_deref(), dry_run)?;
    // `undo` writes folder files — it reverts `temper.toml`, a Brewfile, a dconf
    // snapshot — so it owes the same git hook every other folder-writing verb
    // fires. Without it a git-backed home was left silently dirty by the one
    // command whose whole job is putting things back, which is worst exactly
    // when it matters: the run being reverted may already have been committed
    // and pushed, so the repair sat uncommitted while the damage was upstream.
    // Best-effort and quiet on failure: a folder that can't be resolved must not
    // turn a successful revert into an error.
    if !dry_run && reverted > 0 {
        if let Ok(home) = discovery::find_home() {
            if let Ok(ft) = load_fleet(&home) {
                let gc = match machine::resolve(&ft, None) {
                    Ok(m) => manifest::effective_git(&ft.git, &m.git),
                    Err(_) => manifest::effective_git(&ft.git, &None),
                };
                after_repo_change(&home, &gc, &format!("undo: revert {reverted} change(s)"));
            }
        }
    }
    if json {
        println!(
            "{}",
            serde_json::json!({ "reverted": reverted, "skipped": skipped, "dry_run": dry_run })
        );
    } else {
        let suffix = if dry_run { " (dry-run)" } else { "" };
        println!("undo: reverted {reverted}, skipped {skipped}{suffix}");
    }
    Ok(())
}

/// The self-contained guide printed by `--llm`: command reference rendered from
/// clap, then the architecture + principles docs embedded at compile time.
fn llm_guide() -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "temper {} — {}\n\nThe same reference as `man temper`, laid out plainly \
         for LLM reading.\n\n",
        env!("CARGO_PKG_VERSION"),
        REPO_URL
    ));

    // A map first. At ~3,800 lines a reader arriving cold cannot tell which
    // section answers their question, and the two that are authoritative — the
    // clap-rendered reference and the schema — are worth naming as such up front.
    out.push_str(
        "=== WHAT IS IN THIS GUIDE ===\n\n\
Listed in the order they appear. The first four run and author a folder; the rest is why.\n\n\
  README ............ what temper is, and the shape of a folder\n\
  COMMAND REFERENCE . every verb and flag, rendered from the CLI so it cannot drift\n\
  WORKFLOWS ......... the day-to-day loops, and which verb to reach for\n\
  MANIFEST SCHEMA ... authoritative field list; an unknown field is a parse error\n\
  PATTERNS .......... which primitive fits which problem shape, and the anti-patterns\n\
  ARCHITECTURE ...... the model behind the schema\n\
  PRINCIPLES ........ the guardrails, and the defects that earned them\n\
  ROADMAP ........... what is NOT built, so a gap is not mistaken for a bug\n\n",
    );

    out.push_str("\n\n=== README (what temper is, and the shape of a folder) ===\n\n");
    out.push_str(include_str!("../../../README.md"));

    out.push_str("\n\n=== COMMAND REFERENCE ===\n\n");
    let mut cmd = Cli::command();
    out.push_str(&cmd.render_long_help().to_string());
    for sub in cmd.get_subcommands_mut() {
        if sub.is_hide_set() {
            continue;
        }
        out.push_str(&format!("\n--- temper {} ---\n", sub.get_name()));
        out.push_str(&sub.render_long_help().to_string());
    }

    // Authoritative, matches-the-parser content first, so an agent can both
    // OPERATE (command reference) and AUTHOR (schema) a temper folder.
    out.push_str("\n\n=== WORKFLOWS (how to OPERATE temper — the day-to-day loops) ===\n\n");
    out.push_str(include_str!("../../../WORKFLOWS.md"));
    out.push_str("\n\n=== MANIFEST SCHEMA (authoritative — matches the parser; unknown fields error) ===\n\n");
    out.push_str(include_str!("../../../SPEC.md"));
    out.push_str("\n\n=== PATTERNS (how to COMPOSE primitives for common problem shapes) ===\n\n");
    out.push_str(include_str!("../../../PATTERNS.md"));
    // The model behind the schema: where a declaration may live, what may touch
    // it, and which cells of the feature matrix are filled. `SPEC.md` above stays
    // the parser-of-record where the two could ever disagree.
    out.push_str("\n\n=== ARCHITECTURE (the model — scopes, primitives, lifecycle, and what each feature supports) ===\n\n");
    out.push_str(include_str!("../../../ARCHITECTURE.md"));
    out.push_str("\n\n=== PRINCIPLES (the guardrails, and the defects that earned them) ===\n\n");
    out.push_str(include_str!("../../../PRINCIPLES.md"));
    // What is deliberately NOT built, and the known gaps in what is. An agent
    // authoring a folder needs this as much as the schema: without it, a feature
    // that scores ⚠ in the matrix reads as one that works.
    out.push_str("\n\n=== ROADMAP (deferred features + known gaps — what is NOT built) ===\n\n");
    out.push_str(include_str!("../../../ROADMAP.md"));
    out
}
