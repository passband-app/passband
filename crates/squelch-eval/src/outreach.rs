//! Cold outreach in `report`: what a run did to first-contact mail, and to
//! everyone else's as a control.
//!
//! No stored gold has an outreach assessment, and agreeing with a gold that
//! showed the owner an unwanted pitch is not success. So without labels this
//! reports CHANGES, never accuracy: what the run called outreach, what moved,
//! and above all what gold put in front of the owner and the run took away
//! ([`Buried`]). Accuracy needs the owner's word ([`Label`]); without it every
//! such number is unavailable, never zero.
//!
//! Failed rows decided nothing, so they are counted and left out: production
//! retries a failed run, it does not bury the mail.
use crate::case::{Case, Cohort, OUTREACH_FROM_VERSION, prompt_version_number};
use crate::report::{RunData, RunStats};
use crate::run::{PRE_OUTREACH_DIR, ResultRow};
use crate::score::{Estimate, Score, paired_delta};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use squelch_core::triage::decision::{
    EmailKind, MessageDecision, OutreachAssessment, OutreachKind, OutreachWanted,
};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::Path;

/// Beside the dataset's `cases.jsonl`, so never in a repository.
pub const LABELS_FILE: &str = "outreach-labels.jsonl";

/// The placements outreach can change.
pub const PLACEMENTS: [&str; 3] = ["fye", "reading", "push"];

/// What [`crate::score::COVERAGE`] means by scored against labels only.
pub const LABEL_METRICS: [&str; 3] = ["outreach", "outreach_kind", "outreach_wanted"];

/// The owner's word on one case: one JSON object per line of [`LABELS_FILE`].
/// The last line for a case wins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Label {
    pub case_id: i64,
    /// Cold outreach: a stranger writing to get something.
    pub outreach: bool,
    /// Only for outreach; may be left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<OutreachKind>,
    /// The owner wants to see this mail, whether or not it is outreach.
    pub wanted: bool,
}

pub type Labels = BTreeMap<i64, Label>;

fn check_label(label: &Label) -> Result<()> {
    if label.kind.is_some() && !label.outreach {
        bail!(
            "case {} has an outreach kind but is labeled not outreach",
            label.case_id
        );
    }
    Ok(())
}

/// Every line must read: this file is written by hand, and a typo must not
/// quietly shrink what the numbers rest on.
pub fn load_labels(dataset: &Path) -> Result<Labels> {
    let path = dataset.join(LABELS_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Labels::new()),
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let mut labels = Labels::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let at = || format!("{} line {}", path.display(), index + 1);
        let label: Label = serde_json::from_str(line).with_context(at)?;
        check_label(&label).with_context(at)?;
        labels.insert(label.case_id, label);
    }
    Ok(labels)
}

/// Append one label for a case the dataset has.
pub fn add_label(dataset: &Path, label: &Label) -> Result<()> {
    crate::refuse_repo_path(dataset)?;
    check_label(label)?;
    let cases = crate::case::read_cases(&dataset.join(crate::export::CASES_FILE))?;
    if !cases.iter().any(|case| case.id == label.case_id) {
        bail!("no case {} in {}", label.case_id, dataset.display());
    }
    crate::run::append_line(&dataset.join(LABELS_FILE), label)
}

/// What a run can say about outreach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Measures {
    /// Its prompt assesses outreach and its contexts carried the facts.
    Outreach,
    /// Its prompt predates outreach: a baseline. Placement only.
    Placement(String),
    /// Its prompt assesses outreach but its contexts had no as-of facts, so
    /// the gate dropped every assessment. Comparing it would say that cold
    /// outreach changes nothing.
    Nothing,
}

pub fn measures(run: &RunData) -> Measures {
    let version = run.meta["prompt_version"].as_str().unwrap_or("unknown");
    let assesses =
        prompt_version_number(version).is_some_and(|number| number >= OUTREACH_FROM_VERSION);
    if assesses && run.meta["outreach_facts"].as_u64().unwrap_or(0) > 0 {
        Measures::Outreach
    } else if assesses || prompt_version_number(version).is_none() {
        Measures::Nothing
    } else {
        Measures::Placement(version.to_owned())
    }
}

/// A share over cases: raw row counts beside the weighted mean over cases
/// (reps averaged) with its interval. `n == 0` is unavailable, not zero.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rate {
    pub hits: usize,
    /// Rows the rate applies to: its denominator.
    pub n: usize,
    pub estimate: Option<Estimate>,
}

/// Collects `(hit, case, weight)` per row into a [`Rate`].
#[derive(Debug, Clone, Default)]
struct Tally {
    hits: usize,
    n: usize,
    /// Case to (weight of its rows, weight of the ones that hit).
    cases: BTreeMap<i64, (f64, f64)>,
}

impl Tally {
    /// `share` is the case's weight over its decided rows, so a case counts
    /// once however many reps it has.
    fn add(&mut self, case: i64, share: f64, hit: bool) {
        self.n += 1;
        self.hits += usize::from(hit);
        let cell = self.cases.entry(case).or_default();
        cell.0 += share;
        cell.1 += if hit { share } else { 0.0 };
    }

    /// Per case: (weight, share of its rows that hit).
    fn per_case(&self) -> BTreeMap<i64, (f64, f64)> {
        self.cases
            .iter()
            .map(|(case, (rows, hits))| (*case, (*rows, hits / rows)))
            .collect()
    }

    fn rate(&self, seed: u64) -> Rate {
        let values: Vec<(f64, f64)> = self.per_case().into_values().collect();
        Rate {
            hits: self.hits,
            n: self.n,
            estimate: Estimate::of(&values, seed),
        }
    }
}

/// One row where gold showed the owner the mail (FYE, or a push) and the run
/// took some of that away.
#[derive(Debug, Clone, PartialEq)]
pub struct Buried {
    pub case: i64,
    pub rep: u32,
    /// `fye`: gone from FYE. `push`: no longer pushes. `reading`: gone from
    /// Reading too, and not because it moved up to FYE.
    pub lost: Vec<&'static str>,
    pub correspondence: bool,
    pub records: bool,
    pub outreach: Option<OutreachAssessment>,
    /// Whether the baseline run buries this case too. None: no baseline, or
    /// it has no decision on the case.
    pub in_baseline: Option<bool>,
}

/// One field's changes against gold, in both directions.
#[derive(Debug, Clone, Default)]
pub struct Change {
    /// Gold has it, the run does not.
    pub lost: Rate,
    /// Gold does not have it, the run does.
    pub gained: Rate,
}

/// A run on one side of first contact.
#[derive(Debug, Clone, Default)]
pub struct Side {
    /// Cases with at least one decision.
    pub cases: usize,
    pub rows: usize,
    /// Rows with no decision, left out of everything else.
    pub failed: usize,
    /// Rows the run called outreach (never a carried assessment).
    pub outreach: Rate,
    /// Kind to (likely, unsure, unlikely) rows.
    pub kinds: BTreeMap<String, [usize; 3]>,
    pub changes: BTreeMap<&'static str, Change>,
    /// Any placement differs from gold.
    pub changed: Rate,
    /// Paired: this run's change rate minus the baseline's.
    pub changed_delta: Option<Estimate>,
    /// Gold in Reading only, the run in neither Reading nor FYE.
    pub reading_to_noise: Rate,
    /// Over rows gold put in FYE or pushed.
    pub buried: Rate,
    pub buried_correspondence: Rate,
    pub buried_records: Rate,
    pub buried_delta: Option<Estimate>,
    pub buried_rows: Vec<Buried>,
    changed_cases: BTreeMap<i64, (f64, f64)>,
    buried_cases: BTreeMap<i64, (f64, f64)>,
}

/// A run against the labels. Every rate here needs labels; an empty one is
/// unavailable.
#[derive(Debug, Clone, Default)]
pub struct Labeled {
    /// Labeled first-contact cases this run decided.
    pub first: usize,
    /// Labeled cases on the other side this run decided.
    pub known: usize,
    /// Of `known`, labeled outreach: the application calls these senders
    /// known, so no model answer could have caught them.
    pub known_outreach: usize,
    /// First contact only: of the rows the run called outreach, labeled so.
    pub precision: Rate,
    /// First contact only: of the rows labeled outreach, called so.
    pub recall: Rate,
    pub kind: Rate,
    /// Where both say outreach and the model did not answer `unsure`.
    pub wanted: Rate,
    /// Those rows again, by label (wanted, unwanted) and answer (likely,
    /// unsure, unlikely).
    pub wanted_table: [[usize; 3]; 2],
    /// Wanted mail gold put in FYE or pushed, and the run buried.
    pub wanted_buried: Rate,
    /// The run, then gold on the same rows: wanted mail in neither FYE nor
    /// Reading.
    pub wanted_noise: [Rate; 2],
    /// Unwanted outreach in FYE.
    pub unwanted_fye: [Rate; 2],
    /// Unwanted outreach that pushes.
    pub unwanted_push: [Rate; 2],
}

#[derive(Debug, Clone)]
pub struct RunOutreach {
    pub name: String,
    pub measures: Measures,
    /// `--diff` names this run: list its buried rows in full.
    pub listed: bool,
    pub first: Side,
    pub known: Side,
    /// Rows on cases that are neither: uncertain or unmeasured.
    pub set_aside: usize,
    /// A baseline that did not read `pre-outreach`, so its model saw facts
    /// its prompt never explained.
    pub full_context: bool,
    pub labeled: Labeled,
}

impl RunOutreach {
    fn sides(&self) -> [(&'static str, &Side); 2] {
        [
            ("first contact", &self.first),
            ("not first contact", &self.known),
        ]
    }
}

#[derive(Debug, Clone, Default)]
pub struct OutreachReport {
    pub first: usize,
    pub known: usize,
    pub uncertain: usize,
    pub unmeasured: usize,
    /// Labels on cases in the dataset, and labels on none.
    pub labels: usize,
    pub stray_labels: usize,
    pub baseline: Option<String>,
    pub runs: Vec<RunOutreach>,
    /// Case to (sender, subject), for the buried rows `--diff` lists.
    pub names: BTreeMap<i64, (String, String)>,
}

impl OutreachReport {
    /// Whether the dataset can measure outreach at all.
    pub fn measured(&self) -> bool {
        self.first + self.known > 0
    }
}

/// (gold, run) on a placement. Gold is the effective one: what the owner
/// adjudicated, when they did.
fn placed(score: &Score, field: &str) -> (bool, bool) {
    score.directional.get(field).copied().unwrap_or_default()
}

fn has_outreach(decision: &MessageDecision) -> Option<&OutreachAssessment> {
    decision.outreach.as_ref().filter(|o| !o.carried)
}

fn wanted_slot(wanted: OutreachWanted) -> usize {
    match wanted {
        OutreachWanted::Likely => 0,
        OutreachWanted::Unsure => 1,
        OutreachWanted::Unlikely => 2,
    }
}

pub fn kind_name(kind: OutreachKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// What gold showed and the run took away, for one row. Empty: nothing.
pub fn lost_placements(score: &Score) -> Vec<&'static str> {
    let (gold_fye, fye) = placed(score, "fye");
    let (gold_push, push) = placed(score, "push");
    let (gold_reading, reading) = placed(score, "reading");
    let mut lost = Vec::new();
    if !gold_fye && !gold_push {
        return lost;
    }
    if gold_fye && !fye {
        lost.push("fye");
    }
    if gold_reading && !reading && !fye {
        lost.push("reading");
    }
    if gold_push && !push {
        lost.push("push");
    }
    lost
}

/// A decided row: everything the metrics read.
struct Decided<'a> {
    case: &'a Case,
    rep: u32,
    /// The case's weight over its decided rows.
    share: f64,
    score: &'a Score,
    decision: &'a MessageDecision,
}

fn side(rows: &[Decided], seed: u64) -> Side {
    let mut kinds: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    let mut tallies: BTreeMap<&str, Tally> = BTreeMap::new();
    let mut changes: BTreeMap<&'static str, (Tally, Tally)> = BTreeMap::new();
    let mut buried_rows = Vec::new();
    for row in rows {
        let mut add = |name: &'static str, hit: bool| {
            tallies
                .entry(name)
                .or_default()
                .add(row.case.id, row.share, hit)
        };
        let outreach = has_outreach(row.decision);
        add("outreach", outreach.is_some());
        if let Some(outreach) = outreach {
            kinds.entry(kind_name(outreach.kind)).or_default()[wanted_slot(outreach.wanted)] += 1;
        }
        let mut changed = false;
        for field in PLACEMENTS {
            let (gold, run) = placed(row.score, field);
            changed |= gold != run;
            let (lost, gained) = changes.entry(field).or_default();
            if gold {
                lost.add(row.case.id, row.share, !run);
            } else {
                gained.add(row.case.id, row.share, run);
            }
        }
        add("changed", changed);
        let (gold_fye, fye) = placed(row.score, "fye");
        let (gold_push, _) = placed(row.score, "push");
        let (gold_reading, reading) = placed(row.score, "reading");
        if gold_reading && !gold_fye && !gold_push {
            add("reading_to_noise", !reading && !fye);
        }
        if !gold_fye && !gold_push {
            continue;
        }
        let lost = lost_placements(row.score);
        let correspondence = row.case.gold.kinds.contains(&EmailKind::Correspondence);
        let records = !row.case.gold.records.is_empty();
        add("buried", !lost.is_empty());
        if correspondence {
            add("buried_correspondence", !lost.is_empty());
        }
        if records {
            add("buried_records", !lost.is_empty());
        }
        if !lost.is_empty() {
            buried_rows.push(Buried {
                case: row.case.id,
                rep: row.rep,
                lost,
                correspondence,
                records,
                outreach: outreach.cloned(),
                in_baseline: None,
            });
        }
    }
    // Real people and real consequences first.
    buried_rows.sort_by_key(|b| (!(b.correspondence || b.records), b.case, b.rep));
    let rate = |name: &str| tallies.get(name).map_or(Rate::default(), |t| t.rate(seed));
    let per_case = |name: &str| tallies.get(name).map(Tally::per_case).unwrap_or_default();
    let mut cases: Vec<i64> = rows.iter().map(|row| row.case.id).collect();
    cases.dedup();
    Side {
        cases: cases.len(),
        rows: rows.len(),
        failed: 0,
        outreach: rate("outreach"),
        kinds,
        changes: PLACEMENTS
            .into_iter()
            .map(|field| {
                let (lost, gained) = changes.remove(field).unwrap_or_default();
                (
                    field,
                    Change {
                        lost: lost.rate(seed),
                        gained: gained.rate(seed),
                    },
                )
            })
            .collect(),
        changed: rate("changed"),
        changed_delta: None,
        reading_to_noise: rate("reading_to_noise"),
        buried: rate("buried"),
        buried_correspondence: rate("buried_correspondence"),
        buried_records: rate("buried_records"),
        buried_delta: None,
        buried_rows,
        changed_cases: per_case("changed"),
        buried_cases: per_case("buried"),
    }
}

fn labeled(
    first: &[Decided],
    known: &[Decided],
    labels: &Labels,
    assesses: bool,
    seed: u64,
) -> Labeled {
    let with_label = |rows: &[Decided]| -> usize {
        let mut ids: Vec<i64> = rows
            .iter()
            .map(|row| row.case.id)
            .filter(|id| labels.contains_key(id))
            .collect();
        ids.dedup();
        ids.len()
    };
    let mut out = Labeled {
        first: with_label(first),
        known: with_label(known),
        ..Default::default()
    };
    let mut known_outreach: Vec<i64> = known
        .iter()
        .map(|row| row.case.id)
        .filter(|id| labels.get(id).is_some_and(|label| label.outreach))
        .collect();
    known_outreach.dedup();
    out.known_outreach = known_outreach.len();
    let mut tallies: BTreeMap<&str, Tally> = BTreeMap::new();
    for (row, on_first) in first
        .iter()
        .map(|row| (row, true))
        .chain(known.iter().map(|row| (row, false)))
    {
        let Some(label) = labels.get(&row.case.id) else {
            continue;
        };
        let mut add = |name: &'static str, hit: bool| {
            tallies
                .entry(name)
                .or_default()
                .add(row.case.id, row.share, hit)
        };
        if on_first && assesses {
            let outreach = has_outreach(row.decision);
            if let Some(outreach) = outreach {
                add("precision", label.outreach);
                if let Some(kind) = label.kind {
                    add("kind", outreach.kind == kind);
                }
                if label.outreach {
                    out.wanted_table[usize::from(!label.wanted)][wanted_slot(outreach.wanted)] += 1;
                    if outreach.wanted != OutreachWanted::Unsure {
                        add(
                            "wanted",
                            (outreach.wanted == OutreachWanted::Likely) == label.wanted,
                        );
                    }
                }
            }
            if label.outreach {
                add("recall", outreach.is_some());
            }
        }
        let (gold_fye, fye) = placed(row.score, "fye");
        let (gold_push, push) = placed(row.score, "push");
        let (gold_reading, reading) = placed(row.score, "reading");
        if label.wanted {
            if gold_fye || gold_push {
                add("wanted_buried", !lost_placements(row.score).is_empty());
            }
            add("wanted_noise", !fye && !reading);
            add("gold_wanted_noise", !gold_fye && !gold_reading);
        } else if label.outreach {
            add("unwanted_fye", fye);
            add("gold_unwanted_fye", gold_fye);
            add("unwanted_push", push);
            add("gold_unwanted_push", gold_push);
        }
    }
    let rate = |name: &str| tallies.get(name).map_or(Rate::default(), |t| t.rate(seed));
    out.precision = rate("precision");
    out.recall = rate("recall");
    out.kind = rate("kind");
    out.wanted = rate("wanted");
    out.wanted_buried = rate("wanted_buried");
    out.wanted_noise = [rate("wanted_noise"), rate("gold_wanted_noise")];
    out.unwanted_fye = [rate("unwanted_fye"), rate("gold_unwanted_fye")];
    out.unwanted_push = [rate("unwanted_push"), rate("gold_unwanted_push")];
    out
}

fn run_outreach(
    run: &RunData,
    stats: &RunStats,
    cases: &HashMap<i64, &Case>,
    labels: &Labels,
    seed: u64,
) -> RunOutreach {
    let measures = measures(run);
    let mut out = RunOutreach {
        name: stats.name.clone(),
        full_context: matches!(measures, Measures::Placement(_))
            && run.meta["dataset"]
                .as_str()
                .map(Path::new)
                .and_then(Path::file_name)
                .is_none_or(|name| name != PRE_OUTREACH_DIR),
        measures,
        listed: false,
        first: Side::default(),
        known: Side::default(),
        set_aside: 0,
        labeled: Labeled::default(),
    };
    if out.measures == Measures::Nothing {
        return out;
    }
    let by_key: HashMap<(&str, u32), &ResultRow> = run
        .rows
        .iter()
        .map(|row| ((row.prompt_id.as_str(), row.rep), row))
        .collect();
    let mut decided: BTreeMap<i64, Vec<(u32, &Score, &MessageDecision)>> = BTreeMap::new();
    let (mut first_failed, mut known_failed) = (0, 0);
    for (id, rep, score) in &stats.scores {
        let cohort = cases[id].cohort();
        if !matches!(cohort, Cohort::First | Cohort::Known) {
            out.set_aside += 1;
            continue;
        }
        let decision = by_key
            .get(&(id.to_string().as_str(), *rep))
            .filter(|row| row.status == "ok")
            .and_then(|row| row.decision.as_ref());
        match (decision, cohort) {
            (Some(decision), _) => decided
                .entry(*id)
                .or_default()
                .push((*rep, score, decision)),
            (None, Cohort::First) => first_failed += 1,
            (None, _) => known_failed += 1,
        }
    }
    let (mut first, mut known) = (Vec::new(), Vec::new());
    for (id, rows) in &decided {
        let case = cases[id];
        let share = stats.per_case[id].weight / rows.len() as f64;
        for &(rep, score, decision) in rows {
            let row = Decided {
                case,
                rep,
                share,
                score,
                decision,
            };
            if case.cohort() == Cohort::First {
                first.push(row);
            } else {
                known.push(row);
            }
        }
    }
    out.first = side(&first, seed);
    out.first.failed = first_failed;
    out.known = side(&known, seed);
    out.known.failed = known_failed;
    out.labeled = labeled(
        &first,
        &known,
        labels,
        out.measures == Measures::Outreach,
        seed,
    );
    out
}

/// `runs` pairs each scored run with its stats (the reference run itself
/// left out). Pure. `stats.scores` already hold the effective gold, or the
/// reference's decisions under `--reference`.
pub fn build(
    all_cases: &[Case],
    cases: &HashMap<i64, &Case>,
    runs: &[(&RunData, &RunStats)],
    labels: &Labels,
    baseline: Option<&str>,
    diff: Option<&str>,
    seed: u64,
) -> OutreachReport {
    let count = |cohort| all_cases.iter().filter(|c| c.cohort() == cohort).count();
    let known_labels = labels
        .keys()
        .filter(|id| all_cases.iter().any(|case| case.id == **id))
        .count();
    let mut report = OutreachReport {
        first: count(Cohort::First),
        known: count(Cohort::Known),
        uncertain: count(Cohort::Uncertain),
        unmeasured: count(Cohort::Unmeasured),
        labels: known_labels,
        stray_labels: labels.len() - known_labels,
        ..Default::default()
    };
    if !report.measured() {
        return report;
    }
    for (run, stats) in runs {
        let mut entry = run_outreach(run, stats, cases, labels, seed);
        entry.listed = diff == Some(entry.name.as_str());
        for buried in entry
            .first
            .buried_rows
            .iter()
            .chain(&entry.known.buried_rows)
        {
            let case = cases[&buried.case];
            report
                .names
                .insert(buried.case, (case.from_addr.clone(), case.subject.clone()));
        }
        report.runs.push(entry);
    }
    let base = baseline.and_then(|name| {
        report
            .runs
            .iter()
            .find(|run| run.name == name && run.measures != Measures::Nothing)
            .cloned()
    });
    if let Some(base) = base {
        for run in report.runs.iter_mut().filter(|run| run.name != base.name) {
            for (side, base) in [(&mut run.first, &base.first), (&mut run.known, &base.known)] {
                side.changed_delta = paired_delta(&side.changed_cases, &base.changed_cases, seed);
                side.buried_delta = paired_delta(&side.buried_cases, &base.buried_cases, seed);
                for buried in &mut side.buried_rows {
                    buried.in_baseline = base.buried_cases.get(&buried.case).map(|(_, v)| *v > 0.0);
                }
            }
        }
        report.baseline = Some(base.name);
    }
    report
}

fn interval(e: &Estimate) -> String {
    format!("{:.3} [{:.3}, {:.3}]", e.mean, e.low, e.high)
}

/// `0.250 [0.100, 0.400] (1/4)`: the weighted share, then raw rows.
fn rate(rate: &Rate) -> String {
    match &rate.estimate {
        Some(e) if rate.n > 0 => format!("{} ({}/{})", interval(e), rate.hits, rate.n),
        _ => "unavailable (0 rows)".into(),
    }
}

fn delta(delta: Option<&Estimate>) -> String {
    delta.map_or("-".into(), |d| {
        format!(
            "{:+.3} [{:+.3}, {:+.3}] n={}{}",
            d.mean,
            d.low,
            d.high,
            d.n,
            if d.excludes_zero() { " *" } else { "" }
        )
    })
}

/// The report's outreach section, as markdown.
pub fn render(report: &OutreachReport, against: &str) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "\n## Cold outreach (first contact)\n");
    if !report.measured() {
        let _ = writeln!(
            out,
            "Not measured: none of this dataset's {} cases carries usable as-of outreach facts ({} exported before they existed, {} uncertain). Nothing in this report says what cold outreach does. Export a new dataset and run on it.",
            report.unmeasured + report.uncertain,
            report.unmeasured,
            report.uncertain,
        );
        return out;
    }
    let _ = writeln!(
        out,
        "Dataset: {} first-contact cases, {} not first contact (the control). Set aside: {} uncertain, {} without as-of outreach facts.",
        report.first, report.known, report.uncertain, report.unmeasured
    );
    let _ = writeln!(
        out,
        "Changes are against {against}, which never judged whether outreach was wanted, so a change can be the point. Agreement is not success. Rates are weighted means over cases [95% CI], then (rows/rows they apply to). An interval with no width means every sampled case agreed, not that the rate is certain: read the counts. Failed rows are left out."
    );
    for run in &report.runs {
        match &run.measures {
            Measures::Outreach => {}
            Measures::Placement(version) => {
                let _ = writeln!(
                    out,
                    "{}: prompt {version} does not assess outreach, so it has placement only.{}",
                    run.name,
                    if run.full_context {
                        format!(
                            " It did not read a `{PRE_OUTREACH_DIR}` dataset, so its model saw outreach facts its prompt never explains: not a clean baseline."
                        )
                    } else {
                        String::new()
                    }
                );
            }
            Measures::Nothing => {
                let _ = writeln!(
                    out,
                    "{}: not measured. Its contexts carried no as-of outreach facts (or its prompt version is unknown), so it is left out of this section.",
                    run.name
                );
            }
        }
        if run.set_aside > 0 {
            let _ = writeln!(
                out,
                "{}: {} rows on uncertain or unmeasured cases left out.",
                run.name, run.set_aside
            );
        }
    }
    let runs: Vec<&RunOutreach> = report
        .runs
        .iter()
        .filter(|run| run.measures != Measures::Nothing)
        .collect();
    if runs.is_empty() {
        let _ = writeln!(out, "No run here measures outreach.");
        return out;
    }
    let _ = writeln!(out, "\n### What each run called outreach\n");
    let _ = writeln!(
        out,
        "The application drops every assessment off first contact, so only first contact is listed.\n"
    );
    let _ = writeln!(
        out,
        "| run | cases | rows | failed | called outreach | kind: likely / unsure / unlikely |"
    );
    let _ = writeln!(out, "|---|---|---|---|---|---|");
    for run in &runs {
        let side = &run.first;
        let (called, kinds) = match &run.measures {
            Measures::Outreach => {
                let mut total = [0usize; 3];
                let mut cells: Vec<String> = Vec::new();
                for (kind, counts) in &side.kinds {
                    for (slot, count) in total.iter_mut().zip(counts) {
                        *slot += count;
                    }
                    cells.push(format!(
                        "{kind}: {} / {} / {}",
                        counts[0], counts[1], counts[2]
                    ));
                }
                cells.insert(
                    0,
                    format!("all: {} / {} / {}", total[0], total[1], total[2]),
                );
                (rate(&side.outreach), cells.join("; "))
            }
            _ => (
                "not assessed by its prompt".into(),
                "not assessed by its prompt".into(),
            ),
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {called} | {kinds} |",
            run.name, side.cases, side.rows, side.failed
        );
    }
    let _ = writeln!(out, "\n### Placement changes against {against}\n");
    let _ = writeln!(
        out,
        "`lost`: {against} had it and the run does not. `gained`: the reverse. Reading to Noise: in Reading alone for {against}, in neither Reading nor FYE for the run.\n"
    );
    let _ = writeln!(
        out,
        "| run | side | cases | rows | failed | FYE lost | FYE gained | Reading lost | Reading gained | push lost | push gained | Reading to Noise | any change | any change minus baseline (paired) |"
    );
    let _ = writeln!(out, "|{}", "---|".repeat(14));
    for run in &runs {
        for (name, side) in run.sides() {
            let cells: Vec<String> = PLACEMENTS
                .iter()
                .flat_map(|field| {
                    let change = side.changes.get(field).cloned().unwrap_or_default();
                    [rate(&change.lost), rate(&change.gained)]
                })
                .collect();
            let _ = writeln!(
                out,
                "| {} | {name} | {} | {} | {} | {} | {} | {} | {} |",
                run.name,
                side.cases,
                side.rows,
                side.failed,
                cells.join(" | "),
                rate(&side.reading_to_noise),
                rate(&side.changed),
                delta(side.changed_delta.as_ref()),
            );
        }
    }
    let _ = writeln!(out, "\n### Buried\n");
    let _ = writeln!(
        out,
        "Of the rows {against} put in FYE or pushed: those the run keeps out of FYE, no longer pushes, or takes out of Reading without moving to FYE. Read every first-contact row here (`--diff RUN` lists them in full): some are unwanted pitches, which is the point, and any that is not is the cost.\n"
    );
    let _ = writeln!(
        out,
        "| run | side | buried | correspondence | with records | buried minus baseline (paired) | new against baseline, rows |"
    );
    let _ = writeln!(out, "|---|---|---|---|---|---|---|");
    for run in &runs {
        for (name, side) in run.sides() {
            let compared = side
                .buried_rows
                .iter()
                .filter(|b| b.in_baseline.is_some())
                .count();
            let new = side
                .buried_rows
                .iter()
                .filter(|b| b.in_baseline == Some(false))
                .count();
            let new = match &report.baseline {
                Some(base) if *base != run.name => format!(
                    "{new} of {compared} compared ({} buried)",
                    side.buried_rows.len()
                ),
                _ => "-".into(),
            };
            let _ = writeln!(
                out,
                "| {} | {name} | {} | {} | {} | {} | {new} |",
                run.name,
                rate(&side.buried),
                rate(&side.buried_correspondence),
                rate(&side.buried_records),
                delta(side.buried_delta.as_ref()),
            );
        }
    }
    for run in &runs {
        for (name, side) in run.sides() {
            if side.buried_rows.is_empty() {
                continue;
            }
            let _ = writeln!(
                out,
                "\n{}, {name}, buried rows ({}; correspondence and records first):\n",
                run.name,
                side.buried_rows.len()
            );
            for buried in &side.buried_rows {
                let mut line = format!(
                    "- {} rep {}: lost {}",
                    buried.case,
                    buried.rep,
                    buried.lost.join(", ")
                );
                for (flag, label) in [
                    (buried.correspondence, "correspondence"),
                    (buried.records, "records"),
                ] {
                    if flag {
                        let _ = write!(line, "; {label}");
                    }
                }
                let _ = match (&buried.outreach, &run.measures) {
                    (Some(outreach), _) => write!(
                        line,
                        "; outreach {} ({})",
                        kind_name(outreach.kind),
                        ["likely", "unsure", "unlikely"][wanted_slot(outreach.wanted)]
                    ),
                    (None, Measures::Outreach) => write!(line, "; not called outreach"),
                    (None, _) => Ok(()),
                };
                let _ = match buried.in_baseline {
                    Some(true) => write!(line, "; also buried by the baseline"),
                    Some(false) => write!(line, "; not buried by the baseline"),
                    None => Ok(()),
                };
                if run.listed
                    && let Some((from, subject)) = report.names.get(&buried.case)
                {
                    let _ = write!(line, "; from {from}: {subject}");
                    if let Some(outreach) = &buried.outreach {
                        let _ = write!(line, "; run's reason: {}", outreach.reason);
                    }
                }
                let _ = writeln!(out, "{}", line.replace('\n', " "));
            }
        }
    }
    render_labels(&mut out, report, &runs, against);
    out
}

fn render_labels(out: &mut String, report: &OutreachReport, runs: &[&RunOutreach], against: &str) {
    let _ = writeln!(out, "\n### Against the owner's labels\n");
    if report.stray_labels > 0 {
        let _ = writeln!(
            out,
            "{} label(s) name no case in this dataset and are ignored.\n",
            report.stray_labels
        );
    }
    if report.labels == 0 {
        let _ = writeln!(
            out,
            "Unavailable: no case is labeled ({LABELS_FILE}). Precision, recall, agreement on wanted, and wanted mail buried cannot be known without labels. They are not zero, and they are not perfect."
        );
        return;
    }
    let _ = writeln!(
        out,
        "{} labeled cases. A rate is over the labeled rows it applies to, which describe the cases someone chose to label, not the mailbox. Precision, recall, kind and wanted are over first contact; the rest are over both sides. `wanted` leaves out the model's `unsure`.\n",
        report.labels
    );
    let _ = writeln!(out, "| | {} |", names(runs));
    let _ = writeln!(out, "|---|{}", "---|".repeat(runs.len()));
    let row = |out: &mut String, label: &str, pick: &dyn Fn(&RunOutreach) -> String| {
        let cells: Vec<String> = runs.iter().map(|run| pick(run)).collect();
        let _ = writeln!(out, "| {label} | {} |", cells.join(" | "));
    };
    row(out, "labeled cases: first contact / not", &|run| {
        format!("{} / {}", run.labeled.first, run.labeled.known)
    });
    let assessed = |pick: &dyn Fn(&Labeled) -> String, run: &RunOutreach| match run.measures {
        Measures::Outreach => pick(&run.labeled),
        _ => "not assessed by its prompt".into(),
    };
    row(out, "outreach precision", &|run| {
        assessed(&|l| rate(&l.precision), run)
    });
    row(out, "outreach recall", &|run| {
        assessed(&|l| rate(&l.recall), run)
    });
    row(out, "kind agrees", &|run| assessed(&|l| rate(&l.kind), run));
    row(out, "wanted agrees", &|run| {
        assessed(&|l| rate(&l.wanted), run)
    });
    for (index, label) in ["labeled wanted", "labeled unwanted"]
        .into_iter()
        .enumerate()
    {
        row(
            out,
            &format!("{label}: model said likely / unsure / unlikely, rows"),
            &|run| {
                assessed(
                    &|l| {
                        let [likely, unsure, unlikely] = l.wanted_table[index];
                        match likely + unsure + unlikely {
                            0 => "unavailable (0 rows)".into(),
                            _ => format!("{likely} / {unsure} / {unlikely}"),
                        }
                    },
                    run,
                )
            },
        );
    }
    row(
        out,
        "labeled outreach off first contact, cases (the application cannot catch these)",
        &|run| match run.labeled.known {
            0 => "unavailable (0 cases)".into(),
            n => format!("{} of {n}", run.labeled.known_outreach),
        },
    );
    row(out, "**wanted mail buried**", &|run| {
        rate(&run.labeled.wanted_buried)
    });
    let pair = |[run, gold]: &[Rate; 2]| format!("{}; {against}: {}", rate(run), rate(gold));
    row(out, "wanted mail in neither FYE nor Reading", &|run| {
        pair(&run.labeled.wanted_noise)
    });
    row(out, "unwanted outreach in FYE", &|run| {
        pair(&run.labeled.unwanted_fye)
    });
    row(out, "unwanted outreach that pushes", &|run| {
        pair(&run.labeled.unwanted_push)
    });
}

fn names(runs: &[&RunOutreach]) -> String {
    runs.iter()
        .map(|run| run.name.as_str())
        .collect::<Vec<_>>()
        .join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::case::{Fidelity, GoldMeta, OutreachFacts};
    use crate::fixture;
    use crate::report::{Adjudications, ReportOptions, Ruling, Verdict};
    use crate::run::UsageTotals;
    use serde_json::{Value, json};
    use squelch_core::triage::context::ContextSnapshot;
    use squelch_core::triage::decision::{MessageDestination, RecordProposal};

    /// What a decision says about placement, then its outreach.
    #[derive(Clone, Copy, Default)]
    struct P {
        fye: bool,
        reading: bool,
        push: bool,
        outreach: Option<(&'static str, &'static str)>,
    }

    const FYE: P = P {
        fye: true,
        reading: false,
        push: false,
        outreach: None,
    };
    const NOISE: P = P { fye: false, ..FYE };
    const READING: P = P {
        reading: true,
        ..NOISE
    };

    fn called(p: P, kind: &'static str, wanted: &'static str) -> P {
        P {
            outreach: Some((kind, wanted)),
            ..p
        }
    }

    fn decide(id: i64, p: P) -> MessageDecision {
        let mut decision = fixture::gold(id, "synthetic", p.fye);
        decision.destinations = if p.reading {
            vec![MessageDestination::Reading]
        } else {
            vec![]
        };
        decision.notification.importance = if p.push { 90 } else { 10 };
        decision.outreach = p
            .outreach
            .map(|(kind, wanted)| fixture::pitch(kind, wanted));
        decision
    }

    fn case(id: i64, first: Option<bool>, gold: P) -> Case {
        let as_of = "2026-09-25T12:00:00Z".parse().unwrap();
        Case {
            id,
            thread_id: format!("t{id}"),
            as_of,
            trigger: "arrival".into(),
            fidelity: Fidelity::Exact,
            fidelity_notes: vec![],
            tags: vec!["fye".into()],
            outreach: first.map(|first_contact| OutreachFacts {
                first_contact,
                uncertain: vec![],
            }),
            context: ContextSnapshot {
                message_id: id,
                initial: json!({"message": {"id": id, "body": "synthetic"}}),
                ..Default::default()
            },
            gold: decide(id, gold),
            gold_meta: GoldMeta {
                model: "claude-opus-5-5".into(),
                prompt_version: "agent-triage-v26".into(),
                model_turns: 1,
                tool_calls: 0,
                usage: vec![],
                decided_at: as_of,
            },
            subject: format!("Subject {id}"),
            from_addr: format!("sender{id}@corp.example"),
        }
    }

    fn run_of(name: &str, meta: Value, rows: &[(i64, u32, Option<P>)]) -> RunData {
        RunData {
            name: name.into(),
            dir: name.into(),
            meta,
            rows: rows
                .iter()
                .map(|&(id, rep, p)| ResultRow {
                    prompt_id: id.to_string(),
                    rep,
                    tags: vec!["fye".into()],
                    weight: 1.0,
                    model: "m".into(),
                    status: if p.is_some() { "ok" } else { "failed" }.into(),
                    failure: None,
                    decision: p.map(|p| decide(id, p)),
                    usage: UsageTotals::default(),
                    calls: vec![],
                    model_turns: 1,
                    tool_calls: 0,
                    latency_s: 1.0,
                    grade: BTreeMap::new(),
                    scorer_version: 0,
                })
                .collect(),
            errors: vec![],
            prices: None,
            model: "m".into(),
        }
    }

    fn candidate_meta() -> Value {
        json!({"prompt_version": "agent-triage-v28", "outreach_facts": 9, "dataset": "/x/set"})
    }

    fn baseline_meta() -> Value {
        json!({"prompt_version": "agent-triage-v26", "dataset": "/x/set/pre-outreach"})
    }

    /// 1-5 are first contact, 6 and 7 the control, 8 uncertain.
    /// 1: gold FYE + push, a person's mail. 2: gold FYE. 3: gold FYE, with a
    /// record. 4: gold Reading only. 5: gold Noise. 6, 7: gold FYE.
    fn mailbox() -> Vec<Case> {
        let mut cases = vec![
            case(1, Some(true), P { push: true, ..FYE }),
            case(2, Some(true), FYE),
            case(
                3,
                Some(true),
                P {
                    reading: true,
                    ..FYE
                },
            ),
            case(4, Some(true), READING),
            case(5, Some(true), NOISE),
            case(6, Some(false), FYE),
            case(7, Some(false), FYE),
            case(8, Some(true), FYE),
        ];
        cases[0].gold.kinds = vec![EmailKind::Correspondence];
        cases[2].gold.records = vec![RecordProposal::FinancialUpdate {
            institution: "Corp Bank".into(),
            description: "A renewal notice".into(),
            evidence: vec![],
        }];
        cases[7].outreach.as_mut().unwrap().uncertain = vec!["calendar".into()];
        cases
    }

    /// 1: kept in FYE, no longer pushes. 2: to Noise. 3: up to date in FYE,
    /// only out of Reading. 4: to Noise. 5: up to FYE. 6: kept. 7: to Noise.
    fn candidate() -> RunData {
        run_of(
            "after",
            candidate_meta(),
            &[
                (1, 0, Some(called(FYE, "sales", "unsure"))),
                (2, 0, Some(called(NOISE, "sales", "unlikely"))),
                (3, 0, Some(FYE)),
                (4, 0, Some(called(NOISE, "recruiting", "unlikely"))),
                (5, 0, Some(called(FYE, "press", "likely"))),
                (6, 0, Some(FYE)),
                (7, 0, Some(NOISE)),
                (8, 0, Some(NOISE)),
            ],
        )
    }

    fn baseline() -> RunData {
        run_of(
            "before",
            baseline_meta(),
            &[
                (1, 0, Some(P { push: true, ..FYE })),
                (2, 0, Some(NOISE)),
                (
                    3,
                    0,
                    Some(P {
                        reading: true,
                        ..FYE
                    }),
                ),
                (4, 0, Some(READING)),
                (5, 0, Some(NOISE)),
                (6, 0, Some(FYE)),
                (7, 0, None),
            ],
        )
    }

    fn report_on(
        cases: &[Case],
        runs: &[RunData],
        owner: &Adjudications,
        options: &ReportOptions,
    ) -> (OutreachReport, String) {
        let report =
            crate::report::build("set", cases, &Value::Null, runs, owner, options, None, "")
                .unwrap();
        let text = crate::report::render(&report);
        (report.outreach, text)
    }

    fn counts(rate: &Rate) -> (usize, usize) {
        (rate.hits, rate.n)
    }

    #[test]
    fn unlabeled_runs_report_changes_the_buried_set_and_a_control() {
        let options = ReportOptions {
            baseline: Some("before".into()),
            ..Default::default()
        };
        let (report, text) = report_on(
            &mailbox(),
            &[candidate(), baseline()],
            &Adjudications::default(),
            &options,
        );
        assert_eq!((report.first, report.known, report.uncertain), (5, 2, 1));
        let after = &report.runs[0];
        assert_eq!(after.set_aside, 1, "the uncertain case");
        let first = &after.first;
        assert_eq!((first.cases, first.rows, first.failed), (5, 5, 0));
        assert_eq!(counts(&first.outreach), (4, 5));
        assert_eq!(
            first.kinds,
            BTreeMap::from([
                ("press".to_owned(), [1, 0, 0]),
                ("recruiting".to_owned(), [0, 0, 1]),
                ("sales".to_owned(), [0, 1, 1]),
            ])
        );
        assert_eq!(counts(&first.changes["fye"].lost), (1, 3));
        assert_eq!(counts(&first.changes["fye"].gained), (1, 2));
        assert_eq!(counts(&first.changes["reading"].lost), (2, 2));
        assert_eq!(counts(&first.changes["push"].lost), (1, 1));
        assert_eq!(counts(&first.changes["push"].gained), (0, 4));
        assert_eq!(counts(&first.reading_to_noise), (1, 1));
        assert_eq!(counts(&first.changed), (5, 5));

        // Buried: 1 (push) and 2 (FYE). Not 3, still in FYE; not 4 or 5,
        // which gold never put in front of the owner. Correspondence leads.
        assert_eq!(counts(&first.buried), (2, 3));
        assert_eq!(counts(&first.buried_correspondence), (1, 1));
        assert_eq!(counts(&first.buried_records), (0, 1));
        let rows: Vec<_> = first
            .buried_rows
            .iter()
            .map(|b| (b.case, b.lost.clone(), b.correspondence, b.in_baseline))
            .collect();
        assert_eq!(
            rows,
            vec![
                (1, vec!["push"], true, Some(false)),
                (2, vec!["fye"], false, Some(true)),
            ]
        );
        // The baseline buries 2 as well: paired, only 1 is new.
        let buried = first.buried_delta.unwrap();
        assert_eq!(buried.n, 3);
        assert!((buried.mean - 1.0 / 3.0).abs() < 1e-9);
        let changed = first.changed_delta.unwrap();
        assert!((changed.mean - 0.8).abs() < 1e-9, "{changed:?}");

        // The control, with the case the baseline failed left uncompared.
        let known = &after.known;
        assert_eq!(counts(&known.changed), (1, 2));
        assert_eq!(counts(&known.buried), (1, 2));
        assert_eq!(known.buried_rows[0].in_baseline, None);
        assert_eq!(known.changed_delta.unwrap().n, 1);
        let before = &report.runs[1];
        assert_eq!((before.known.rows, before.known.failed), (1, 1));
        assert_eq!(counts(&before.first.buried), (1, 3));

        for expected in [
            "5 first-contact cases, 2 not first contact (the control). Set aside: 1 uncertain, 0",
            "| after | 5 | 5 | 0 | 0.800 [",
            "(4/5) | all: 1 / 1 / 2; press: 1 / 0 / 0; recruiting: 0 / 0 / 1; sales: 0 / 1 / 1 |",
            "before: prompt agent-triage-v26 does not assess outreach",
            "| before | 5 | 5 | 0 | not assessed by its prompt | not assessed by its prompt |",
            "1 of 2 compared (2 buried)",
            "0 of 0 compared (1 buried)",
            "- 1 rep 0: lost push; correspondence; outreach sales (unsure); not buried by the baseline",
            "- 2 rep 0: lost fye; outreach sales (unlikely); also buried by the baseline",
            "- 7 rep 0: lost fye; not called outreach\n",
        ] {
            assert!(text.contains(expected), "{expected}\nin\n{text}");
        }
        // Names only under --diff, like the rest of the report.
        assert!(!text.contains("sender1@corp.example"));
        let options = ReportOptions {
            diff: Some("after".into()),
            ..options
        };
        let (_, text) = report_on(
            &mailbox(),
            &[candidate(), baseline()],
            &Adjudications::default(),
            &options,
        );
        assert!(
            text.contains(
                "from sender1@corp.example: Subject 1; run's reason: A stranger offering something"
            ),
            "{text}"
        );
    }

    /// Losing Reading is burial only for mail gold showed the owner, and only
    /// when FYE does not still hold it.
    #[test]
    fn what_counts_as_buried() {
        let lost = |gold: P, run: P| {
            let gold = decide(1, gold);
            let run = decide(1, run);
            lost_placements(&crate::score::score(
                &gold,
                Some(&run),
                &Default::default(),
                &Default::default(),
            ))
        };
        let both = P {
            reading: true,
            ..FYE
        };
        let pushed = P {
            push: true,
            ..READING
        };
        assert_eq!(lost(FYE, NOISE), vec!["fye"]);
        assert_eq!(lost(FYE, READING), vec!["fye"]);
        assert_eq!(lost(both, NOISE), vec!["fye", "reading"]);
        assert_eq!(lost(pushed, NOISE), vec!["reading", "push"]);
        for (gold, run) in [
            (FYE, FYE),
            (both, FYE),
            (pushed, P { push: true, ..FYE }),
            (READING, NOISE),
            (NOISE, NOISE),
            (FYE, P { push: true, ..both }),
        ] {
            assert_eq!(lost(gold, run), Vec::<&str>::new());
        }
    }

    /// Reps count once per case, failed reps not at all, and a ruling that
    /// the candidate was right takes its case out of the buried set.
    #[test]
    fn reps_failures_and_rulings() {
        let cases = [case(1, Some(true), FYE), case(2, Some(true), FYE)];
        let run = run_of(
            "after",
            candidate_meta(),
            &[
                (1, 0, Some(NOISE)),
                (1, 1, Some(FYE)),
                (1, 2, None),
                (2, 0, Some(FYE)),
            ],
        );
        let none = Adjudications::default();
        let runs = [run];
        let (report, _) = report_on(&cases, &runs, &none, &Default::default());
        let side = &report.runs[0].first;
        assert_eq!((side.cases, side.rows, side.failed), (2, 3, 1));
        assert_eq!(counts(&side.buried), (1, 3));
        let estimate = side.buried.estimate.unwrap();
        assert_eq!(estimate.n, 2);
        assert!((estimate.mean - 0.25).abs() < 1e-9, "half of one of two");
        let ruled = Adjudications::from_rulings(&[Ruling {
            case_id: 1,
            field: "fye".into(),
            verdict: Verdict::Candidate,
            run: "after".into(),
            value: json!(false),
            at: "2026-09-26T00:00:00Z".parse().unwrap(),
        }]);
        let (report, _) = report_on(&cases, &runs, &ruled, &Default::default());
        assert_eq!(report.runs[0].first.buried.hits, 0);
    }

    fn label(case_id: i64, outreach: bool, kind: Option<&str>, wanted: bool) -> Label {
        Label {
            case_id,
            outreach,
            kind: kind.map(|kind| serde_json::from_value(json!(kind)).unwrap()),
            wanted,
        }
    }

    #[test]
    fn without_labels_every_accuracy_number_is_unavailable() {
        let none = Adjudications::default();
        let (_, text) = report_on(&mailbox(), &[candidate()], &none, &Default::default());
        let labels = text.split("### Against the owner's labels").nth(1).unwrap();
        assert!(labels.contains("Unavailable: no case is labeled"));
        let labels = labels.split("\n## ").next().unwrap();
        assert!(
            !labels.contains('|') && !labels.contains("0.000") && !labels.contains("1.000"),
            "no table, so nothing that reads as a score: {labels}"
        );
        // A label on a case no run decided is not a score either.
        let mut owner = Adjudications::default();
        for label in [label(5, true, None, false), label(99, true, None, true)] {
            owner.labels.insert(label.case_id, label);
        }
        let run = run_of("after", candidate_meta(), &[(1, 0, Some(FYE))]);
        let (report, text) = report_on(&mailbox(), &[run], &owner, &Default::default());
        assert_eq!((report.labels, report.stray_labels), (1, 1));
        for expected in [
            "1 label(s) name no case",
            "| outreach precision | unavailable (0 rows) |",
            "| outreach recall | unavailable (0 rows) |",
            "| wanted agrees | unavailable (0 rows) |",
            "| **wanted mail buried** | unavailable (0 rows) |",
            "off first contact, cases (the application cannot catch these) | unavailable (0 cases) |",
        ] {
            assert!(text.contains(expected), "{expected}\nin\n{text}");
        }
    }

    #[test]
    fn labels_give_precision_recall_wanted_and_the_cost_in_wanted_mail() {
        let mut owner = Adjudications::default();
        for label in [
            // A person the model called a sales pitch.
            label(1, false, None, true),
            label(2, true, Some("sales"), false),
            // Outreach the model did not call.
            label(3, true, Some("services"), false),
            label(4, true, Some("partnership"), true),
            label(5, true, Some("press"), true),
            // Off first contact: one pitch the application calls known, and
            // wanted mail that is not outreach.
            label(6, true, None, false),
            label(7, false, None, true),
        ] {
            owner.labels.insert(label.case_id, label);
        }
        let runs = [candidate(), baseline()];
        let (report, text) = report_on(&mailbox(), &runs, &owner, &Default::default());
        let labeled = &report.runs[0].labeled;
        assert_eq!(
            (labeled.first, labeled.known, labeled.known_outreach),
            (5, 2, 1)
        );
        assert_eq!(counts(&labeled.precision), (3, 4));
        assert!((labeled.precision.estimate.unwrap().mean - 0.75).abs() < 1e-9);
        assert_eq!(counts(&labeled.recall), (3, 4), "6 is not the model's miss");
        assert_eq!(counts(&labeled.kind), (2, 3));
        assert_eq!(counts(&labeled.wanted), (2, 3));
        assert_eq!(labeled.wanted_table, [[1, 0, 1], [0, 0, 1]]);
        // Gold showed 1 and 7, and the run buries both.
        assert_eq!(counts(&labeled.wanted_buried), (2, 2));
        // 4 and 7 are in Noise, of 1, 4, 5 and 7. Gold left 5 there.
        assert_eq!(labeled.wanted_noise.map(|r| counts(&r)), [(2, 4), (1, 4)]);
        // 2, 3 and 6 are unwanted pitches: the run clears 2 from FYE.
        assert_eq!(labeled.unwanted_fye.map(|r| counts(&r)), [(2, 3), (3, 3)]);
        assert_eq!(labeled.unwanted_push.map(|r| counts(&r)), [(0, 3), (0, 3)]);
        // The baseline has placements to judge and no assessment to.
        let before = &report.runs[1].labeled;
        assert_eq!(
            (before.precision.n, before.recall.n, before.kind.n),
            (0, 0, 0)
        );
        assert_eq!(counts(&before.wanted_buried), (0, 1));
        for expected in [
            "(3/4) | not assessed by its prompt |",
            "labeled wanted: model said likely / unsure / unlikely, rows | 1 / 0 / 1 | not assessed",
            "| 1 of 2 | 1 of 1 |",
            "(2/4); gold: ",
        ] {
            assert!(text.contains(expected), "{expected}\nin\n{text}");
        }
        // Were 1 outreach, the model's `unsure` there is no answer: it joins
        // the table and not the agreement, whichever way the owner leans.
        for wanted in [true, false] {
            owner.labels.insert(1, label(1, true, None, wanted));
            let (report, _) = report_on(&mailbox(), &runs, &owner, &Default::default());
            let labeled = &report.runs[0].labeled;
            assert_eq!(counts(&labeled.precision), (4, 4));
            assert_eq!(labeled.wanted_table[usize::from(!wanted)][1], 1);
            assert_eq!(counts(&labeled.wanted), (2, 3));
        }
    }

    /// A dataset or run without as-of facts never yields an outreach number,
    /// however much it looks like one.
    #[test]
    fn nothing_without_as_of_facts_reads_as_a_measurement() {
        let none = Adjudications::default();
        let mut old = mailbox();
        for case in &mut old {
            case.outreach = None;
            case.context.first_contact = true;
        }
        let (report, text) = report_on(&old, &[candidate()], &none, &Default::default());
        assert!(!report.measured() && report.runs.is_empty());
        assert!(
            text.contains("Not measured: none of this dataset's 8 cases"),
            "{text}"
        );
        assert!(!text.contains("### Buried") && !text.contains("### Against the owner's labels"));

        // On a good dataset: a v28 run with no facts, and one of no version.
        for meta in [
            json!({"prompt_version": "agent-triage-v28", "outreach_facts": 0}),
            json!({"prompt_version": "agent-triage-v28"}),
            json!({"outreach_facts": 8}),
        ] {
            let run = run_of("bare", meta, &[(2, 0, Some(NOISE))]);
            let (report, text) = report_on(&mailbox(), &[run], &none, &Default::default());
            assert_eq!(report.runs[0].measures, Measures::Nothing);
            assert_eq!(report.runs[0].first.rows, 0);
            assert!(text.contains("bare: not measured"), "{text}");
            assert!(text.contains("No run here measures outreach"), "{text}");
        }
        // A baseline that read the full contexts is named as unclean.
        let mut dirty = baseline();
        dirty.meta["dataset"] = json!("/x/set");
        for (run, unclean) in [(dirty, true), (baseline(), false)] {
            let (_, text) = report_on(&mailbox(), &[run], &none, &Default::default());
            assert_eq!(text.contains("not a clean baseline"), unclean, "{text}");
        }
    }

    /// Against another run instead of gold: its placements are the standard,
    /// it is not scored itself, and labels still apply.
    #[test]
    fn a_reference_run_stands_in_for_gold() {
        let mut owner = Adjudications::default();
        owner.labels.insert(1, label(1, false, None, true));
        let options = ReportOptions {
            reference: Some("before".into()),
            ..Default::default()
        };
        let runs = [candidate(), baseline()];
        let (report, text) = report_on(&mailbox(), &runs, &owner, &options);
        assert_eq!(report.runs.len(), 1);
        let after = &report.runs[0];
        // The reference already keeps 2 out of FYE: only 1 is buried by it.
        assert_eq!(
            after
                .first
                .buried_rows
                .iter()
                .map(|b| b.case)
                .collect::<Vec<_>>(),
            vec![1]
        );
        assert_eq!(counts(&after.labeled.wanted_buried), (1, 1));
        assert!(text.contains("### Placement changes against reference"));
    }

    #[test]
    fn labels_are_read_strictly_and_the_last_one_wins() {
        let dir = fixture::temp_dir("labels");
        assert!(load_labels(&dir).unwrap().is_empty());
        let line = serde_json::to_string(&case(1, Some(true), FYE)).unwrap();
        std::fs::write(dir.join(crate::export::CASES_FILE), line + "\n").unwrap();
        add_label(&dir, &label(1, true, Some("favor_ask"), true)).unwrap();
        add_label(&dir, &label(1, false, None, false)).unwrap();
        assert!(add_label(&dir, &label(2, true, None, true)).is_err());
        assert!(add_label(&dir, &label(1, false, Some("sales"), true)).is_err());
        let labels = load_labels(&dir).unwrap();
        assert_eq!(labels[&1], label(1, false, None, false));
        let path = dir.join(LABELS_FILE);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        for bad in [
            r#"{"case_id":1,"outreach":true}"#,
            r#"{"case_id":1,"outreach":true,"wanted":"yes"}"#,
            r#"{"case_id":1,"outreach":true,"wanted":true,"knid":"sales"}"#,
            r#"{"case_id":1,"outreach":true,"wanted":true,"kind":"vendor"}"#,
            r#"{"case_id":1,"outreach":false,"wanted":true,"kind":"sales"}"#,
            r#"{"case_id":1,"outr"#,
        ] {
            std::fs::write(&path, bad).unwrap();
            let error = load_labels(&dir).unwrap_err().to_string();
            assert!(error.contains("line 1"), "{bad}: {error}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
