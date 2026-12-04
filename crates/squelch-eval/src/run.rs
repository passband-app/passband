//! `squelch-eval run`: replay a dataset through the production `run_agent`
//! with a candidate model, one `(case, rep)` at a time.
//!
//! Every request goes to the candidate's provider and is PAID. [`consent`]
//! names the volume and the endpoint and refuses without `--yes`.
use crate::asof::{AsOfData, AsOfReader, open_snapshot_sql};
use crate::case::{Case, Cohort, Fidelity, first_user_message, prompt_version_number, read_cases};
use crate::export::{CASES_FILE, MANIFEST_FILE, SNAPSHOT_FILE, user_message_sizes};
use crate::pricing::{Prices, builtin};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use squelch_core::config::Stage2Provider;
use squelch_core::store::SqliteStore;
use squelch_core::triage::agent::{
    AgentConnection, prepare_initial_context, prompt_version, run_agent,
};
use squelch_core::triage::agent_config::AgentTriageConfig;
use squelch_core::triage::decision::MessageDecision;
use squelch_core::triage::llm::{self, Usage};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const CANDIDATES_FILE: &str = "candidates.toml";
pub const RESULTS_FILE: &str = "results.jsonl";
pub const ERRORS_FILE: &str = "errors.jsonl";
pub const RUN_FILE: &str = "run.json";
pub const TRACES_DIR: &str = "traces";
/// Attempts per `(case, rep)` for infrastructure failures.
pub const MAX_ATTEMPTS: u32 = 3;
/// Default smallest per-stratum sample, so a rare stratum still says
/// something. `--floor` raises it to take the rare strata whole.
pub const SAMPLE_FLOOR: usize = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Anthropic,
    Openai,
}

/// One `[candidate.<name>]` table. The API key itself is never stored: only
/// the name of the environment variable that holds it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub provider: Provider,
    pub model: String,
    /// Full endpoint; default is the provider's production URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// USD per million tokens; see [`Candidate::prices`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_5m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h: Option<f64>,
    /// Send every call through the Message Batches API (`batch.rs`), at half
    /// of every price above. Anthropic only. Set here or with `run --batch`;
    /// a batch run gets a run directory of its own, so its costs never mix
    /// with a live run's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub batch: bool,
}

/// The Batch API's discount on every token class, cache reads and writes
/// included.
pub const BATCH_PRICE_MULT: f64 = 0.5;

/// How long one agent turn may wait in batch mode: a batch usually ends in
/// minutes and may take up to a day; this is the per-turn ceiling the agent
/// enforces itself (its whole-run deadline is capped at a day).
pub const BATCH_TURN_TIMEOUT_SECS: u64 = 6 * 3600;

impl Candidate {
    pub fn stage2_provider(&self) -> Stage2Provider {
        match self.provider {
            Provider::Anthropic => Stage2Provider::Anthropic,
            Provider::Openai => Stage2Provider::OpenAI,
        }
    }

    pub fn url(&self) -> String {
        self.url
            .clone()
            .unwrap_or_else(|| llm::provider_url(self.stage2_provider()).to_owned())
    }

    /// The candidate's own `input`/`output` (cache prices derived unless
    /// given), else the built-in table with any per-field override. None
    /// means unpriced, never free.
    pub fn prices(&self) -> Option<Prices> {
        let mut prices = match (self.input, self.output) {
            (Some(input), Some(output)) => Prices::from_input_output(input, output),
            _ => builtin(&self.model)?,
        };
        if let Some(value) = self.cache_read {
            prices.cache_read = value;
        }
        if let Some(value) = self.cache_write_5m {
            prices.cache_write_5m = value;
        }
        if let Some(value) = self.cache_write_1h {
            prices.cache_write_1h = value;
        }
        if self.batch {
            prices.input *= BATCH_PRICE_MULT;
            prices.output *= BATCH_PRICE_MULT;
            prices.cache_read *= BATCH_PRICE_MULT;
            prices.cache_write_5m *= BATCH_PRICE_MULT;
            prices.cache_write_1h *= BATCH_PRICE_MULT;
        }
        Some(prices)
    }
}

#[derive(Debug, Default, Deserialize)]
struct CandidatesFile {
    #[serde(default)]
    candidate: BTreeMap<String, Candidate>,
}

pub const CANDIDATES_TEMPLATE: &str = r#"# squelch-eval candidates: one table per candidate, used as
#   squelch-eval run --candidate NAME
#
# The API key is never written here. `api_key_env` names the environment
# variable that holds it.
#
# Prices are USD per million tokens. First-party Claude models are built in;
# any other model needs `input` and `output`. Unless given, cache reads cost
# 0.1x input, 5 minute cache writes 1.25x and 1 hour writes 2x.
#
# [candidate.production]
# provider = "anthropic"
# model = "claude-opus-5-5"
# api_key_env = "ANTHROPIC_API_KEY"
# effort = "xhigh"               # mirrors the daemon's stage2 default
#
# [candidate.haiku]
# provider = "anthropic"
# model = "claude-haiku-4-5"     # no effort line: Haiku 4.5 has no effort support and sending the field is a 400
# api_key_env = "ANTHROPIC_API_KEY"
#
# [candidate.sonnet-low]
# provider = "anthropic"
# model = "claude-sonnet-5-5"
# api_key_env = "ANTHROPIC_API_KEY"
# effort = "low"
#
# [candidate.other-provider]
# provider = "openai"            # any OpenAI-compatible chat completions API
# model = "vendor-model-name"
# url = "https://api.example.com/v1/chat/completions"
# api_key_env = "EXAMPLE_API_KEY"
# input = 0.50
# output = 2.00
# cache_read = 0.05
"#;

/// Write `candidates.toml` with commented examples unless it exists. Returns
/// the path and whether it was written.
pub fn init(root: &Path) -> Result<(PathBuf, bool)> {
    crate::refuse_repo_path(root)?;
    crate::private_dir(root)?;
    let path = root.join(CANDIDATES_FILE);
    if path.exists() {
        return Ok((path, false));
    }
    crate::private_write(&path, CANDIDATES_TEMPLATE.as_bytes())?;
    Ok((path, true))
}

pub fn load_candidates(root: &Path) -> Result<BTreeMap<String, Candidate>> {
    let path = root.join(CANDIDATES_FILE);
    let text = std::fs::read_to_string(&path).with_context(|| {
        format!(
            "read {}; `squelch-eval init` writes one with examples",
            path.display()
        )
    })?;
    let file: CandidatesFile =
        toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    Ok(file.candidate)
}

/// Which reconstructions to replay. Each level includes the ones above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FidelityFilter {
    Exact,
    /// Exact and reconstructed: everything but suspect.
    #[default]
    Reconstructed,
    All,
}

impl FidelityFilter {
    pub fn admits(self, fidelity: Fidelity) -> bool {
        match self {
            Self::Exact => fidelity == Fidelity::Exact,
            Self::Reconstructed => fidelity != Fidelity::Suspect,
            Self::All => true,
        }
    }
}

/// Which side of first contact to replay. Applied before sampling, so a
/// sample of one side is stratified within it and weighted back to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ContactFilter {
    #[default]
    All,
    /// First contact at T, on dated facts.
    First,
    /// Not first contact: the control.
    Known,
}

impl ContactFilter {
    pub fn admits(self, case: &Case) -> bool {
        match self {
            Self::All => true,
            Self::First => case.cohort() == Cohort::First,
            Self::Known => case.cohort() == Cohort::Known,
        }
    }

    /// Refuses to pick a side of a dataset that does not record one: every
    /// case in it would silently count as neither.
    pub fn check(self, cases: &[Case]) -> Result<()> {
        if self != Self::All && cases.iter().all(|c| c.cohort() == Cohort::Unmeasured) {
            bail!(
                "this dataset was exported before outreach facts, so no case says whether it was first contact; export it again"
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StratumSample {
    pub size: usize,
    pub sampled: usize,
    pub weight: f64,
}

/// A stratified sample: `(index into cases, weight)` in case-id order, and
/// the per-stratum arithmetic behind the weights.
#[derive(Debug, Clone)]
pub struct Selection {
    pub picks: Vec<(usize, f64)>,
    pub strata: BTreeMap<String, StratumSample>,
}

/// Stratified by `tags[0]`: every stratum gets `min(size, max(floor,
/// round(n * share)))` cases, each weighted `size / sampled`. Deterministic
/// for (cases, n, seed), so two candidates replay the same cases.
pub fn sample_cases(cases: &[Case], n: usize, seed: u64, floor: usize) -> Selection {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, case) in cases.iter().enumerate() {
        let stratum = case.tags.first().cloned().unwrap_or_else(|| "other".into());
        groups.entry(stratum).or_default().push(index);
    }
    let total = cases.len().max(1) as f64;
    let mut picks = Vec::new();
    let mut strata = BTreeMap::new();
    for (position, (stratum, mut members)) in groups.into_iter().enumerate() {
        let size = members.len();
        let share = (n as f64 * size as f64 / total).round() as usize;
        let take = size.min(share.max(floor));
        members.sort_by_key(|&index| cases[index].id);
        let stream = seed ^ (position as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        crate::SplitMix64::new(stream).shuffle(&mut members);
        let weight = size as f64 / take as f64;
        picks.extend(members.into_iter().take(take).map(|index| (index, weight)));
        strata.insert(
            stratum,
            StratumSample {
                size,
                sampled: take,
                weight,
            },
        );
    }
    picks.sort_by_key(|&(index, _)| cases[index].id);
    Selection { picks, strata }
}

/// Exactly `n` cases (or every case, when there are fewer), spread as evenly
/// as the strata allow: each stratum gets an equal share, capped at its size,
/// and what a small stratum cannot use goes to the others. Each pick is
/// weighted `size / sampled`, so a weighted mean reads as the mailbox's own
/// mix. For a fixed budget this covers the rare, costly classes (FYE, auth,
/// restricted) as well as the common ones, which a proportional sample would
/// starve. Deterministic for (cases, n, seed), with the same per-stratum
/// shuffle as [`sample_cases`].
pub fn sample_total(cases: &[Case], n: usize, seed: u64) -> Selection {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, case) in cases.iter().enumerate() {
        let stratum = case.tags.first().cloned().unwrap_or_else(|| "other".into());
        groups.entry(stratum).or_default().push(index);
    }
    // Water-filling: hand out one case at a time to the stratum with the
    // fewest so far that still has cases, ties to the larger stratum, then
    // by name, so the allocation is deterministic.
    let sizes: Vec<(String, usize)> = groups.iter().map(|(k, v)| (k.clone(), v.len())).collect();
    let mut takes = vec![0usize; sizes.len()];
    let budget = n.min(cases.len());
    for _ in 0..budget {
        let next = (0..sizes.len())
            .filter(|&i| takes[i] < sizes[i].1)
            .min_by(|&a, &b| {
                takes[a]
                    .cmp(&takes[b])
                    .then(sizes[b].1.cmp(&sizes[a].1))
                    .then(sizes[a].0.cmp(&sizes[b].0))
            });
        match next {
            Some(i) => takes[i] += 1,
            None => break,
        }
    }
    let mut picks = Vec::new();
    let mut strata = BTreeMap::new();
    for (position, ((stratum, mut members), take)) in groups.into_iter().zip(takes).enumerate() {
        let size = members.len();
        if take == 0 {
            strata.insert(
                stratum,
                StratumSample {
                    size,
                    sampled: 0,
                    weight: 0.0,
                },
            );
            continue;
        }
        members.sort_by_key(|&index| cases[index].id);
        let stream = seed ^ (position as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        crate::SplitMix64::new(stream).shuffle(&mut members);
        let weight = size as f64 / take as f64;
        picks.extend(members.into_iter().take(take).map(|index| (index, weight)));
        strata.insert(
            stratum,
            StratumSample {
                size,
                sampled: take,
                weight,
            },
        );
    }
    picks.sort_by_key(|&(index, _)| cases[index].id);
    Selection { picks, strata }
}

/// Summed over a `(case, rep)`'s calls.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageTotals {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    /// Present only when some call reported the TTL split.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_creation_1h_input_tokens: Option<u64>,
}

impl UsageTotals {
    pub fn sum(calls: &[Usage]) -> Self {
        let mut total = Self::default();
        for call in calls {
            total.input_tokens += call.input_tokens;
            total.output_tokens += call.output_tokens;
            total.cache_read_input_tokens += call.cache_read_input_tokens;
            total.cache_creation_input_tokens += call.cache_creation_input_tokens;
            if let Some(split) = call.cache_creation {
                *total.cache_creation_1h_input_tokens.get_or_insert(0) +=
                    split.ephemeral_1h_input_tokens;
            }
        }
        total
    }
}

/// One graded `(case, rep)` in `results.jsonl`. Field names are a contract
/// with `report`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResultRow {
    pub prompt_id: String,
    pub rep: u32,
    pub tags: Vec<String>,
    pub weight: f64,
    pub model: String,
    /// `ok` or `failed`.
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<MessageDecision>,
    pub usage: UsageTotals,
    pub calls: Vec<Usage>,
    pub model_turns: usize,
    pub tool_calls: usize,
    pub latency_s: f64,
    pub grade: BTreeMap<String, f64>,
    /// [`crate::score::SCORER_VERSION`] that wrote `grade`; 0 for rows from
    /// before the scorer existed. `report` re-scores regardless.
    #[serde(default)]
    pub scorer_version: u32,
}

/// One infrastructure failure in `errors.jsonl`: never scored, retried.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorRow {
    pub prompt_id: String,
    pub rep: u32,
    pub attempt: u32,
    pub kind: String,
    /// `infra`, `config` or `harness`.
    pub class: String,
    /// Billed even though it failed; `report` counts it in cost.
    pub usage: UsageTotals,
    pub calls: Vec<Usage>,
    pub model_turns: usize,
    pub latency_s: f64,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    /// The candidate's answer: graded, `status: failed`.
    Model,
    /// Transport, rate limit, 5xx, or anything not about the answer: retried.
    Infra,
    /// Every case would fail the same way: abort the run.
    Config,
    /// `context_changed_during_run` means the as-of reader and the case
    /// disagree on a revision. That is a bug here, not a model result.
    Harness,
}

impl FailureClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Infra => "infra",
            Self::Config => "config",
            Self::Harness => "harness",
        }
    }
}

pub fn classify(kind: &str) -> FailureClass {
    if llm::is_config_failure(kind) {
        return FailureClass::Config;
    }
    match kind {
        "agent_turn_budget_exhausted"
        | "agent_tool_budget_exceeded"
        | "agent_review_budget_exceeded"
        | "agent_refused"
        | "agent_timeout"
        | "context_budget_exceeded" => FailureClass::Model,
        "context_changed_during_run" => FailureClass::Harness,
        _ => FailureClass::Infra,
    }
}

pub struct RunOptions {
    pub dataset: PathBuf,
    pub candidate_name: String,
    pub candidate: Candidate,
    pub reps: u32,
    pub concurrency: usize,
    /// `(n, seed)`.
    pub sample: Option<(usize, u64)>,
    /// `(n, seed)`: exactly n cases, spread across the strata
    /// ([`sample_total`]). Takes precedence over `sample`.
    pub sample_total: Option<(usize, u64)>,
    /// Smallest per-stratum sample ([`SAMPLE_FLOOR`] by default).
    pub sample_floor: usize,
    pub fidelity: FidelityFilter,
    pub contact: ContactFilter,
    /// Restrict to these case ids.
    pub cases: Vec<i64>,
    /// Overrides the candidate's effort.
    pub effort: Option<String>,
    /// The paid-call consent.
    pub yes: bool,
    /// First infra retry waits about this long, doubling, jittered.
    pub backoff: Duration,
    /// Stop scheduling once this run directory's observed spend reaches it.
    pub max_usd: Option<f64>,
}

#[derive(Debug, Default)]
pub struct RunSummary {
    pub dir: PathBuf,
    pub selected: usize,
    pub already_done: usize,
    pub ok: usize,
    pub failed: usize,
    pub infra_errors: usize,
    pub unfinished: usize,
    /// Observed spend in this run directory, all sessions, when priced.
    pub spent_usd: Option<f64>,
}

pub fn run_dir(dataset: &Path, name: &str, effort: Option<&str>) -> PathBuf {
    run_dir_for(dataset, name, effort, false)
}

/// [`run_dir`], with `+batch` on a batch run's label.
pub fn run_dir_for(dataset: &Path, name: &str, effort: Option<&str>, batch: bool) -> PathBuf {
    let mut label = match effort {
        Some(effort) => format!("{name}@{effort}"),
        None => name.to_owned(),
    };
    if batch {
        label.push_str("+batch");
    }
    dataset.join("runs").join(label)
}

pub fn is_loopback(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .is_some_and(|host| matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]" | "::1"))
}

/// The paid-call gate. Prints the volume and destination; refuses without
/// `yes`.
pub fn consent(
    cases: usize,
    reps: u32,
    pending: usize,
    model: &str,
    url: &str,
    yes: bool,
) -> Result<()> {
    let host = reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| url.to_owned());
    eprintln!("{cases} cases x {reps} reps on {model} via {host} ({pending} runs still to make)");
    if !yes {
        bail!("these are paid model calls; rerun with --yes to make them");
    }
    Ok(())
}

/// `(prompt_id, rep)` already in `results.jsonl`.
pub fn completed_keys(path: &Path) -> Result<BTreeSet<(String, u32)>> {
    let mut keys = BTreeSet::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(keys);
    };
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        // A torn last line (a crash mid-write) is not a completed key.
        if let Ok(row) = serde_json::from_str::<Value>(line)
            && let (Some(id), Some(rep)) = (row["prompt_id"].as_str(), row["rep"].as_u64())
        {
            keys.insert((id.to_owned(), rep as u32));
        }
    }
    Ok(keys)
}

/// Append one JSON line, creating the file owner-only, and never gluing onto
/// a torn last line.
pub fn append_line<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let fresh = !path.exists();
    let torn = !fresh
        && std::fs::read(path)
            .map(|bytes| bytes.last().is_some_and(|b| *b != b'\n'))
            .unwrap_or(false);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    if fresh {
        crate::set_mode(path, 0o600)?;
    }
    let mut line = serde_json::to_string(value)?;
    if torn {
        line.insert(0, '\n');
    }
    line.push('\n');
    file.write_all(line.as_bytes())?;
    Ok(())
}

fn git_sha() -> String {
    let dir = env!("CARGO_MANIFEST_DIR");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    match git(&["rev-parse", "HEAD"]) {
        Some(sha) => match git(&["status", "--porcelain"]) {
            Some(changes) if !changes.is_empty() => format!("{sha}-dirty"),
            _ => sha,
        },
        None => "unknown".into(),
    }
}

/// What one `(case, rep)` produced across its attempts.
struct PairOutcome {
    errors: Vec<ErrorRow>,
    row: Option<ResultRow>,
    abort: Option<String>,
    /// Never started: the budget was reached first.
    skipped: bool,
}

struct Shared<'a> {
    store: &'a SqliteStore,
    data: &'a AsOfData,
    config: AgentTriageConfig,
    http: reqwest::Client,
    url: String,
    api_key: String,
    candidate: &'a Candidate,
    effort: Option<String>,
    traces: PathBuf,
    backoff: Duration,
    /// Set when the budget is reached; pairs not yet started return at once.
    stop: std::sync::atomic::AtomicBool,
}

/// Observed spend already recorded in a run directory: every call on every
/// row and every failed attempt, at `prices`.
pub fn recorded_spend(dir: &Path, prices: &Prices) -> f64 {
    [RESULTS_FILE, ERRORS_FILE]
        .iter()
        .filter_map(|file| std::fs::read_to_string(dir.join(file)).ok())
        .flat_map(|text| {
            text.lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .collect::<Vec<_>>()
        })
        .flat_map(|line| {
            serde_json::from_value::<Vec<Usage>>(line["calls"].clone()).unwrap_or_default()
        })
        .map(|call| prices.cost(&call))
        .sum()
}

/// One progress line: counts, spend, elapsed and a naive eta.
pub struct Progress {
    pub total: usize,
    pub finished: usize,
    pub ok: usize,
    pub failed: usize,
    pub infra_errors: usize,
    pub spent: Option<f64>,
    pub elapsed: Duration,
}

/// `1h02m03s`, `2m05s`, `45s`.
pub fn clock(duration: Duration) -> String {
    let secs = duration.as_secs();
    match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m{s:02}s"),
        (h, m, s) => format!("{h}h{m:02}m{s:02}s"),
    }
}

impl Progress {
    pub fn line(&self) -> String {
        let eta = if self.finished == 0 {
            "eta unknown".to_owned()
        } else {
            let left = self.total.saturating_sub(self.finished) as f64;
            let per = self.elapsed.as_secs_f64() / self.finished as f64;
            format!("eta {}", clock(Duration::from_secs_f64(per * left)))
        };
        let spent = self
            .spent
            .map(|usd| format!(", ${usd:.4} so far"))
            .unwrap_or_default();
        format!(
            "squelch-eval: {}/{} done, {} ok, {} failed, {} infra errors{spent}, {} elapsed, {eta}",
            self.finished,
            self.total,
            self.ok,
            self.failed,
            self.infra_errors,
            clock(self.elapsed)
        )
    }
}

/// Every this many finished pairs, a progress line.
pub const PROGRESS_EVERY: usize = 25;
/// And at least this often while pairs run.
pub const PROGRESS_INTERVAL: Duration = Duration::from_secs(30);

/// The cases a run would replay, and its sample of them.
fn select(options: &RunOptions) -> Result<(Vec<Case>, Selection)> {
    let all = read_cases(&options.dataset.join(CASES_FILE))?;
    for id in &options.cases {
        if !all.iter().any(|case| case.id == *id) {
            bail!("no case {id} in {}", options.dataset.display());
        }
    }
    options.contact.check(&all)?;
    let cases: Vec<Case> = all
        .into_iter()
        .filter(|case| options.fidelity.admits(case.fidelity))
        .filter(|case| options.contact.admits(case))
        .filter(|case| options.cases.is_empty() || options.cases.contains(&case.id))
        .collect();
    let selection = match (options.sample_total, options.sample) {
        (Some((n, seed)), _) => sample_total(&cases, n, seed),
        (None, Some((n, seed))) => sample_cases(&cases, n, seed, options.sample_floor),
        (None, None) => Selection {
            picks: (0..cases.len()).map(|index| (index, 1.0)).collect(),
            strata: BTreeMap::new(),
        },
    };
    Ok((cases, selection))
}

/// `(index, weight, rep)` still to run: not yet in the run's results.
fn pending(
    options: &RunOptions,
    cases: &[Case],
    selection: &Selection,
    dir: &Path,
) -> Result<Vec<(usize, f64, u32)>> {
    let done = completed_keys(&dir.join(RESULTS_FILE))?;
    let mut pending = Vec::new();
    for &(index, weight) in &selection.picks {
        for rep in 0..options.reps {
            if !done.contains(&(cases[index].id.to_string(), rep)) {
                pending.push((index, weight, rep));
            }
        }
    }
    Ok(pending)
}

/// What a run would cost, from the gold runs' billed tokens.
#[derive(Debug, Clone, PartialEq)]
pub struct CostEstimate {
    pub cases: usize,
    /// `(case, rep)` runs still to make.
    pub pending: usize,
    /// USD at production's measured cache hit share; None when the manifest
    /// has none.
    pub expected: Option<f64>,
    /// USD if no prefix is ever a cache hit.
    pub uncached: f64,
    /// The gold models whose token counts this rests on, with run counts.
    pub gold_models: BTreeMap<String, usize>,
}

impl CostEstimate {
    pub fn lines(&self, model: &str) -> String {
        let golds = self
            .gold_models
            .iter()
            .map(|(model, n)| format!("{model} ({n})"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "estimate for {} run(s) over {} case(s) on {model}; no model was called\n\
             expected, at production's cache hit share: {}\n\
             with no cache hits at all: ${:.2}\n\
             Basis: what each case's own gold run was billed for, on {golds}, at this candidate's prices. \
             Input is scaled to today's context, and no call is assumed to have a smaller prompt than the newest gold prompt version's. \
             Not included: a different model's or effort's own output and turns, prompt text newer than any gold, and retries. \
             The figure is an estimate, so run with --max-usd (a batch run checks it only before it starts).",
            self.pending,
            self.cases,
            self.expected.map_or(
                "unavailable (the manifest has no cache hit share)".into(),
                |usd| { format!("${usd:.2}") }
            ),
            self.uncached,
        )
    }
}

fn prefix_tokens(usage: &Usage) -> u64 {
    usage.cache_read_input_tokens + usage.cache_creation_input_tokens
}

/// Cost a run without making it. No request, no key, nothing written.
///
/// Two corrections keep an old gold from making today's run look cheap: its
/// input grows by what today's context adds (the outreach facts), and its
/// cached prefix is at least the newest prompt version's median.
pub fn estimate(options: &RunOptions) -> Result<CostEstimate> {
    let Some(prices) = options.candidate.prices() else {
        bail!(
            "no price for {}; add input and output to its candidates.toml table",
            options.candidate.model
        );
    };
    let all = read_cases(&options.dataset.join(CASES_FILE))?;
    let version = |case: &Case| prompt_version_number(&case.gold_meta.prompt_version);
    let newest = all.iter().filter_map(version).max();
    let mut prefixes: Vec<u64> = all
        .iter()
        .filter(|case| version(case) == newest)
        .filter_map(|case| case.gold_meta.usage.first().map(prefix_tokens))
        .collect();
    prefixes.sort_unstable();
    let floor = prefixes.get(prefixes.len() / 2).copied().unwrap_or(0);
    let hit = std::fs::read_to_string(options.dataset.join(MANIFEST_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|manifest| manifest["production_cache_hit"]["share"].as_f64());
    let (cases, selection) = select(options)?;
    let effort = options.effort.clone().or(options.candidate.effort.clone());
    let dir = run_dir_for(
        &options.dataset,
        &options.candidate_name,
        effort.as_deref(),
        options.candidate.batch,
    );
    let pending = pending(options, &cases, &selection, &dir)?;
    let config = AgentTriageConfig::default();
    let mut estimate = CostEstimate {
        cases: selection.picks.len(),
        pending: pending.len(),
        expected: hit.map(|_| 0.0),
        uncached: 0.0,
        gold_models: BTreeMap::new(),
    };
    for &(index, _, _) in &pending {
        let case = &cases[index];
        let (now, then) = user_message_sizes(case, &config)?;
        let growth = now as f64 / then.max(1) as f64;
        *estimate
            .gold_models
            .entry(case.gold_meta.model.clone())
            .or_default() += 1;
        for usage in &case.gold_meta.usage {
            let call = Usage {
                input_tokens: (usage.input_tokens as f64 * growth).ceil() as u64,
                output_tokens: usage.output_tokens,
                cache_read_input_tokens: prefix_tokens(usage).max(floor),
                cache_creation_input_tokens: 0,
                cache_creation: None,
            };
            estimate.uncached += prices.projected_cost(&call, 0.0);
            if let (Some(hit), Some(expected)) = (hit, estimate.expected.as_mut()) {
                *expected += prices.projected_cost(&call, hit);
            }
        }
    }
    Ok(estimate)
}

/// Inside a dataset, so it is never mistaken for the newest one.
pub const PRE_OUTREACH_DIR: &str = "pre-outreach";

/// Write `<dataset>/pre-outreach`: the same cases with every outreach fact
/// taken out of their contexts ([`Case::without_outreach`]), for a build from
/// before cold outreach to run. That build would otherwise show its model
/// facts its own production never had. `contact` filters as it does for a
/// run, so the same `--total`, `--seed` and `--fidelity` pick the same cases
/// with the same weights in both. Calling it again rewrites the cases only,
/// so both sides can share one run directory. Returns the directory and its
/// case count.
pub fn pre_outreach(dataset: &Path, contact: ContactFilter) -> Result<(PathBuf, usize)> {
    crate::refuse_repo_path(dataset)?;
    let cases = read_cases(&dataset.join(CASES_FILE))?;
    if cases.iter().all(|c| c.cohort() == Cohort::Unmeasured) {
        bail!(
            "this dataset has no outreach facts to take out; it is already what an older build exports"
        );
    }
    let dir = dataset.join(PRE_OUTREACH_DIR);
    crate::private_dir(&dir)?;
    for file in [SNAPSHOT_FILE, MANIFEST_FILE] {
        let to = dir.join(file);
        if !to.exists() {
            std::fs::copy(dataset.join(file), &to)
                .with_context(|| format!("copy {file} to {}", dir.display()))?;
            crate::set_mode(&to, 0o600)?;
        }
    }
    let mut lines = String::new();
    let mut count = 0;
    for case in cases.iter().filter(|case| contact.admits(case)) {
        lines.push_str(&serde_json::to_string(&case.without_outreach())?);
        lines.push('\n');
        count += 1;
    }
    crate::private_write(&dir.join(CASES_FILE), lines.as_bytes())?;
    Ok((dir, count))
}

pub async fn run(options: &RunOptions) -> Result<RunSummary> {
    let (cases, selection) = select(options)?;
    let effort = options.effort.clone().or(options.candidate.effort.clone());
    let batch = options.candidate.batch;
    if batch && options.candidate.provider != Provider::Anthropic {
        bail!(
            "batch mode is the Anthropic Message Batches API; {} is not an Anthropic candidate",
            options.candidate_name
        );
    }
    let dir = run_dir_for(
        &options.dataset,
        &options.candidate_name,
        effort.as_deref(),
        batch,
    );
    let traces = dir.join(TRACES_DIR);
    crate::private_dir(&traces)?;
    let run_file = dir.join(RUN_FILE);
    if let Ok(previous) = std::fs::read_to_string(&run_file) {
        let previous: Value = serde_json::from_str(&previous)?;
        if previous["candidate"]["model"] != json!(options.candidate.model) {
            bail!(
                "{} holds a run of {}, not {}; use another candidate name",
                dir.display(),
                previous["candidate"]["model"],
                options.candidate.model
            );
        }
    }
    let pending = pending(options, &cases, &selection, &dir)?;
    let with_facts = selection
        .picks
        .iter()
        .filter(|(index, _)| cases[*index].cohort() != Cohort::Unmeasured)
        .count();
    let mut summary = RunSummary {
        dir: dir.clone(),
        selected: selection.picks.len(),
        already_done: selection.picks.len() * options.reps as usize - pending.len(),
        ..Default::default()
    };
    if pending.is_empty() {
        return Ok(summary);
    }
    let prices = options.candidate.prices();
    let mut spent = prices.as_ref().map(|prices| recorded_spend(&dir, prices));
    if let Some(max) = options.max_usd {
        let Some(already) = spent else {
            bail!(
                "--max-usd needs a price for {}; add input and output to its candidates.toml table",
                options.candidate.model
            );
        };
        if already >= max {
            bail!(
                "this run directory has already spent ${already:.4} of the ${max:.4} budget; raise --max-usd to continue"
            );
        }
    }
    let url = options.candidate.url();
    #[cfg(test)]
    if !is_loopback(&url) {
        bail!("tests only ever call a loopback provider");
    }
    consent(
        selection.picks.len(),
        options.reps,
        pending.len(),
        &options.candidate.model,
        &url,
        options.yes,
    )?;
    if with_facts < selection.picks.len() {
        eprintln!(
            "squelch-eval: {} of {} cases carry no as-of outreach facts (an older export), so this run does not measure cold outreach on them",
            selection.picks.len() - with_facts,
            selection.picks.len()
        );
    }
    let api_key = match &options.candidate.api_key_env {
        Some(var) => std::env::var(var)
            .with_context(|| format!("the candidate's key is read from ${var}, which is unset"))?,
        None => String::new(),
    };
    let snapshot = options.dataset.join(SNAPSHOT_FILE);
    let store = SqliteStore::open(&snapshot).context("open dataset snapshot")?;
    let data = AsOfData::load(&open_snapshot_sql(&snapshot)?)?;
    let started = Utc::now();
    let mut meta = json!({
        "candidate_name": options.candidate_name,
        "candidate": options.candidate,
        "effort": effort,
        "url": url,
        "dataset": options.dataset.display().to_string(),
        "reps": options.reps,
        "concurrency": options.concurrency,
        "fidelity": options.fidelity,
        "contact": options.contact,
        // What says this run measured outreach: `report` believes nothing
        // about outreach from a run without it.
        "outreach_facts": with_facts,
        "cases": selection.picks.len(),
        "sample": match (options.sample_total, options.sample) {
            (Some((n, seed)), _) => json!({
                "total": n, "seed": seed, "strata": selection.strata,
            }),
            (None, Some((n, seed))) => json!({
                "n": n, "seed": seed, "floor": options.sample_floor, "strata": selection.strata,
            }),
            (None, None) => Value::Null,
        },
        "batch": batch,
        // A replay always runs the flag-off prompt: `ContextSnapshot.understanding`
        // is never serialized, so every case reads back false.
        "prompt_version": prompt_version(false),
        "harness_git_sha": git_sha(),
        "started_at": started,
        "finished_at": Value::Null,
    });
    crate::private_write(&run_file, serde_json::to_string_pretty(&meta)?.as_bytes())?;
    // Production's config. (The October Fireworks runs also sent the effort
    // to OpenAI-compatible providers as `reasoning_effort`; that switch is not
    // in production, so such a candidate runs without one.)
    let mut config = AgentTriageConfig::default();
    // Batch mode: every case starts at once so their first turns share a
    // batch, the agent calls the local gateway instead of the provider, and a
    // turn may wait as long as a batch takes.
    let gateway = if batch {
        let base = crate::batch::upstream_base(&url)?;
        let gateway = crate::batch::start(
            base,
            reqwest::Client::new(),
            if cfg!(test) {
                crate::batch::Pacing {
                    quiet: std::time::Duration::from_millis(100),
                    poll: std::time::Duration::from_millis(10),
                }
            } else {
                crate::batch::Pacing::default()
            },
        )
        .await?;
        config.agent.timeout_secs = BATCH_TURN_TIMEOUT_SECS;
        eprintln!(
            "batch mode: {} calls go through the Message Batches API at half price; results arrive when each batch ends",
            pending.len()
        );
        Some(gateway)
    } else {
        None
    };
    let concurrency = if batch {
        pending.len().max(1)
    } else {
        options.concurrency.max(1)
    };
    let url = gateway.as_ref().map(|g| g.url.clone()).unwrap_or(url);
    let shared = Shared {
        store: &store,
        data: &data,
        config,
        http: reqwest::Client::new(),
        url,
        api_key,
        candidate: &options.candidate,
        effort,
        traces,
        backoff: options.backoff,
        stop: std::sync::atomic::AtomicBool::new(false),
    };
    let mut outcomes = futures::stream::iter(
        pending
            .iter()
            .map(|&(index, weight, rep)| run_pair(&shared, &cases[index], weight, rep)),
    )
    .buffer_unordered(concurrency);
    let mut abort = None;
    let mut finished = 0;
    let mut skipped = 0;
    let mut budget_hit = false;
    let clock_started = Instant::now();
    let mut ticker = tokio::time::interval(PROGRESS_INTERVAL);
    ticker.tick().await;
    let progress = |finished, summary: &RunSummary, spent| Progress {
        total: pending.len(),
        finished,
        ok: summary.ok,
        failed: summary.failed,
        infra_errors: summary.infra_errors,
        spent,
        elapsed: clock_started.elapsed(),
    };
    loop {
        let outcome = tokio::select! {
            outcome = outcomes.next() => match outcome {
                Some(outcome) => outcome,
                None => break,
            },
            _ = ticker.tick() => {
                eprintln!("{}", progress(finished, &summary, spent).line());
                continue;
            }
        };
        if outcome.skipped {
            skipped += 1;
            continue;
        }
        finished += 1;
        if let (Some(prices), Some(total)) = (&prices, spent.as_mut()) {
            *total += outcome
                .errors
                .iter()
                .flat_map(|e| &e.calls)
                .chain(outcome.row.iter().flat_map(|r| &r.calls))
                .map(|call| prices.cost(call))
                .sum::<f64>();
        }
        for error in &outcome.errors {
            append_line(&dir.join(ERRORS_FILE), error)?;
            summary.infra_errors += 1;
        }
        match &outcome.row {
            Some(row) => {
                append_line(&dir.join(RESULTS_FILE), row)?;
                if row.status == "ok" {
                    summary.ok += 1;
                } else {
                    summary.failed += 1;
                }
            }
            None => summary.unfinished += 1,
        }
        if finished % PROGRESS_EVERY == 0 {
            eprintln!("{}", progress(finished, &summary, spent).line());
        }
        if let (Some(max), Some(total)) = (options.max_usd, spent)
            && total >= max
            && !budget_hit
        {
            // In-flight pairs finish and are recorded; nothing new starts.
            budget_hit = true;
            shared.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        if outcome.abort.is_some() {
            abort = outcome.abort;
            break;
        }
    }
    drop(outcomes);
    summary.unfinished += pending.len() - finished;
    summary.spent_usd = spent;
    meta["finished_at"] = json!(Utc::now());
    meta["aborted"] = json!(abort);
    meta["max_usd"] = json!(options.max_usd);
    meta["stopped_at_budget"] = json!(budget_hit);
    crate::private_write(&run_file, serde_json::to_string_pretty(&meta)?.as_bytes())?;
    if let Some(reason) = abort {
        bail!("{reason}");
    }
    if budget_hit {
        bail!(
            "budget reached: ${:.4} of ${:.4} spent in this run directory; {} of {} pairs were not started and are left for resume",
            spent.unwrap_or(0.0),
            options.max_usd.unwrap_or(0.0),
            skipped,
            pending.len()
        );
    }
    Ok(summary)
}

async fn run_pair(shared: &Shared<'_>, case: &Case, weight: f64, rep: u32) -> PairOutcome {
    let mut outcome = PairOutcome {
        errors: Vec::new(),
        row: None,
        abort: None,
        skipped: false,
    };
    if shared.stop.load(std::sync::atomic::Ordering::SeqCst) {
        outcome.skipped = true;
        return outcome;
    }
    let mut prepared = case.context.clone();
    prepare_initial_context(&mut prepared.initial, &shared.config.context);
    let user_message = first_user_message(&prepared).unwrap_or_default();
    for attempt in 1..=MAX_ATTEMPTS {
        let reader = AsOfReader::new(
            shared.store,
            shared.data,
            case.context.account_id,
            case.id,
            case.as_of,
            shared.config.context.max_related_messages,
        );
        let connection = AgentConnection {
            http: &shared.http,
            url: &shared.url,
            api_key: &shared.api_key,
            provider: shared.candidate.stage2_provider(),
            model: &shared.candidate.model,
            effort: shared.effort.as_deref(),
            batch: None,
        };
        let started = Instant::now();
        let result = run_agent(connection, &shared.config, case.context.clone(), &reader).await;
        let latency_s = started.elapsed().as_secs_f64();
        let tools = reader.trace();
        let (calls, turns, ending) = match &result {
            Ok(run) => (
                run.usage.clone(),
                run.model_turns,
                json!({"decision": run.decision}),
            ),
            Err(failure) => (
                failure.usage.clone(),
                failure.model_calls,
                json!({"failure": failure.kind}),
            ),
        };
        let class = result.as_ref().err().map(|failure| classify(&failure.kind));
        // The graded attempt owns `<id>_rep<k>.json`; infra attempts keep
        // their own file so a retry does not overwrite the evidence.
        let name = if matches!(class, None | Some(FailureClass::Model)) {
            format!("{}_rep{rep}.json", case.id)
        } else {
            format!("{}_rep{rep}_attempt{attempt}.json", case.id)
        };
        let mut trace = json!({
            "prompt_version": prompt_version(false),
            "case_id": case.id,
            "rep": rep,
            "attempt": attempt,
            "model": shared.candidate.model,
            "user_message": user_message,
            "tools": tools,
            "calls": calls,
            "latency_s": latency_s,
            "gold": case.gold,
        });
        for (key, value) in ending.as_object().into_iter().flatten() {
            trace[key] = value.clone();
        }
        // A trace that cannot be written must not lose the result.
        if let Ok(text) = serde_json::to_string_pretty(&trace) {
            let _ = crate::private_write(&shared.traces.join(name), text.as_bytes());
        }
        let row = |status: &str, failure: Option<String>, decision, tool_calls| ResultRow {
            prompt_id: case.id.to_string(),
            rep,
            tags: case.tags.clone(),
            weight,
            model: shared.candidate.model.clone(),
            status: status.into(),
            failure,
            decision,
            usage: UsageTotals::sum(&calls),
            calls: calls.clone(),
            model_turns: turns,
            tool_calls,
            latency_s,
            grade: BTreeMap::new(),
            scorer_version: crate::score::SCORER_VERSION,
        };
        match result {
            Ok(run) => {
                let mut graded = row("ok", None, Some(run.decision), run.tool_calls);
                graded.grade = crate::score::grade(case, &graded);
                outcome.row = Some(graded);
                return outcome;
            }
            Err(failure) => {
                let class = classify(&failure.kind);
                if class == FailureClass::Model {
                    let mut graded = row("failed", Some(failure.kind), None, tools.len());
                    graded.grade = crate::score::grade(case, &graded);
                    outcome.row = Some(graded);
                    return outcome;
                }
                if class == FailureClass::Harness {
                    eprintln!(
                        "squelch-eval: HARNESS BUG: case {} rep {rep} hit {}; the as-of reader disagrees with the case's thread revisions",
                        case.id, failure.kind
                    );
                }
                outcome.errors.push(ErrorRow {
                    prompt_id: case.id.to_string(),
                    rep,
                    attempt,
                    kind: failure.kind.clone(),
                    class: class.as_str().into(),
                    usage: UsageTotals::sum(&calls),
                    calls: calls.clone(),
                    model_turns: turns,
                    latency_s,
                    at: Utc::now(),
                });
                if class == FailureClass::Config {
                    outcome.abort = Some(format!(
                        "the provider rejected the configuration ({}); every case would fail the same way, so the run stopped",
                        failure.kind
                    ));
                    return outcome;
                }
                if attempt < MAX_ATTEMPTS {
                    tokio::time::sleep(backoff_delay(shared.backoff, case.id, rep, attempt)).await;
                }
            }
        }
    }
    outcome
}

/// `base * 2^(attempt-1)`, jittered into [0.5x, 1.5x) by a seeded stream so
/// concurrent retries spread out.
pub fn backoff_delay(base: Duration, case: i64, rep: u32, attempt: u32) -> Duration {
    let mut rng = crate::SplitMix64::new(
        (case as u64) ^ (u64::from(rep) << 32) ^ u64::from(attempt).wrapping_mul(0x9E37_79B9),
    );
    let jitter = 0.5 + (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
    base.mul_f64(2f64.powi(attempt as i32 - 1) * jitter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::case::GoldMeta;
    use crate::export::{ExportOptions, export};
    use crate::fixture::{self, Fixture, Mock, Reply};
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    struct Harness {
        fixture: Fixture,
        dataset: PathBuf,
        mock: Arc<Mock>,
        url: String,
        server: tokio::task::JoinHandle<()>,
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            self.server.abort();
        }
    }

    async fn harness(scripts: Vec<(&str, Vec<Reply>)>) -> Harness {
        let fixture = fixture::build();
        let outcome = export(&ExportOptions {
            db: fixture.db.clone(),
            out: fixture.dir.join("evals"),
            name: "set".into(),
        })
        .unwrap();
        let mock = Arc::new(Mock::default());
        for (name, replies) in scripts {
            mock.scripts
                .lock()
                .unwrap()
                .insert(fixture.ids[name], replies.into());
        }
        let (url, server) = fixture::serve(mock.clone()).await;
        Harness {
            fixture,
            dataset: outcome.dir,
            mock,
            url,
            server,
        }
    }

    fn options(h: &Harness) -> RunOptions {
        fixture::run_options(&h.dataset, &h.url)
    }

    fn rows(h: &Harness) -> Vec<ResultRow> {
        lines(&run_dir(&h.dataset, "mock", None).join(RESULTS_FILE))
    }

    fn errors(h: &Harness) -> Vec<ErrorRow> {
        lines(&run_dir(&h.dataset, "mock", None).join(ERRORS_FILE))
    }

    fn lines<T: serde::de::DeserializeOwned>(path: &Path) -> Vec<T> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn row<'a>(rows: &'a [ResultRow], h: &Harness, name: &str) -> &'a ResultRow {
        let id = h.fixture.ids[name].to_string();
        rows.iter().find(|r| r.prompt_id == id).unwrap()
    }

    #[tokio::test]
    async fn a_full_run_writes_rows_traces_and_run_json() {
        let h = harness(vec![("B", vec![Reply::ReadThread("t1".into())])]).await;
        let summary = run(&options(&h)).await.unwrap();
        assert_eq!((summary.selected, summary.ok, summary.failed), (4, 4, 0));
        let rows = rows(&h);
        assert_eq!(rows.len(), 4, "suspect G is excluded by default");
        assert!(
            rows.iter()
                .all(|r| r.status == "ok" && r.weight == 1.0 && r.model == "mock-model")
        );
        let a = row(&rows, &h, "A");
        assert_eq!((a.model_turns, a.tool_calls, a.calls.len()), (1, 0, 1));
        assert_eq!(a.usage.input_tokens, 10);
        assert_eq!(a.usage.cache_read_input_tokens, 2);
        assert_eq!(a.tags, vec!["fye"]);
        assert!(a.decision.as_ref().unwrap().summary.contains("candidate"));
        // B read its thread: one tool call, served as of B's T without C.
        let b = row(&rows, &h, "B");
        assert_eq!(
            (b.model_turns, b.tool_calls, b.usage.input_tokens),
            (2, 1, 20)
        );
        let dir = run_dir(&h.dataset, "mock", None);
        let trace: Value = serde_json::from_str(
            &std::fs::read_to_string(
                dir.join(TRACES_DIR)
                    .join(format!("{}_rep0.json", h.fixture.ids["B"])),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(trace["prompt_version"], prompt_version(false));
        assert_eq!(trace["tools"].as_array().unwrap().len(), 1);
        let seen = &trace["tools"][0]["source_message_ids"];
        assert!(
            seen.as_array()
                .unwrap()
                .contains(&json!(h.fixture.ids["A"]))
        );
        assert!(
            !seen
                .as_array()
                .unwrap()
                .contains(&json!(h.fixture.ids["C"]))
        );
        assert_eq!(
            trace["gold"]["summary"],
            "Gold summary for B, which must never leak"
        );
        assert!(trace["decision"].is_object());
        assert!(
            trace["user_message"]
                .as_str()
                .unwrap()
                .starts_with("{\"context\"")
        );
        assert_eq!(std::fs::read_dir(dir.join(TRACES_DIR)).unwrap().count(), 4);
        let meta: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(RUN_FILE)).unwrap()).unwrap();
        assert_eq!(meta["candidate"]["model"], "mock-model");
        assert!(meta["candidate"].get("api_key").is_none());
        assert!(meta["finished_at"].is_string());
        assert!(errors(&h).is_empty());
    }

    #[tokio::test]
    async fn resume_skips_completed_keys_and_never_duplicates() {
        let h = harness(vec![]).await;
        run(&options(&h)).await.unwrap();
        let calls = h.mock.calls.load(Ordering::SeqCst);
        assert_eq!(calls, 4);
        let again = run(&options(&h)).await.unwrap();
        assert_eq!((again.already_done, again.ok), (4, 0));
        assert_eq!(h.mock.calls.load(Ordering::SeqCst), calls);
        let mut more = options(&h);
        more.reps = 2;
        let second = run(&more).await.unwrap();
        assert_eq!((second.already_done, second.ok), (4, 4));
        let rows = rows(&h);
        let keys: BTreeSet<_> = rows.iter().map(|r| (r.prompt_id.clone(), r.rep)).collect();
        assert_eq!((rows.len(), keys.len()), (8, 8));
        let mut other = options(&h);
        other.candidate.model = "another-model".into();
        assert!(run(&other).await.is_err(), "a run dir belongs to one model");
    }

    #[tokio::test]
    async fn server_errors_are_retried_into_errors_jsonl_and_never_scored() {
        let h = harness(vec![
            ("A", vec![Reply::Status(500), Reply::Valid]),
            (
                "C",
                vec![Reply::Status(503), Reply::Status(500), Reply::Status(429)],
            ),
        ])
        .await;
        let summary = run(&options(&h)).await.unwrap();
        assert_eq!(
            (summary.ok, summary.unfinished, summary.infra_errors),
            (3, 1, 4)
        );
        let errors = errors(&h);
        let a = h.fixture.ids["A"].to_string();
        let c = h.fixture.ids["C"].to_string();
        let attempts = |id: &str| {
            errors
                .iter()
                .filter(|e| e.prompt_id == id)
                .map(|e| e.attempt)
                .collect::<Vec<_>>()
        };
        assert_eq!(attempts(&a), vec![1]);
        assert_eq!(attempts(&c), vec![1, 2, 3]);
        assert!(errors.iter().all(|e| e.class == "infra"));
        assert_eq!(
            errors
                .iter()
                .map(|e| e.kind.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(["http_500", "http_503", "http_429"])
        );
        let rows = rows(&h);
        assert_eq!(row(&rows, &h, "A").status, "ok");
        assert!(
            !rows.iter().any(|r| r.prompt_id == c),
            "an infra failure is not a grade"
        );
        // A later resume finishes the case.
        let resumed = run(&options(&h)).await.unwrap();
        assert_eq!((resumed.already_done, resumed.ok), (3, 1));
    }

    #[tokio::test]
    async fn repair_turns_and_exhausted_budgets_are_graded_outcomes() {
        let h = harness(vec![
            ("C", vec![Reply::Invalid, Reply::Valid]),
            ("D", vec![Reply::Invalid; 4]),
        ])
        .await;
        run(&options(&h)).await.unwrap();
        let rows = rows(&h);
        let c = row(&rows, &h, "C");
        assert_eq!(
            (c.status.as_str(), c.model_turns, c.calls.len()),
            ("ok", 2, 2)
        );
        assert_eq!(c.usage.input_tokens, 20);
        assert_eq!(c.usage.output_tokens, 16);
        let d = row(&rows, &h, "D");
        assert_eq!(d.status, "failed");
        assert_eq!(d.failure.as_deref(), Some("agent_turn_budget_exhausted"));
        assert!(d.decision.is_none());
        assert_eq!((d.model_turns, d.calls.len()), (4, 4));
        assert!(errors(&h).is_empty());
    }

    #[tokio::test]
    async fn a_rejected_configuration_stops_the_run() {
        let h = harness(vec![("A", vec![Reply::Status(401)])]).await;
        let mut single = options(&h);
        single.concurrency = 1;
        let error = run(&single).await.unwrap_err().to_string();
        assert!(error.contains("http_401"), "{error}");
        let errors = errors(&h);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].class, "config");
        assert!(rows(&h).is_empty());
        assert_eq!(h.mock.calls.load(Ordering::SeqCst), 1);
    }

    /// One call at the mock's usage (10 uncached, 2 cached, 8 out) and the
    /// mock candidate's prices ($1 in, $2 out, $0.10 cache read per MTok).
    const CALL_USD: f64 = 26.2e-6;

    #[tokio::test]
    async fn a_budget_stops_new_work_and_survives_resume() {
        let h = harness(vec![]).await;
        let mut capped = options(&h);
        capped.concurrency = 1;
        capped.max_usd = Some(2.5 * CALL_USD);
        let error = run(&capped).await.unwrap_err().to_string();
        assert!(error.contains("budget reached"), "{error}");
        assert!(error.contains("1 of 4 pairs were not started"), "{error}");
        // The pair that crossed the line was recorded; nothing after it ran.
        assert_eq!(rows(&h).len(), 3);
        assert_eq!(h.mock.calls.load(Ordering::SeqCst), 3);
        let dir = run_dir(&h.dataset, "mock", None);
        let spent = recorded_spend(&dir, &capped.candidate.prices().unwrap());
        assert!((spent - 3.0 * CALL_USD).abs() < 1e-12);
        let meta: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(RUN_FILE)).unwrap()).unwrap();
        assert_eq!(meta["stopped_at_budget"], true);
        // A resume counts what was already spent: no fresh allowance.
        let again = run(&capped).await.unwrap_err().to_string();
        assert!(again.contains("already spent"), "{again}");
        assert_eq!(h.mock.calls.load(Ordering::SeqCst), 3);
        let mut raised = capped;
        raised.max_usd = Some(1.0);
        let done = run(&raised).await.unwrap();
        assert_eq!((done.already_done, done.ok), (3, 1));
        assert!((done.spent_usd.unwrap() - 4.0 * CALL_USD).abs() < 1e-12);
    }

    #[tokio::test]
    async fn a_budget_needs_a_price_and_counts_failed_attempts() {
        let h = harness(vec![(
            "A",
            vec![
                Reply::ReadThread("t1".into()),
                Reply::Status(500),
                Reply::Valid,
            ],
        )])
        .await;
        let mut unpriced = options(&h);
        unpriced.candidate.input = None;
        unpriced.candidate.output = None;
        unpriced.max_usd = Some(1.0);
        let error = run(&unpriced).await.unwrap_err().to_string();
        assert!(error.contains("--max-usd needs a price"), "{error}");
        assert_eq!(h.mock.calls.load(Ordering::SeqCst), 0);
        let summary = run(&options(&h)).await.unwrap();
        // Four scored calls plus the call A's failed attempt paid for.
        assert!((summary.spent_usd.unwrap() - 5.0 * CALL_USD).abs() < 1e-12);
        let dir = run_dir(&h.dataset, "mock", None);
        let prices = options(&h).candidate.prices().unwrap();
        assert!((recorded_spend(&dir, &prices) - 5.0 * CALL_USD).abs() < 1e-12);
    }

    #[test]
    fn progress_lines_count_spend_and_eta() {
        let mut progress = Progress {
            total: 200,
            finished: 50,
            ok: 48,
            failed: 1,
            infra_errors: 2,
            spent: Some(0.1234),
            elapsed: Duration::from_secs(65),
        };
        assert_eq!(
            progress.line(),
            "squelch-eval: 50/200 done, 48 ok, 1 failed, 2 infra errors, $0.1234 so far, 1m05s elapsed, eta 3m15s"
        );
        progress.spent = None;
        progress.finished = 0;
        assert_eq!(
            progress.line(),
            "squelch-eval: 0/200 done, 48 ok, 1 failed, 2 infra errors, 1m05s elapsed, eta unknown"
        );
        assert_eq!(clock(Duration::from_secs(3723)), "1h02m03s");
        assert_eq!(clock(Duration::from_secs(9)), "9s");
    }

    #[tokio::test]
    async fn no_paid_call_without_consent() {
        let h = harness(vec![]).await;
        let mut refused = options(&h);
        refused.yes = false;
        let error = run(&refused).await.unwrap_err().to_string();
        assert!(error.contains("--yes"), "{error}");
        assert_eq!(h.mock.calls.load(Ordering::SeqCst), 0);
        assert!(rows(&h).is_empty());
    }

    /// Every tool, aimed at the target: none returns its gold.
    #[tokio::test]
    async fn no_tool_returns_the_targets_gold() {
        let h = harness(vec![]).await;
        let snapshot = h.dataset.join(SNAPSHOT_FILE);
        let store = SqliteStore::open(&snapshot).unwrap();
        let data = AsOfData::load(&open_snapshot_sql(&snapshot).unwrap()).unwrap();
        let cases = read_cases(&h.dataset.join(CASES_FILE)).unwrap();
        use squelch_core::triage::context::{EvidenceReader, EvidenceRequest};
        for case in &cases {
            let reader = AsOfReader::new(
                &store,
                &data,
                case.context.account_id,
                case.id,
                case.as_of,
                20,
            );
            let requests = [
                EvidenceRequest::ReadMessage {
                    message_id: case.id,
                    offset: None,
                },
                EvidenceRequest::ReadThread {
                    thread_id: case.thread_id.clone(),
                },
                EvidenceRequest::SearchMail {
                    query: case.subject.clone(),
                },
                EvidenceRequest::SearchMail {
                    query: "Gold summary leak".into(),
                },
                EvidenceRequest::ReadSenderHistory {
                    sender: case.from_addr.clone(),
                },
                EvidenceRequest::ReadRecord {
                    message_id: case.id,
                },
                EvidenceRequest::ReadAttachment {
                    message_id: case.id,
                    attachment_id: "1".into(),
                },
            ];
            for request in &requests {
                let text = match reader.read(request) {
                    Ok(result) => {
                        // Revisions must agree with the case, or the run dies.
                        for (thread, revision) in &result.thread_revisions {
                            if let Some(expected) = case.context.thread_revisions.get(thread) {
                                assert_eq!(revision, expected, "case {} {request:?}", case.id);
                            }
                        }
                        result.data.to_string()
                    }
                    Err(error) => error,
                };
                for gold in [
                    &case.gold.summary,
                    &case.gold.reason,
                    &case.gold.attention.summary,
                ] {
                    assert!(
                        !text.contains(gold.as_str()),
                        "case {} {request:?} leaked {gold}",
                        case.id
                    );
                }
            }
            assert_eq!(
                reader
                    .read(&EvidenceRequest::ReadRecord {
                        message_id: case.id
                    })
                    .unwrap_err(),
                "evidence_unavailable"
            );
        }
        // A message ingested after T does not exist yet.
        let b = cases.iter().find(|c| c.id == h.fixture.ids["B"]).unwrap();
        let reader = AsOfReader::new(&store, &data, b.context.account_id, b.id, b.as_of, 20);
        let later = EvidenceRequest::ReadMessage {
            message_id: h.fixture.ids["C"],
            offset: None,
        };
        assert!(reader.read(&later).is_err());
        // An earlier decision is visible through read_record, as of T.
        let records = reader
            .read(&EvidenceRequest::ReadRecord {
                message_id: h.fixture.ids["A"],
            })
            .unwrap();
        assert_eq!(records.data, json!({"records": []}));
        let search = reader
            .read(&EvidenceRequest::ReadSenderHistory {
                sender: "alice@a.example".into(),
            })
            .unwrap();
        assert!(!search.source_message_ids.contains(&h.fixture.ids["C"]));
        // User state is B's at its T: not yet surfaced or opened.
        let own = reader
            .read(&EvidenceRequest::ReadMessage {
                message_id: b.id,
                offset: None,
            })
            .unwrap();
        assert_eq!(own.data["message"]["status"], "new");
        assert_eq!(own.data["message"]["opened_at"], Value::Null);
        let listed = search.data["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == json!(b.id))
            .unwrap();
        assert_eq!(listed["status"], "new");
        assert_eq!(reader.trace().len(), 4);
    }

    fn synthetic(id: i64, stratum: &str) -> Case {
        Case {
            id,
            thread_id: String::new(),
            as_of: Utc::now(),
            trigger: String::new(),
            fidelity: Fidelity::Exact,
            fidelity_notes: Vec::new(),
            tags: vec![stratum.into()],
            outreach: None,
            context: Default::default(),
            gold: Default::default(),
            gold_meta: GoldMeta {
                model: String::new(),
                prompt_version: String::new(),
                model_turns: 1,
                tool_calls: 0,
                usage: Vec::new(),
                decided_at: Utc::now(),
            },
            subject: String::new(),
            from_addr: String::new(),
        }
    }

    #[test]
    fn sampling_is_stratified_deterministic_and_weights_sum_to_the_population() {
        let mut cases = Vec::new();
        for (stratum, count) in [("fye", 40), ("reading", 100), ("other", 5)] {
            for _ in 0..count {
                let id = cases.len() as i64 + 1;
                cases.push(synthetic(id, stratum));
            }
        }
        let picked = sample_cases(&cases, 30, 7, SAMPLE_FLOOR);
        let size = |s: &str| (picked.strata[s].size, picked.strata[s].sampled);
        assert_eq!(size("fye"), (40, 15), "floor");
        assert_eq!(size("reading"), (100, 21), "round(30 * 100/145)");
        assert_eq!(size("other"), (5, 5), "never more than the stratum");
        let total: f64 = picked.picks.iter().map(|(_, w)| w).sum();
        assert!((total - 145.0).abs() < 1e-9);
        let ids = |s: &Selection| {
            s.picks
                .iter()
                .map(|(i, _)| cases[*i].id)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&picked),
            ids(&sample_cases(&cases, 30, 7, SAMPLE_FLOOR))
        );
        assert_ne!(
            ids(&picked),
            ids(&sample_cases(&cases, 30, 8, SAMPLE_FLOOR))
        );
        // A raised floor takes the rare strata whole, at weight 1.
        let wide = sample_cases(&cases, 30, 7, 40);
        assert_eq!(
            (wide.strata["fye"].sampled, wide.strata["reading"].sampled),
            (40, 40)
        );
        assert_eq!(wide.strata["fye"].weight, 1.0);
        // Input order does not matter; ids do.
        let mut shuffled = cases.clone();
        shuffled.reverse();
        let again = sample_cases(&shuffled, 30, 7, SAMPLE_FLOOR);
        let mut a = ids(&picked);
        let mut b: Vec<i64> = again.picks.iter().map(|(i, _)| shuffled[*i].id).collect();
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a, b);
    }

    fn on_side(id: i64, stratum: &str, first: bool) -> Case {
        let mut case = synthetic(id, stratum);
        case.outreach = Some(crate::case::OutreachFacts {
            first_contact: first,
            uncertain: vec![],
        });
        case.context.first_contact = first;
        case.context.initial = json!({"message": {"id": id, "body": "synthetic"},
            "first_contact": first, "sender_is_contact": !first});
        if first {
            case.context.initial["copied_contacts"] = json!(1);
        }
        case
    }

    fn dataset_of(tag: &str, cases: &[Case]) -> PathBuf {
        let dataset = fixture::temp_dir(tag).join("set");
        crate::private_dir(&dataset).unwrap();
        drop(SqliteStore::open(dataset.join(SNAPSHOT_FILE)).unwrap());
        write_cases(&dataset, cases);
        std::fs::write(
            dataset.join(MANIFEST_FILE),
            json!({"production_cache_hit": {"share": 0.5}}).to_string(),
        )
        .unwrap();
        dataset
    }

    fn write_cases(dataset: &Path, cases: &[Case]) {
        let lines: String = cases
            .iter()
            .map(|case| serde_json::to_string(case).unwrap() + "\n")
            .collect();
        std::fs::write(dataset.join(CASES_FILE), lines).unwrap();
    }

    /// `--contact` filters before sampling, so the weights are the side's
    /// own. The pre-outreach dataset holds the same cases without one
    /// outreach fact, and the same sample of it, taken with no filter (an
    /// older build has none), picks the same cases at the same weights.
    #[tokio::test]
    async fn one_side_samples_alone_and_the_baseline_pairs_with_it() {
        let mut cases = Vec::new();
        for id in 1..=60 {
            let stratum = if id % 3 == 0 { "fye" } else { "other" };
            cases.push(on_side(id, stratum, id <= 24));
        }
        cases[0].outreach.as_mut().unwrap().uncertain = vec!["calendar".into()];
        let dataset = dataset_of("contact", &cases);
        let mut options = fixture::run_options(&dataset, "http://127.0.0.1:1/");
        options.contact = ContactFilter::First;
        options.sample_total = Some((10, 3));
        let picked = |options: &RunOptions| {
            let (cases, selection) = select(options).unwrap();
            selection
                .picks
                .iter()
                .map(|&(index, weight)| (cases[index].id, weight))
                .collect::<Vec<_>>()
        };
        let first = picked(&options);
        assert_eq!(first.len(), 10);
        assert!(first.iter().all(|(id, _)| (2..=24).contains(id)));
        let total: f64 = first.iter().map(|(_, weight)| weight).sum();
        assert!(
            (total - 23.0).abs() < 1e-9,
            "the side's size, not the set's"
        );

        let (dir, count) = pre_outreach(&dataset, ContactFilter::First).unwrap();
        assert_eq!(count, 23);
        let mut baseline = fixture::run_options(&dir, "http://127.0.0.1:1/");
        baseline.sample_total = Some((10, 3));
        assert_eq!(picked(&baseline), first);
        for case in read_cases(&dir.join(CASES_FILE)).unwrap() {
            assert!(case.outreach.is_none() && !case.context.first_contact);
            let initial = case.context.initial.as_object().unwrap();
            assert!(
                crate::case::OUTREACH_KEYS
                    .iter()
                    .all(|k| !initial.contains_key(*k))
            );
            assert_eq!(initial["sender_is_contact"], false, "the rest is kept");
        }
        // Not a dataset `--dataset`'s default could pick.
        assert_eq!(
            crate::export::resolve_dataset(dataset.parent().unwrap(), None).unwrap(),
            dataset
        );
        // The other side replaces the cases and leaves the runs.
        std::fs::create_dir_all(dir.join("runs/before")).unwrap();
        assert_eq!(pre_outreach(&dataset, ContactFilter::Known).unwrap().1, 36);
        assert!(dir.join("runs/before").is_dir());
        // Neither works on a dataset with no facts, instead of finding none.
        options.dataset = dir.clone();
        assert!(select(&options).is_err());
        assert!(pre_outreach(&dir, ContactFilter::All).is_err());
        std::fs::remove_dir_all(dataset.parent().unwrap()).unwrap();
    }

    /// Only a run whose contexts carried the facts says so.
    #[tokio::test]
    async fn a_run_records_whether_its_contexts_had_outreach_facts() {
        let h = harness(vec![]).await;
        run(&options(&h)).await.unwrap();
        let meta = |name: &str| -> Value {
            let path = run_dir(&h.dataset, name, None).join(RUN_FILE);
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
        };
        assert_eq!(meta("mock")["outreach_facts"], 4);
        let mut cases = read_cases(&h.dataset.join(CASES_FILE)).unwrap();
        for case in &mut cases {
            case.outreach = None;
        }
        write_cases(&h.dataset, &cases);
        let mut old = options(&h);
        old.candidate_name = "old".into();
        run(&old).await.unwrap();
        assert_eq!(meta("old")["outreach_facts"], 0);
    }

    /// The estimate prices gold's own tokens, never calls the model, needs
    /// neither consent nor a key, writes nothing, and counts only what is
    /// left to run.
    #[tokio::test]
    async fn an_estimate_prices_gold_tokens_and_calls_nothing() {
        let usage = |input, prefix| Usage {
            input_tokens: input,
            output_tokens: 100_000,
            cache_read_input_tokens: prefix,
            cache_creation_input_tokens: 0,
            cache_creation: None,
        };
        let mut cases = vec![on_side(1, "fye", false), on_side(2, "fye", false)];
        for (case, version, prefix) in [(0, 28, 1_000_000), (1, 5, 10)] {
            cases[case].gold_meta.model = "claude-opus-5-5".into();
            cases[case].gold_meta.prompt_version = format!("agent-triage-v{version}");
            cases[case].gold_meta.usage = vec![usage(1_000_000, prefix)];
        }
        let dataset = dataset_of("estimate", &cases);
        let mut options = fixture::run_options(&dataset, "http://127.0.0.1:1/");
        options.yes = false;
        options.candidate.api_key_env = Some("SURELY_UNSET_EVAL_KEY".into());
        options.cases = vec![1];
        let one = estimate(&options).unwrap();
        assert_eq!((one.cases, one.pending), (1, 1));
        // $1 input, $0.2 output; the 1M prefix writes at $2 or reads at $0.1.
        assert!((one.uncached - (1.0 + 0.2 + 2.0)).abs() < 1e-9, "{one:?}");
        assert!((one.expected.unwrap() - (1.0 + 0.2 + 1.05)).abs() < 1e-9);
        assert_eq!(one.gold_models["claude-opus-5-5"], 1);
        let text = one.lines("mock-model");
        assert!(text.contains("$2.25") && text.contains("$3.20"), "{text}");
        // The old gold's input grows by today's facts, and its small prefix
        // is priced at the newest prompt version's.
        options.cases = vec![2];
        let old = estimate(&options).unwrap();
        assert!(old.uncached > one.uncached, "{old:?} {one:?}");
        options.cases = vec![];
        options.reps = 2;
        assert_eq!(estimate(&options).unwrap().pending, 4);
        assert!(!dataset.join("runs").exists(), "nothing written");
        let dir = run_dir(&dataset, "mock", None);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(RESULTS_FILE), "{\"prompt_id\":\"1\",\"rep\":0}\n").unwrap();
        assert_eq!(estimate(&options).unwrap().pending, 3);
        std::fs::write(dataset.join(MANIFEST_FILE), "{}").unwrap();
        let unknown = estimate(&options).unwrap();
        assert_eq!(unknown.expected, None);
        assert!(unknown.lines("m").contains("unavailable"));
        options.candidate.input = None;
        assert!(estimate(&options).is_err(), "unpriced is not free");
        std::fs::remove_dir_all(dataset.parent().unwrap()).unwrap();
    }

    #[test]
    fn failure_classes() {
        for kind in [
            "agent_turn_budget_exhausted",
            "agent_tool_budget_exceeded",
            "agent_review_budget_exceeded",
            "agent_refused",
            "agent_timeout",
            "context_budget_exceeded",
        ] {
            assert_eq!(classify(kind), FailureClass::Model, "{kind}");
        }
        for kind in [
            "transport",
            "http_429",
            "http_500",
            "http_529",
            "response_decode",
        ] {
            assert_eq!(classify(kind), FailureClass::Infra, "{kind}");
        }
        assert_eq!(
            classify("http_401:authentication_error"),
            FailureClass::Config
        );
        assert_eq!(classify("http_400"), FailureClass::Config);
        assert_eq!(
            classify("context_changed_during_run"),
            FailureClass::Harness
        );
        let delay = backoff_delay(Duration::from_secs(2), 7, 0, 3);
        assert!(delay >= Duration::from_secs(4) && delay < Duration::from_secs(12));
        assert_eq!(delay, backoff_delay(Duration::from_secs(2), 7, 0, 3));
    }

    #[test]
    fn candidates_file_template_parses_and_prices_resolve() {
        let root = fixture::temp_dir("candidates");
        let (path, written) = init(&root).unwrap();
        assert!(written);
        assert!(!init(&root).unwrap().1, "never overwritten");
        assert!(
            load_candidates(&root).unwrap().is_empty(),
            "examples are commented out"
        );
        let uncommented: String = CANDIDATES_TEMPLATE
            .lines()
            .map(|line| {
                line.strip_prefix("# ")
                    .filter(|l| l.starts_with('[') || l.contains(" = "))
                    .unwrap_or("")
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&path, uncommented).unwrap();
        let candidates = load_candidates(&root).unwrap();
        assert_eq!(candidates.len(), 4);
        assert_eq!(candidates["production"].effort.as_deref(), Some("xhigh"));
        assert_eq!(candidates["haiku"].effort, None);
        assert_eq!(
            candidates["production"].prices(),
            builtin("claude-opus-5-5")
        );
        assert_eq!(candidates["sonnet-low"].effort.as_deref(), Some("low"));
        let other = candidates["other-provider"].prices().unwrap();
        assert_eq!(
            (other.input, other.cache_read, other.cache_write_1h),
            (0.5, 0.05, 1.0)
        );
        let unpriced = Candidate {
            model: "mystery".into(),
            input: None,
            output: None,
            ..candidates["other-provider"].clone()
        };
        assert!(unpriced.prices().is_none(), "unpriced is not free");
        std::fs::write(
            &path,
            "[candidate.x]\nprovider = \"anthropic\"\nmodel = \"m\"\napi_key = \"sk-secret\"\n",
        )
        .unwrap();
        assert!(load_candidates(&root).is_err(), "a literal key is rejected");
        std::fs::remove_dir_all(root).unwrap();
    }
    /// A batch run: every case's turn goes out in one batch through the
    /// gateway, rows land in a `+batch` run dir, and spend is at half price.
    #[tokio::test]
    async fn a_batch_run_sends_one_batch_and_prices_it_at_half() {
        let fixture = fixture::build();
        let outcome = export(&ExportOptions {
            db: fixture.db.clone(),
            out: fixture.dir.join("evals"),
            name: "set".into(),
        })
        .unwrap();
        let mock = Arc::new(fixture::BatchMock::default());
        let (url, server) = fixture::serve_batches(mock.clone()).await;
        let mut options = fixture::run_options(&outcome.dir, &url);
        options.candidate.provider = Provider::Anthropic;
        options.candidate.batch = true;
        let summary = run(&options).await.unwrap();
        server.abort();
        assert_eq!((summary.selected, summary.ok, summary.failed), (4, 4, 0));
        let batches = mock.batches.lock().unwrap();
        assert_eq!(batches.len(), 1, "all first turns share one batch");
        assert_eq!(batches[0].len(), 4);
        assert!(batches[0][0]["params"].get("stream").is_none());
        let dir = run_dir_for(&outcome.dir, "mock", None, true);
        assert!(dir.ends_with("mock+batch"), "{}", dir.display());
        let rows: Vec<ResultRow> = lines(&dir.join(RESULTS_FILE));
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|r| r.status == "ok"));
        let full = Candidate {
            batch: false,
            ..options.candidate.clone()
        };
        let (half, whole) = (options.candidate.prices().unwrap(), full.prices().unwrap());
        assert_eq!(half.input * 2.0, whole.input);
        assert_eq!(half.output * 2.0, whole.output);
        let meta: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(RUN_FILE)).unwrap()).unwrap();
        assert_eq!(meta["batch"], true);
    }

    #[test]
    fn sample_total_spreads_evenly_and_weights_back_to_the_mix() {
        let mut cases = Vec::new();
        for (tag, count) in [("common", 50usize), ("fye", 3), ("auth", 7)] {
            for _ in 0..count {
                cases.push(synthetic(cases.len() as i64 + 1, tag));
            }
        }
        let selection = sample_total(&cases, 20, 7);
        assert_eq!(selection.picks.len(), 20);
        let s = &selection.strata;
        assert_eq!(
            (s["fye"].sampled, s["auth"].sampled, s["common"].sampled),
            (3, 7, 10)
        );
        assert_eq!(s["common"].weight, 5.0);
        let weighted: f64 = selection.picks.iter().map(|&(_, w)| w).sum();
        assert!(
            (weighted - 60.0).abs() < 1e-9,
            "weights sum to the mailbox size"
        );
        let again = sample_total(&cases, 20, 7);
        assert_eq!(selection.picks, again.picks, "deterministic for a seed");
        assert_eq!(
            sample_total(&cases, 500, 7).picks.len(),
            60,
            "capped at every case"
        );
    }
}
