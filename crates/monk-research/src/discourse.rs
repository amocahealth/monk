//! The discourse graph (docs/research.md): what supports and opposes each
//! claim and hypothesis, which questions are answered, where the
//! contradictions are, and where a claim comes from.
//!
//! Everything here reads the [`Corpus`]: the typed relations written in the
//! notes, the same ones the harness graph holds as `SUPPORTS`, `OPPOSES`,
//! `ANSWERS`, … edges. Nothing is stored; dismissing a contradiction is the
//! app's state (`.monk/research/dismissed.toml`).

use std::collections::HashSet;

use monk_vault::Relation;

use crate::corpus::{Corpus, is_type};

/// How much one piece of evidence weighs, from its `strength` property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Strength {
    /// No `strength`: counted as weak.
    Unrated,
    /// `weak`: weight 1.
    Weak,
    /// `moderate`: weight 2.
    Moderate,
    /// `strong`: weight 3.
    Strong,
}

impl Strength {
    /// Read a `strength` value: weak, moderate, strong (or low, medium,
    /// high).
    pub fn parse(raw: Option<&str>) -> Strength {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("weak" | "low") => Strength::Weak,
            Some("moderate" | "medium") => Strength::Moderate,
            Some("strong" | "high") => Strength::Strong,
            _ => Strength::Unrated,
        }
    }

    /// Its weight: weak (and unrated) 1, moderate 2, strong 3.
    pub fn weight(self) -> u32 {
        match self {
            Strength::Unrated | Strength::Weak => 1,
            Strength::Moderate => 2,
            Strength::Strong => 3,
        }
    }

    /// The word for it.
    pub fn label(self) -> &'static str {
        match self {
            Strength::Unrated => "unrated",
            Strength::Weak => "weak",
            Strength::Moderate => "moderate",
            Strength::Strong => "strong",
        }
    }
}

/// A note, as the views name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteRef {
    /// Its vault path.
    pub path: String,
    /// Its title.
    pub title: String,
    /// Its type, if any.
    pub note_type: Option<String>,
}

impl NoteRef {
    fn of(c: &Corpus<'_>, i: usize) -> NoteRef {
        let n = c.notes[i];
        NoteRef {
            path: n.path.clone(),
            title: n.title.clone(),
            note_type: n.note_type.clone(),
        }
    }
}

/// One note that bears on a claim, and how much.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weighed {
    /// The evidence (or result, or claim).
    pub note: NoteRef,
    /// Its `strength`.
    pub strength: Strength,
    /// Its `page`, or the locator it cites with.
    pub page: Option<String>,
    /// Sources it cites, short form ("Walker 2017") when known.
    pub sources: Vec<NoteRef>,
}

/// What is wrong with a claim's footing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Flag {
    /// No evidence and no source.
    Unsupported,
    /// Evidence both for and against.
    Contested,
    /// `confidence: high` with a net balance of zero or less.
    Overconfident,
    /// Evidence, but no dataset, result, experiment or protocol behind it.
    NoData,
}

impl Flag {
    /// Every flag.
    pub const ALL: [Flag; 4] = [
        Flag::Unsupported,
        Flag::Contested,
        Flag::Overconfident,
        Flag::NoData,
    ];

    /// The short word for it.
    pub fn label(self) -> &'static str {
        match self {
            Flag::Unsupported => "unsupported",
            Flag::Contested => "contested",
            Flag::Overconfident => "overconfident",
            Flag::NoData => "no data",
        }
    }

    /// What it means, in a sentence.
    pub fn explain(self) -> &'static str {
        match self {
            Flag::Unsupported => "Nothing supports it: no evidence and no source.",
            Flag::Contested => "Evidence points both ways.",
            Flag::Overconfident => {
                "Marked high confidence, but the evidence does not lean its way."
            }
            Flag::NoData => {
                "Its evidence traces back to no dataset, result, experiment or protocol."
            }
        }
    }
}

/// A claim's or hypothesis's evidence, weighed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balance {
    /// The claim or hypothesis.
    pub note: NoteRef,
    /// `confidence` (claims).
    pub confidence: Option<String>,
    /// `status` (hypotheses).
    pub status: Option<String>,
    /// What supports it, strongest first.
    pub support: Vec<Weighed>,
    /// What opposes it, strongest first.
    pub opposition: Vec<Weighed>,
    /// The sources it names itself (`sources`, `[@key]`).
    pub sources: Vec<NoteRef>,
    /// The questions it answers.
    pub answers: Vec<NoteRef>,
    /// Its fields' titles.
    pub fields: Vec<String>,
    /// What is wrong with its footing.
    pub flags: Vec<Flag>,
}

impl Balance {
    /// Total weight for it.
    pub fn for_weight(&self) -> u32 {
        self.support.iter().map(|w| w.strength.weight()).sum()
    }

    /// Total weight against it.
    pub fn against_weight(&self) -> u32 {
        self.opposition.iter().map(|w| w.strength.weight()).sum()
    }

    /// For minus against.
    pub fn net(&self) -> i64 {
        i64::from(self.for_weight()) - i64::from(self.against_weight())
    }
}

/// Note types whose footing is weighed.
const WEIGHED: [&str; 2] = ["Claim", "Hypothesis"];

/// Note types that count as data behind evidence.
const DATA: [&str; 4] = ["Dataset", "Result", "Experiment", "Protocol"];

/// Every claim and hypothesis, weighed, in vault order.
pub fn balances(c: &Corpus<'_>) -> Vec<Balance> {
    (0..c.notes.len())
        .filter(|&i| WEIGHED.iter().any(|t| is_type(c.notes[i], t)))
        .map(|i| balance(c, i))
        .collect()
}

/// Note `i`'s evidence, weighed (any note: a claim is the usual one).
pub fn balance(c: &Corpus<'_>, i: usize) -> Balance {
    let weigh = |j: usize| -> Weighed {
        let locator = c
            .out(j)
            .find(|e| e.relation == Relation::Cites && e.locator.is_some())
            .and_then(|e| e.locator.clone());
        Weighed {
            note: NoteRef::of(c, j),
            strength: Strength::parse(c.text(j, "strength").as_deref()),
            page: c.text(j, "page").or(locator),
            sources: c
                .targets(j, Relation::Cites)
                .into_iter()
                .map(|s| NoteRef::of(c, s))
                .collect(),
        }
    };
    let mut support: Vec<Weighed> = c
        .sources(i, Relation::Supports)
        .into_iter()
        .map(weigh)
        .collect();
    let mut opposition: Vec<Weighed> = c
        .sources(i, Relation::Opposes)
        .into_iter()
        .map(weigh)
        .collect();
    support.sort_by_key(|w| std::cmp::Reverse(w.strength));
    opposition.sort_by_key(|w| std::cmp::Reverse(w.strength));
    let refs = |rel: Relation| -> Vec<NoteRef> {
        c.targets(i, rel)
            .into_iter()
            .map(|t| NoteRef::of(c, t))
            .collect()
    };
    let mut b = Balance {
        note: NoteRef::of(c, i),
        confidence: c.text(i, "confidence"),
        status: c.text(i, "status"),
        sources: refs(Relation::Cites),
        answers: refs(Relation::Answers),
        fields: refs(Relation::InField)
            .into_iter()
            .map(|f| f.title)
            .collect(),
        support,
        opposition,
        flags: Vec::new(),
    };
    if b.support.is_empty() && b.opposition.is_empty() && b.sources.is_empty() {
        b.flags.push(Flag::Unsupported);
    }
    if !b.support.is_empty() && !b.opposition.is_empty() {
        b.flags.push(Flag::Contested);
    }
    let high = b
        .confidence
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("high"));
    if high && b.net() <= 0 {
        b.flags.push(Flag::Overconfident);
    }
    if !b.support.is_empty() && !reaches_data(c, i) {
        b.flags.push(Flag::NoData);
    }
    b
}

/// Whether anything behind `i`'s support is data.
fn reaches_data(c: &Corpus<'_>, i: usize) -> bool {
    let tree = provenance(c, i, MAX_DEPTH);
    let mut stack = vec![&tree];
    while let Some(n) = stack.pop() {
        if n.depth > 0
            && n.note
                .note_type
                .as_deref()
                .is_some_and(|t| DATA.iter().any(|d| t.eq_ignore_ascii_case(d)))
        {
            return true;
        }
        stack.extend(n.children.iter());
    }
    false
}

// ------------------------------------------------------- contradictions

/// What kind of contradiction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// One note both supports and opposes the same target.
    BothWays,
    /// A hypothesis's status says the opposite of its evidence.
    StatusAgainstEvidence,
    /// Newer evidence opposes a claim whose support is all older.
    NewerOpposes,
    /// A target is both supported and opposed.
    Contested,
}

impl Kind {
    /// Its name in the list.
    pub fn label(self) -> &'static str {
        match self {
            Kind::BothWays => "Both ways",
            Kind::StatusAgainstEvidence => "Status against evidence",
            Kind::NewerOpposes => "Newer evidence against",
            Kind::Contested => "Contested",
        }
    }

    /// Its short id, in dismissal keys.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::BothWays => "both-ways",
            Kind::StatusAgainstEvidence => "status",
            Kind::NewerOpposes => "newer",
            Kind::Contested => "contested",
        }
    }
}

/// One contradiction, for the user to look at or dismiss.
#[derive(Debug, Clone, PartialEq)]
pub struct Contradiction {
    /// What kind.
    pub kind: Kind,
    /// The claim, hypothesis or other note it is about.
    pub target: NoteRef,
    /// The notes on each side: first those for, then those against.
    pub notes: Vec<NoteRef>,
    /// Why it is listed, in a sentence.
    pub why: String,
    /// How much it matters, 0 to 1: the list is sorted by it.
    pub severity: f64,
    /// Weight for and against the target.
    pub weights: (u32, u32),
}

impl Contradiction {
    /// A key that stays the same while the same notes disagree the same
    /// way: what a dismissal records.
    pub fn key(&self) -> String {
        let mut paths: Vec<&str> = self.notes.iter().map(|n| n.path.as_str()).collect();
        paths.sort_unstable();
        format!(
            "{}:{}:{}",
            self.kind.as_str(),
            self.target.path,
            paths.join("|")
        )
    }
}

/// Every contradiction in the vault, most severe first.
pub fn contradictions(c: &Corpus<'_>) -> Vec<Contradiction> {
    let mut out = Vec::new();
    // A note that both supports and opposes the same target.
    for i in 0..c.notes.len() {
        let pro: HashSet<usize> = c.targets(i, Relation::Supports).into_iter().collect();
        for t in c.targets(i, Relation::Opposes) {
            if pro.contains(&t) {
                out.push(Contradiction {
                    kind: Kind::BothWays,
                    target: NoteRef::of(c, t),
                    notes: vec![NoteRef::of(c, i)],
                    why: format!(
                        "{} lists {} under both supports and opposes.",
                        c.notes[i].title, c.notes[t].title
                    ),
                    severity: 1.0,
                    weights: (0, 0),
                });
            }
        }
    }
    let targets: HashSet<usize> = c
        .edges
        .iter()
        .filter(|e| matches!(e.relation, Relation::Supports | Relation::Opposes))
        .filter_map(|e| e.to)
        .collect();
    let mut targets: Vec<usize> = targets.into_iter().collect();
    targets.sort_unstable();
    for t in targets {
        let b = balance(c, t);
        let (pro, con) = (b.for_weight(), b.against_weight());
        let sides = || -> Vec<NoteRef> {
            b.support
                .iter()
                .chain(b.opposition.iter())
                .map(|w| w.note.clone())
                .collect()
        };
        // A hypothesis marked one way with the evidence the other.
        if let Some(status) = b.status.as_deref().map(str::to_ascii_lowercase) {
            let against = match status.as_str() {
                "supported" | "confirmed" if con > pro => Some(("supported", con, pro)),
                "refuted" | "rejected" if pro > con => Some(("refuted", pro, con)),
                _ => None,
            };
            if let Some((word, more, less)) = against {
                out.push(Contradiction {
                    kind: Kind::StatusAgainstEvidence,
                    target: b.note.clone(),
                    notes: sides(),
                    why: format!(
                        "Marked {word}, but the evidence weighs {more} to {less} the other way."
                    ),
                    severity: 0.65 + 0.3 * f64::from(more - less) / f64::from(more + less),
                    weights: (pro, con),
                });
            }
        }
        if b.support.is_empty() || b.opposition.is_empty() {
            continue;
        }
        // Newer evidence against, when every piece of support is older.
        let newest_for = b.support.iter().filter_map(|w| year_of(c, &w.note)).max();
        let all_dated = b.support.iter().all(|w| year_of(c, &w.note).is_some());
        if all_dated && let Some(newest_for) = newest_for {
            let newer: Vec<&Weighed> = b
                .opposition
                .iter()
                .filter(|w| year_of(c, &w.note).is_some_and(|y| y > newest_for))
                .collect();
            if !newer.is_empty() {
                let year = newer.iter().filter_map(|w| year_of(c, &w.note)).max();
                out.push(Contradiction {
                    kind: Kind::NewerOpposes,
                    target: b.note.clone(),
                    notes: sides(),
                    why: format!(
                        "Evidence from {} opposes it; everything for it is from {newest_for} or before.",
                        year.unwrap_or(newest_for)
                    ),
                    severity: 0.6,
                    weights: (pro, con),
                });
            }
        }
        // Both supported and opposed: the more even, the more it matters.
        let even = f64::from(pro.min(con)) / f64::from(pro.max(con));
        let mass = (f64::from(pro + con) / 6.0).min(1.0);
        out.push(Contradiction {
            kind: Kind::Contested,
            target: b.note.clone(),
            notes: sides(),
            why: format!(
                "{} for ({pro}) and {} against ({con}).",
                count(b.support.len(), "piece"),
                count(b.opposition.len(), "piece")
            ),
            severity: 0.2 + 0.4 * even * mass,
            weights: (pro, con),
        });
    }
    out.sort_by(|a, b| {
        b.severity
            .total_cmp(&a.severity)
            .then_with(|| a.target.title.cmp(&b.target.title))
    });
    out
}

fn count(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

/// When a piece of evidence is from: its `date` or `year`, else the
/// latest year of the sources it cites.
fn year_of(c: &Corpus<'_>, n: &NoteRef) -> Option<i64> {
    let i = c.index_of(&n.path)?;
    let own = c
        .text(i, "year")
        .or_else(|| c.text(i, "date"))
        .and_then(|y| y.get(..4)?.parse().ok());
    own.or_else(|| {
        c.targets(i, Relation::Cites)
            .into_iter()
            .filter_map(|s| c.text(s, "year")?.get(..4)?.parse().ok())
            .max()
    })
}

// ------------------------------------------------------------ questions

/// Where a question stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Standing {
    /// Nothing answers it yet.
    Open,
    /// A claim, hypothesis or experiment answers it.
    Answered,
    /// `status: dropped`.
    Dropped,
}

impl Standing {
    /// Every column of the board, in order.
    pub const ALL: [Standing; 3] = [Standing::Open, Standing::Answered, Standing::Dropped];

    /// Its column title.
    pub fn label(self) -> &'static str {
        match self {
            Standing::Open => "Open",
            Standing::Answered => "Answered",
            Standing::Dropped => "Dropped",
        }
    }
}

/// A question and what answers it.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    /// The question.
    pub note: NoteRef,
    /// Where it stands.
    pub standing: Standing,
    /// What answers it, with each answer's balance (net weight).
    pub answers: Vec<(NoteRef, i64)>,
    /// Its fields' titles.
    pub fields: Vec<String>,
}

/// Every `Question`, in vault order.
pub fn questions(c: &Corpus<'_>) -> Vec<Question> {
    c.of_type("Question")
        .into_iter()
        .map(|i| question(c, i))
        .collect()
}

/// Question `i` and what answers it.
pub fn question(c: &Corpus<'_>, i: usize) -> Question {
    let answers: Vec<(NoteRef, i64)> = c
        .sources(i, Relation::Answers)
        .into_iter()
        .map(|a| (NoteRef::of(c, a), balance(c, a).net()))
        .collect();
    let dropped = c
        .text(i, "status")
        .is_some_and(|s| s.eq_ignore_ascii_case("dropped"));
    Question {
        note: NoteRef::of(c, i),
        standing: match (dropped, answers.is_empty()) {
            (true, _) => Standing::Dropped,
            (false, true) => Standing::Open,
            (false, false) => Standing::Answered,
        },
        answers,
        fields: c
            .targets(i, Relation::InField)
            .into_iter()
            .map(|f| c.notes[f].title.clone())
            .collect(),
    }
}

/// The statuses a hypothesis moves through, in board order.
pub const HYPOTHESIS_STATUS: [&str; 4] = ["proposed", "testing", "supported", "refuted"];

// ----------------------------------------------------------- provenance

/// How deep a provenance tree goes.
pub const MAX_DEPTH: usize = 6;

/// One step of where a claim comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The note at this step.
    pub note: NoteRef,
    /// How it relates to the step above: "supports", "cites", ….
    /// Empty at the root.
    pub how: &'static str,
    /// Steps under it.
    pub children: Vec<Step>,
    /// Expanded elsewhere in the tree: not expanded again.
    pub repeat: bool,
    /// Distance from the root.
    pub depth: usize,
}

/// Where note `i` comes from: the evidence for and against it, what that
/// was derived from, the experiments that produced it and what they used,
/// down to the sources, at most `max_depth` steps. Each note is expanded
/// once, where it is first reached; later it is a `repeat` step.
pub fn provenance(c: &Corpus<'_>, i: usize, max_depth: usize) -> Step {
    let mut expanded = HashSet::from([i]);
    step(c, i, "", 0, max_depth, &mut expanded)
}

fn step(
    c: &Corpus<'_>,
    i: usize,
    how: &'static str,
    depth: usize,
    max_depth: usize,
    expanded: &mut HashSet<usize>,
) -> Step {
    let mut node = Step {
        note: NoteRef::of(c, i),
        how,
        children: Vec::new(),
        repeat: false,
        depth,
    };
    // A source is where provenance ends.
    if depth >= max_depth || (depth > 0 && is_type(c.notes[i], "Source")) {
        return node;
    }
    let mut next: Vec<(usize, &'static str)> = Vec::new();
    for j in c.sources(i, Relation::Supports) {
        next.push((j, "supports"));
    }
    for j in c.sources(i, Relation::Opposes) {
        next.push((j, "opposes"));
    }
    for j in c.targets(i, Relation::DerivedFrom) {
        next.push((j, "derived from"));
    }
    for j in c.sources(i, Relation::Produced) {
        next.push((j, "produced by"));
    }
    for j in c.targets(i, Relation::Uses) {
        next.push((j, "uses"));
    }
    for j in c.targets(i, Relation::Cites) {
        next.push((j, "cites"));
    }
    let mut here = HashSet::new();
    for (j, how) in next {
        if !here.insert(j) {
            continue;
        }
        // Sources are leaves: shown wherever they are cited.
        let leaf = is_type(c.notes[j], "Source");
        if !leaf && !expanded.insert(j) {
            node.children.push(Step {
                note: NoteRef::of(c, j),
                how,
                children: Vec::new(),
                repeat: true,
                depth: depth + 1,
            });
            continue;
        }
        node.children
            .push(step(c, j, how, depth + 1, max_depth, expanded));
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::tests::notes;

    fn vault() -> Vec<monk_core::Note> {
        notes(&[
            (
                "Claims/Sleep helps memory.md",
                "---\ntype: Claim\nconfidence: high\nanswers: [\"[[Why sleep]]\"]\n---\n# Sleep helps memory\n",
            ),
            (
                "Claims/REM is needed.md",
                "---\ntype: Claim\nconfidence: high\n---\n# REM is needed\n",
            ),
            ("Claims/Bare.md", "---\ntype: Claim\n---\n# Bare\n"),
            (
                "Hypotheses/REM hypothesis.md",
                "---\ntype: Hypothesis\nstatus: supported\n---\n# REM hypothesis\n",
            ),
            (
                "Questions/Why sleep.md",
                "---\ntype: Question\n---\n# Why sleep\n",
            ),
            (
                "Questions/Dreams.md",
                "---\ntype: Question\n---\n# Dreams\n",
            ),
            (
                "Questions/Old.md",
                "---\ntype: Question\nstatus: dropped\n---\n# Old\n",
            ),
            (
                "Evidence/Replay.md",
                "---\ntype: Evidence\nstrength: strong\nsupports: [\"[[Sleep helps memory]]\"]\nderived_from: [\"[[Replay result]]\"]\n---\n# Replay\n",
            ),
            (
                "Evidence/Recall.md",
                "---\ntype: Evidence\nstrength: moderate\nsupports: [\"[[Sleep helps memory]]\"]\nopposes: [\"[[Sleep helps memory]]\"]\n---\n# Recall\n",
            ),
            (
                "Evidence/Deprivation.md",
                "---\ntype: Evidence\nstrength: weak\nsupports: [\"[[REM is needed]]\"]\nsources: [\"[[Old paper]]\"]\n---\n# Deprivation\n",
            ),
            (
                "Evidence/Drugs.md",
                "---\ntype: Evidence\nstrength: strong\nopposes: [\"[[REM is needed]]\", \"[[REM hypothesis]]\"]\nsources: [\"[[New paper]]\"]\n---\n# Drugs\n",
            ),
            (
                "Results/Replay result.md",
                "---\ntype: Result\nderived_from: [\"[[Replay data]]\"]\n---\n# Replay result\n",
            ),
            (
                "Datasets/Replay data.md",
                "---\ntype: Dataset\nderived_from: [\"[[Replay result]]\"]\n---\n# Replay data\n",
            ),
            (
                "Experiments/Run.md",
                "---\ntype: Experiment\nproduced: [\"[[Replay result]]\"]\nprotocols: [\"[[Method]]\"]\n---\n# Run\n",
            ),
            (
                "Protocols/Method.md",
                "---\ntype: Protocol\n---\n# Method\n",
            ),
            (
                "Sources/Old paper.md",
                "---\ntype: Source\nkind: paper\nyear: 1999\n---\n# Old paper\n",
            ),
            (
                "Sources/New paper.md",
                "---\ntype: Source\nkind: paper\nyear: 2010\n---\n# New paper\n",
            ),
        ])
    }

    fn find<'a>(bs: &'a [Balance], title: &str) -> &'a Balance {
        bs.iter().find(|b| b.note.title == title).unwrap()
    }

    #[test]
    fn balance_weighs_and_flags() {
        let notes = vault();
        let c = Corpus::new(&notes, None, None);
        let bs = balances(&c);
        assert_eq!(bs.len(), 4, "claims and hypotheses");

        let sleep = find(&bs, "Sleep helps memory");
        assert_eq!((sleep.for_weight(), sleep.against_weight()), (5, 2));
        assert_eq!(sleep.support[0].note.title, "Replay", "strongest first");
        assert_eq!(sleep.answers[0].title, "Why sleep");
        assert_eq!(sleep.flags, vec![Flag::Contested], "replay reaches data");

        let rem = find(&bs, "REM is needed");
        assert_eq!(rem.net(), 1 - 3);
        assert_eq!(
            rem.flags,
            vec![Flag::Contested, Flag::Overconfident, Flag::NoData]
        );

        assert_eq!(find(&bs, "Bare").flags, vec![Flag::Unsupported]);
    }

    #[test]
    fn contradictions_are_found_and_ranked() {
        let notes = vault();
        let c = Corpus::new(&notes, None, None);
        let found = contradictions(&c);
        let kinds: Vec<(Kind, &str)> = found
            .iter()
            .map(|x| (x.kind, x.target.title.as_str()))
            .collect();
        assert_eq!(kinds[0], (Kind::BothWays, "Sleep helps memory"));
        assert!(kinds.contains(&(Kind::StatusAgainstEvidence, "REM hypothesis")));
        assert!(
            kinds.contains(&(Kind::NewerOpposes, "REM is needed")),
            "2010 against 1999"
        );
        assert!(kinds.contains(&(Kind::Contested, "Sleep helps memory")));
        assert!(found.windows(2).all(|w| w[0].severity >= w[1].severity));
        // Keys are stable and distinct.
        let keys: HashSet<String> = found.iter().map(Contradiction::key).collect();
        assert_eq!(keys.len(), found.len());
    }

    #[test]
    fn questions_stand_open_answered_or_dropped() {
        let notes = vault();
        let c = Corpus::new(&notes, None, None);
        let qs = questions(&c);
        let standing: Vec<(&str, Standing)> = qs
            .iter()
            .map(|q| (q.note.title.as_str(), q.standing))
            .collect();
        assert_eq!(
            standing,
            vec![
                ("Why sleep", Standing::Answered),
                ("Dreams", Standing::Open),
                ("Old", Standing::Dropped)
            ]
        );
        assert_eq!(qs[0].answers[0].1, 3);
    }

    #[test]
    fn provenance_reaches_data_and_stops_at_cycles() {
        let notes = vault();
        let c = Corpus::new(&notes, None, None);
        let i = c.index_of("Claims/Sleep helps memory.md").unwrap();
        let tree = provenance(&c, i, MAX_DEPTH);
        let replay = tree
            .children
            .iter()
            .find(|s| s.note.title == "Replay")
            .unwrap();
        assert_eq!(replay.how, "supports");
        let result = &replay.children[0];
        assert_eq!(
            (result.note.title.as_str(), result.how),
            ("Replay result", "derived from")
        );
        let titles: Vec<&str> = result
            .children
            .iter()
            .map(|s| s.note.title.as_str())
            .collect();
        assert_eq!(titles, vec!["Replay data", "Run"]);
        // Replay data derives from the result above it: shown, not expanded.
        let back = &result.children[0].children[0];
        assert!(back.repeat);
        assert_eq!(back.note.title, "Replay result");
        // The experiment's protocol.
        assert_eq!(result.children[1].children[0].note.title, "Method");
    }
}
