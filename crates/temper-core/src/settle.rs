//! `settle`: agree on the spec, then hold the machine to it (Principle #14).
//!
//! The spec is the agreement. An extra — installed here, declared nowhere — is
//! something nobody has agreed to yet, so `settle` asks about each one: keep it
//! (declare it on this machine), not keep it (the run's prune removes it), or
//! decide later (left in place this run, asked again next time). Then it
//! converges as `install` does and prunes everything not agreed.
//!
//! Nothing here is a new kind of state. The questions are the prune plan's
//! choices, paired with the reconcile plan's add candidates for the same item;
//! "yes" is a reconcile write, "later" is prune's run-scoped keep, and "no" is
//! what prune was going to do anyway.

use anyhow::{bail, Result};

use crate::packages::{Manager, Pkg};
use crate::plan::PrunePlan;
use crate::reconcile::{Edits, ReconcilePlan};
use crate::syspkg::SysPm;

/// Where a "yes" is declared: always this machine's own spec, never a bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Declare {
    /// A Brewfile line — the index into `ReconcilePlan::adds`.
    Brewfile(usize),
    Trust(String),
    Extension(String),
    /// A flatpak remote, by name. Declaring one needs its url, which only the
    /// live remote list has; the caller reads it.
    Remote(String),
    Rpm(String),
    System(SysPm, String),
}

impl Declare {
    /// The file and list a "yes" writes, as the plan names it.
    pub fn target(&self, rec: &ReconcilePlan) -> String {
        match self {
            Declare::Brewfile(_) => rec.brewfile_rel.clone().unwrap_or_default(),
            Declare::Trust(_) => "[[machine]].brew_trust".into(),
            Declare::Extension(_) => "[[machine]].gnome_extensions".into(),
            Declare::Remote(_) => "[[machine]].flatpak_remotes".into(),
            Declare::Rpm(_) => "[[machine]].rpm_ostree".into(),
            Declare::System(pm, _) => format!("[[machine]].{}", pm.name()),
        }
    }

    /// The entry as it lands in the spec.
    pub fn entry(&self, rec: &ReconcilePlan) -> String {
        match self {
            Declare::Brewfile(i) => rec.adds[*i].token.clone(),
            Declare::Trust(s) | Declare::Extension(s) | Declare::Remote(s) | Declare::Rpm(s) => {
                s.clone()
            }
            Declare::System(_, p) => p.clone(),
        }
    }
}

/// One extra to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The prune plan's list and item: what "no" acts on, and what `--later`
    /// and `--add` are matched against.
    pub list: &'static str,
    pub item: String,
    /// How a "yes" is recorded — `None` where this machine has nowhere to
    /// declare it (no `brewfile`, say), so the question offers no and later only.
    pub declare: Option<Declare>,
}

impl Question {
    /// What "no" does, as the question says it.
    pub fn no_does(&self) -> &'static str {
        match self.list {
            "demote" => "mark it as a dependency",
            "untrust" => "untrust it",
            _ => "remove it",
        }
    }

    /// Whether a `--add`/`--later` argument names this question.
    pub fn named_by(&self, arg: &str) -> bool {
        PrunePlan::named_by(self.list, &self.item, arg)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Declare it on this machine.
    Add,
    /// Not agreed: the run's prune acts on it.
    Remove,
    /// Leave it in place this run; it is asked about again next time.
    Later,
}

impl Answer {
    pub fn as_str(self) -> &'static str {
        match self {
            Answer::Add => "add",
            Answer::Remove => "remove",
            Answer::Later => "later",
        }
    }
}

/// The prune lists whose items are extras — something on the machine nobody
/// declared. Residue and retired paths are not: the spec already says they go,
/// so they are agreed removals, shown in the plan and never asked about. The
/// consequence lists (freed dependencies, autoremove, keys) follow from the rest.
const ASKED: &[&str] = &[
    "packages",
    "demote",
    "untrust",
    "extensions",
    "rpm_ostree",
    "dnf",
    "apt",
    "pacman",
    "flatpak_remotes",
];

/// The prune lists the spec already decided: a file a dropped step left, a
/// retired path. Removed without a question — and listed in the plan.
const AGREED: &[&str] = &["residue", "retired"];

fn brew_family(mgr: &str) -> bool {
    matches!(mgr, "brew" | "cask" | "tap")
}

/// The reconcile candidate for a package prune names as `<mgr> <name>`.
///
/// brew's prune names a formula by its short name and reconcile by its full
/// one (`user/tap/foo`), and a formula prune classifies as `brew` may resolve to
/// a cask — so within brew's family a match is the same name, or the full name
/// ending in it. Every other manager matches on the value its ignore list
/// holds, which for mas is the numeric id prune uses, not the app's name.
fn brewfile_index(rec: &ReconcilePlan, mgr: &str, name: &str) -> Option<usize> {
    rec.adds.iter().position(|a| {
        if brew_family(mgr) {
            matches!(a.manager, Manager::Brew | Manager::Cask | Manager::Tap)
                && (a.ignore_value == name
                    || a.ignore_value.rsplit('/').next() == Some(name))
        } else {
            a.ignore_key == mgr && a.ignore_value == name
        }
    })
}

/// The extras to ask about, in the prune plan's order.
pub fn questions(prune: &PrunePlan, rec: &ReconcilePlan, retired: &[Pkg]) -> Vec<Question> {
    let system = |pm: &str, p: &str| {
        rec.system_adds
            .iter()
            .find(|(q, n)| q.name() == pm && n == p)
            .map(|(q, n)| Declare::System(*q, n.clone()))
    };
    let mut out = Vec::new();
    // `choices()` already leaves out the consequence lists. Anything not agreed
    // is asked about — so a list nobody classified gets a question rather than
    // a silent removal; the test over `PrunePlan::LISTS` makes it a decision.
    for (list, item) in prune.choices() {
        if AGREED.contains(&list) {
            continue;
        }
        debug_assert!(ASKED.contains(&list), "unclassified prune list `{list}`");
        let declare = match list {
            "packages" | "demote" => {
                let Some((mgr, name)) = item.split_once(' ') else {
                    continue;
                };
                // A retired package is in prune's list because the spec says it
                // must go — agreed, not an extra.
                if list == "packages"
                    && retired
                        .iter()
                        .any(|p| p.manager.as_str() == mgr && p.match_name() == name)
                {
                    continue;
                }
                if brew_family(mgr) || Manager::ALL.iter().any(|m| m.as_str() == mgr) {
                    brewfile_index(rec, mgr, name).map(Declare::Brewfile)
                } else {
                    system(mgr, name)
                }
            }
            "untrust" => rec
                .trust_adds
                .contains(&item)
                .then(|| Declare::Trust(item.clone())),
            "extensions" => rec
                .gext_adds
                .contains(&item)
                .then(|| Declare::Extension(item.clone())),
            "rpm_ostree" => rec.rpm_adds.contains(&item).then(|| Declare::Rpm(item.clone())),
            "flatpak_remotes" => rec
                .remote_adds
                .contains(&item)
                .then(|| Declare::Remote(item.clone())),
            pm => system(pm, &item),
        };
        out.push(Question { list, item, declare });
    }
    out
}

/// Answers given on the command line, matched against the questions. A name
/// that matches nothing is an error, as `prune --later` treats one: `--later
/// jqq --yes` would otherwise remove the `jq` it was written to protect.
pub fn preanswer(
    questions: &[Question],
    add: &[String],
    later: &[String],
) -> Result<Vec<Option<Answer>>> {
    let mut out = vec![None; questions.len()];
    for (flag, args, answer) in [("--add", add, Answer::Add), ("--later", later, Answer::Later)] {
        for arg in args {
            let hits: Vec<usize> = (0..questions.len())
                .filter(|&i| questions[i].named_by(arg))
                .collect();
            if hits.is_empty() {
                bail!(
                    "{flag} {arg} names no extra settle asks about — nothing was changed; \
                     `temper settle --dry-run` lists them"
                );
            }
            for i in hits {
                if answer == Answer::Add && questions[i].declare.is_none() {
                    bail!(
                        "{flag} {arg}: this machine has nowhere to declare it — {} — \
                         nothing was changed",
                        why_not_declarable(&questions[i])
                    );
                }
                match out[i] {
                    Some(prev) if prev != answer => bail!(
                        "{arg} is named by both --add and --later — nothing was changed"
                    ),
                    _ => out[i] = Some(answer),
                }
            }
        }
    }
    Ok(out)
}

/// Why a question has no "yes", said where the question is asked.
pub fn why_not_declarable(q: &Question) -> &'static str {
    match q.list {
        "packages" | "demote"
            if q.item
                .split_once(' ')
                .is_some_and(|(m, _)| brew_family(m) || Manager::ALL.iter().any(|x| x.as_str() == m)) =>
        {
            "it declares no `brewfile` to add it to"
        }
        _ => "no list of this machine's own takes it",
    }
}

/// What `prune` leaves in place this run: everything agreed to and everything
/// left for later, by the names prune's plan uses.
pub fn kept_from_prune(questions: &[Question], answers: &[Answer]) -> Vec<(&'static str, String)> {
    questions
        .iter()
        .zip(answers)
        .filter(|(_, a)| matches!(a, Answer::Add | Answer::Later))
        .map(|(q, _)| (q.list, q.item.clone()))
        .collect()
}

/// What is left for later, by the names prune's plan uses.
pub fn later(questions: &[Question], answers: &[Answer]) -> Vec<(&'static str, String)> {
    questions
        .iter()
        .zip(answers)
        .filter(|(_, a)| **a == Answer::Later)
        .map(|(q, _)| (q.list, q.item.clone()))
        .collect()
}

/// The spec edits the "yes" answers make. `remote_url` reads a remote's url
/// from the machine: a remote whose url cannot be read cannot be declared, and
/// is returned so the caller can say so and leave it for later.
pub fn edits(
    questions: &[Question],
    answers: &[Answer],
    rec: &ReconcilePlan,
    remote_url: impl Fn(&str) -> Option<String>,
) -> (Edits, Vec<usize>) {
    let mut e = Edits::default();
    let mut undeclarable = Vec::new();
    for (i, (q, a)) in questions.iter().zip(answers).enumerate() {
        if *a != Answer::Add {
            continue;
        }
        match &q.declare {
            Some(Declare::Brewfile(i)) => e.adds.push(rec.adds[*i].token.clone()),
            Some(Declare::Trust(t)) => e.trust_adds.push(t.clone()),
            Some(Declare::Extension(u)) => e.gext.push(u.clone()),
            Some(Declare::Remote(n)) => match remote_url(n) {
                Some(url) => e.remote_adds.push(format!("{n} {url}")),
                None => undeclarable.push(i),
            },
            Some(Declare::Rpm(p)) => e.rpm_adds.push(p.clone()),
            Some(Declare::System(pm, p)) => e.system_adds.push((*pm, p.clone())),
            None => undeclarable.push(i),
        }
    }
    (e, undeclarable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reconcile::AddItem;

    fn add(manager: Manager, value: &str) -> AddItem {
        AddItem {
            manager,
            name: value.into(),
            token: format!("{} \"{value}\"", manager.as_str()),
            ignore_key: manager.as_str(),
            ignore_value: value.into(),
        }
    }

    fn rec() -> ReconcilePlan {
        ReconcilePlan {
            brewfile_rel: Some("brewfiles/m".into()),
            adds: vec![
                add(Manager::Brew, "jq"),
                add(Manager::Brew, "user/tap/foo"),
                AddItem {
                    manager: Manager::Mas,
                    name: "Xcode".into(),
                    token: "mas \"Xcode\", id: 497799835".into(),
                    ignore_key: "mas",
                    ignore_value: "497799835".into(),
                },
            ],
            trust_adds: vec!["a/b".into()],
            gext_adds: vec!["x@y".into()],
            system_adds: vec![(SysPm::Apt, "cowsay".into())],
            ..Default::default()
        }
    }

    fn prune() -> PrunePlan {
        PrunePlan {
            packages: vec![
                (Manager::Brew, "jq".into()),
                (Manager::Brew, "foo".into()),
                (Manager::Mas, "497799835".into()),
                (Manager::Brew, "old".into()),
            ],
            untrust: vec!["a/b".into()],
            extensions: vec!["x@y".into()],
            system: vec![(SysPm::Apt, "cowsay".into())],
            dependencies: vec![("brew", "oniguruma".into())],
            demote: vec![("apt", "libfoo".into())],
            residue: vec!["/home/u/.old".into()],
            retired: vec!["/home/u/.gone".into()],
            ..Default::default()
        }
    }

    fn retired() -> Vec<Pkg> {
        vec![crate::packages::parse("brew \"old\"").unwrap()]
    }

    /// Every list prune can act on is asked about, already agreed, or a
    /// consequence of the others. A list in none of them would be removed by
    /// settle without a question — the one thing settle exists not to do.
    #[test]
    fn every_prune_list_is_asked_agreed_or_a_consequence() {
        for list in PrunePlan::LISTS {
            let homes = [ASKED.contains(list), AGREED.contains(list), PrunePlan::CONSEQUENCES.contains(list)];
            assert_eq!(
                homes.iter().filter(|h| **h).count(),
                1,
                "prune list `{list}` must be in exactly one of settle's ASKED, AGREED or \
                 PrunePlan::CONSEQUENCES"
            );
        }
    }

    #[test]
    fn each_extra_is_asked_with_where_yes_writes() {
        let qs = questions(&prune(), &rec(), &retired());
        let by = |item: &str| qs.iter().find(|q| q.item == item).unwrap().declare.clone();
        assert_eq!(by("brew jq"), Some(Declare::Brewfile(0)));
        // brew prunes by short name, reconcile absorbs by full name.
        assert_eq!(by("brew foo"), Some(Declare::Brewfile(1)));
        // mas is matched on the id, not the app name.
        assert_eq!(by("mas 497799835"), Some(Declare::Brewfile(2)));
        assert_eq!(by("a/b"), Some(Declare::Trust("a/b".into())));
        assert_eq!(by("x@y"), Some(Declare::Extension("x@y".into())));
        assert_eq!(by("cowsay"), Some(Declare::System(SysPm::Apt, "cowsay".into())));
        // A demotion nothing can absorb still gets a question — no and later.
        assert_eq!(by("apt libfoo"), None);
    }

    #[test]
    fn what_the_spec_already_removes_is_not_asked() {
        let qs = questions(&prune(), &rec(), &retired());
        let items: Vec<&str> = qs.iter().map(|q| q.item.as_str()).collect();
        assert!(!items.contains(&"brew old"), "a retired package is agreed, not an extra");
        assert!(!items.iter().any(|i| i.contains(".old") || i.contains(".gone")));
        assert!(!items.iter().any(|i| i.contains("oniguruma")), "a freed dependency follows");
    }

    #[test]
    fn no_brewfile_means_no_yes_for_a_package() {
        let mut r = rec();
        r.brewfile_rel = None;
        r.adds.clear();
        let qs = questions(&prune(), &r, &[]);
        let jq = qs.iter().find(|q| q.item == "brew jq").unwrap();
        assert_eq!(jq.declare, None);
        assert_eq!(why_not_declarable(jq), "it declares no `brewfile` to add it to");
        let err = preanswer(&qs, &["jq".into()], &[]).unwrap_err().to_string();
        assert!(err.contains("nowhere to declare"), "{err}");
    }

    #[test]
    fn command_line_answers_must_name_a_question() {
        let qs = questions(&prune(), &rec(), &retired());
        let a = preanswer(&qs, &["jq".into()], &["tap a/b".into()]).unwrap();
        let idx = |item: &str| qs.iter().position(|q| q.item == item).unwrap();
        assert_eq!(a[idx("brew jq")], Some(Answer::Add));
        assert_eq!(a[idx("a/b")], Some(Answer::Later));
        assert_eq!(a[idx("x@y")], None);
        assert!(preanswer(&qs, &["jqq".into()], &[]).is_err());
        assert!(preanswer(&qs, &["jq".into()], &["jq".into()]).is_err());
    }

    #[test]
    fn yes_writes_the_machine_lists_and_prune_keeps_yes_and_later() {
        let r = rec();
        let qs = questions(&prune(), &r, &retired());
        let answers: Vec<Answer> = qs
            .iter()
            .map(|q| match q.item.as_str() {
                "brew jq" | "a/b" | "cowsay" => Answer::Add,
                "x@y" => Answer::Later,
                _ => Answer::Remove,
            })
            .collect();
        let (e, undeclarable) = edits(&qs, &answers, &r, |_| None);
        assert!(undeclarable.is_empty());
        assert_eq!(e.adds, vec!["brew \"jq\"".to_string()]);
        assert_eq!(e.trust_adds, vec!["a/b".to_string()]);
        assert_eq!(e.system_adds, vec![(SysPm::Apt, "cowsay".to_string())]);
        assert!(e.gext.is_empty(), "later writes nothing");
        let kept = kept_from_prune(&qs, &answers);
        assert_eq!(kept.len(), 4);
        assert_eq!(later(&qs, &answers), vec![("extensions", "x@y".to_string())]);
    }

    #[test]
    fn a_remote_without_a_readable_url_is_not_declared() {
        let mut r = rec();
        r.remote_adds = vec!["vendor".into()];
        let p = PrunePlan {
            flatpak_remotes: vec!["vendor".into()],
            ..Default::default()
        };
        let qs = questions(&p, &r, &[]);
        let (e, undeclarable) = edits(&qs, &[Answer::Add], &r, |_| None);
        assert!(e.remote_adds.is_empty());
        assert_eq!(undeclarable, vec![0]);
        let (e, _) = edits(&qs, &[Answer::Add], &r, |_| Some("https://x".into()));
        assert_eq!(e.remote_adds, vec!["vendor https://x".to_string()]);
    }
}
