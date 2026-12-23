//! `settle` asks about each extra, writes what was kept into the spec, converges,
//! and prunes what was not agreed — leaving what was put off for later.
//!
//! brew is faked so this measures temper rather than the developer's machine:
//! the fake records what `bundle cleanup --force` was told may stay, which is
//! the half that decides what is removed.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

fn os() -> &'static str {
    if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    }
}

struct Env {
    home: TempDir,
    fake_home: TempDir,
    state: TempDir,
    bin: TempDir,
}

impl Env {
    /// A machine declaring `keeper` in its own Brewfile, with two formulae
    /// installed by hand: `trying-out` and `done-with`.
    fn new() -> Env {
        let e = Env {
            home: TempDir::new().unwrap(),
            fake_home: TempDir::new().unwrap(),
            state: TempDir::new().unwrap(),
            bin: TempDir::new().unwrap(),
        };
        fs::create_dir_all(e.home.path().join("brewfiles")).unwrap();
        fs::write(e.brewfile(), "brew \"keeper\"\n").unwrap();
        fs::write(
            e.home.path().join("temper.toml"),
            format!(
                "[[machine]]\nname = \"t\"\nos = \"{}\"\nbrewfile = \"brewfiles/t\"\n",
                os()
            ),
        )
        .unwrap();
        let bin = e.bin.path().join("brew");
        fs::write(
            &bin,
            format!(
                r#"#!/bin/sh
case "$1 $2" in
  "list --formula") echo keeper; echo trying-out; echo done-with ;;
  "trust --json")   echo '{{"taps":[]}}' ;;
  "bundle cleanup")
      case " $* " in
        *" --force "*)
            for a in "$@"; do [ -f "$a" ] && cp "$a" {seen}; done
            ;;
        *)
            # Lists what the file it was handed does not name, as brew does.
            for a in "$@"; do [ -f "$a" ] && f="$a"; done
            found=0
            for x in trying-out done-with; do
              grep -q "\"$x\"" "$f" || {{ [ $found = 0 ] && echo "Would uninstall formulae:"; echo $x; found=1; }}
            done
            exit $found
            ;;
      esac
      ;;
  *) : ;;
esac
exit 0
"#,
                seen = e.seen().display(),
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        e
    }

    fn brewfile(&self) -> PathBuf {
        self.home.path().join("brewfiles/t")
    }
    fn seen(&self) -> PathBuf {
        self.fake_home.path().join("cleanup-brewfile")
    }

    fn temper(&self) -> Command {
        let mut c = Command::cargo_bin("temper").unwrap();
        c.env("TEMPER_DIR", self.home.path())
            .env("HOME", self.fake_home.path())
            .env("TEMPER_STATE_DIR", self.state.path())
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.path().display()));
        c
    }

    /// The formulae brew was told may stay when it removed the rest.
    fn spared(&self) -> Vec<String> {
        read(&self.seen())
            .lines()
            .filter_map(|l| l.strip_prefix("brew \"").and_then(|r| r.split('"').next()))
            .map(String::from)
            .collect()
    }

    fn runs(&self) -> usize {
        fs::read_dir(self.state.path().join("runs"))
            .map(|d| d.count())
            .unwrap_or(0)
    }
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap_or_default()
}

/// The preview names every extra, says nobody answered, and changes nothing.
#[test]
fn the_json_preview_asks_and_changes_nothing() {
    let e = Env::new();
    let out = e.temper().args(["settle", "--json"]).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|err| panic!("{err}: {}", String::from_utf8_lossy(&out.stdout)));
    let qs = v["questions"].as_array().unwrap();
    let items: Vec<&str> = qs.iter().map(|q| q["item"].as_str().unwrap()).collect();
    assert_eq!(items, vec!["brew trying-out", "brew done-with"], "{v}");
    for q in qs {
        assert_eq!(q["answer"], "remove", "an unanswered extra defaults to no: {v}");
        assert_eq!(q["answered"], false, "{v}");
        assert_eq!(q["declare"], "brewfiles/t", "yes writes the machine's Brewfile: {v}");
    }
    assert_eq!(v["applied"], false);
    assert_eq!(read(&e.brewfile()), "brew \"keeper\"\n");
    assert!(!e.seen().exists(), "a preview ran the destructive cleanup");
}

/// y declares it, Enter removes it, and the run asks once more to confirm.
#[test]
fn yes_is_declared_and_enter_is_removed() {
    let e = Env::new();
    let out = e
        .temper()
        .arg("settle")
        .write_stdin("y\n\ny\n")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert!(
        stdout.contains("keep it? [y] yes, add it to the spec · [N] no, remove it · [l] decide later"),
        "{stdout}"
    );
    assert!(stdout.contains("not the removals"), "the plan says what undo cannot revert: {stdout}");
    assert!(read(&e.brewfile()).contains("brew \"trying-out\""), "{}", read(&e.brewfile()));
    assert!(!read(&e.brewfile()).contains("done-with"));
    let spared = e.spared();
    assert!(spared.contains(&"trying-out".to_string()), "{spared:?}");
    assert!(!spared.contains(&"done-with".to_string()), "{spared:?}");
    assert!(stdout.contains("1 added to the spec"), "{stdout}");
}

/// Later leaves it installed and out of the spec; `--yes` says no to the rest.
#[test]
fn later_is_left_in_place_and_written_nowhere() {
    let e = Env::new();
    e.temper()
        .args(["settle", "--yes", "--later", "trying-out"])
        .assert()
        .success();
    assert_eq!(read(&e.brewfile()), "brew \"keeper\"\n", "later writes nothing");
    let spared = e.spared();
    assert!(spared.contains(&"trying-out".to_string()), "{spared:?}");
    assert!(!spared.contains(&"done-with".to_string()), "{spared:?}");
}

/// Declining at the confirm changes nothing — not the spec, not the machine.
#[test]
fn no_at_the_confirm_changes_nothing() {
    let e = Env::new();
    let out = e
        .temper()
        .arg("settle")
        .write_stdin("y\n\nn\n")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("aborted — nothing changed"));
    assert_eq!(read(&e.brewfile()), "brew \"keeper\"\n");
    assert!(!e.seen().exists());
    assert_eq!(e.runs(), 0);
}

/// An answer that names no extra stops the run before anything happens.
#[test]
fn a_name_that_matches_nothing_is_an_error() {
    let e = Env::new();
    let out = e
        .temper()
        .args(["settle", "--yes", "--later", "tryingout"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("names no extra settle asks about"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!e.seen().exists(), "a typo must not remove what it was written to protect");
}

/// The spec edits and the converge are one run, so one `undo` reverts the edit.
#[test]
fn one_undo_reverts_the_spec_edits() {
    let e = Env::new();
    e.temper()
        .args(["settle", "--yes", "--add", "trying-out", "--later", "done-with"])
        .assert()
        .success();
    assert!(read(&e.brewfile()).contains("trying-out"));
    assert_eq!(e.runs(), 1, "settle journals as one run");
    e.temper().arg("undo").assert().success();
    assert_eq!(read(&e.brewfile()), "brew \"keeper\"\n", "undo reverts the Brewfile edit");
}

/// drift's Next steps lead with settle when there are extras.
#[test]
fn drift_names_settle_for_extras() {
    let e = Env::new();
    let out = e.temper().args(["drift", "--json"]).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let cmds: Vec<&str> = v["remediation"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["command"].as_str().unwrap())
        .collect();
    assert_eq!(cmds.first(), Some(&"temper settle"), "{cmds:?}");
}
