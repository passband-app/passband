//! The daemon's own health, in Prometheus text format.
//!
//! Hand-rolled exposition rather than a client library: the surface is a dozen
//! families and one GET, and a scrape endpoint is not worth a dependency tree
//! that pulls its own HTTP stack into the daemon.
//!
//! Two halves. [`SyncMetrics`] is the in-process registry the sync engine
//! increments as it works — atomics only, no locks on any hot path, and it is
//! LOST ON RESTART by design. The HTTP doors record into the same registry
//! ([`HttpMetrics`], one latency histogram per route template), which is the
//! one place a lock appears: a read lock per request to find the series, a
//! write lock once per NEW series. Everything else ([`StoreSnapshot`]) is derived
//! from the store at scrape time, which is what makes the LLM counters survive
//! a restart: they are read from the persisted usage ledger, not from a
//! process-lifetime tally.
//!
//! NOTHING HERE IS PER-MESSAGE. No sender, no subject, no thread id ever
//! becomes a label: an unauthenticated scrape must not be able to learn who
//! writes to this mailbox, and label cardinality is a memory bill in the
//! scraper besides.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use chrono::Utc;

use crate::config::Config;
use crate::store::Stage2UsageDay;
use crate::types::StoreStats;

/// `days` on the ledger readers is a per-category ROW limit, and the LLM
/// families are COUNTERS: a trailing window would drop old day-rows and make
/// them run backwards, which a scraper reads as a counter reset (and then as a
/// full re-ingest of the total). So the ledger is always read whole.
pub const LEDGER_ALL_DAYS: u32 = u32::MAX;

/// How a Gmail call failed, as seen where the status is still typed. Kept
/// coarse on purpose: these four are the ones with DIFFERENT operator
/// responses (re-auth, wait, file a bug, check the network).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GmailErrorKind {
    /// 401, or a credential that could not be refreshed at all. `invalid_grant`
    /// means the refresh token is dead: a hosted tenant repairs that by
    /// re-consenting through the control plane's `/reconnect`, and a self-host
    /// one with `squelchd auth`. Either way the daemon cannot fix it alone,
    /// which is why this kind also sets a state a client can render.
    Auth,
    /// 429, or a 403 whose body names a rate/quota reason.
    Quota,
    /// Any other non-2xx.
    Http,
    /// The request never got a status: DNS, TLS, connect, timeout.
    Network,
}

impl GmailErrorKind {
    /// The closed wire/metric name: `auth`, `quota`, `http` or `network`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::Quota => "quota",
            Self::Http => "http",
            Self::Network => "network",
        }
    }
}

/// A carrier the shipment poller can call, as a metrics label. A CLOSED set of
/// four, which is the whole cardinality bound on the carrier axis: the label is
/// resolved from this enum, never from the `carrier` string on a shipment row,
/// so nothing a mail body wrote can become a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollCarrier {
    Ups,
    Fedex,
    Usps,
    Dhl,
}

impl PollCarrier {
    /// Every carrier, in exposition order. This array's ORDER IS THE INDEX used
    /// by [`SyncMetrics::record_carrier_poll`], so it must stay in step with the
    /// variant declaration order.
    const ALL: [Self; 4] = [Self::Ups, Self::Fedex, Self::Usps, Self::Dhl];

    /// The registry slug onto the label, or `None` for anything else — a carrier
    /// with no client is a carrier with no polls to count.
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "ups" => Some(Self::Ups),
            "fedex" => Some(Self::Fedex),
            "usps" => Some(Self::Usps),
            "dhl" => Some(Self::Dhl),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Ups => "ups",
            Self::Fedex => "fedex",
            Self::Usps => "usps",
            Self::Dhl => "dhl",
        }
    }
}

/// How one carrier-API poll ended. The five are exactly [`crate::carriers`]'s
/// four error classes plus success, because those are the five the poller
/// already treats differently — an operator reading `rate_limited` climbing
/// knows to slow the cadence, and `auth` climbing knows to re-key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarrierPollOutcome {
    Ok,
    NotFound,
    RateLimited,
    Auth,
    Transient,
}

impl CarrierPollOutcome {
    /// Exposition order; the index into a carrier's outcome row.
    const ALL: [Self; 5] = [
        Self::Ok,
        Self::NotFound,
        Self::RateLimited,
        Self::Auth,
        Self::Transient,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::NotFound => "not_found",
            Self::RateLimited => "rate_limited",
            Self::Auth => "auth",
            Self::Transient => "transient",
        }
    }
}

/// How APNs answered for one device token, as the pusher classifies it. A
/// CLOSED set of four and the only label on its family: no token, tag, topic or
/// account ever becomes a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApnsPushOutcome {
    /// `200`: APNs took it.
    Delivered,
    /// `410`: the device is gone and its row is deleted.
    Dead,
    /// A permanent 4xx: not retried, not deleted.
    Rejected,
    /// Retryable: `0`, `403`, `429`, `400 IdleTimeout`, `5xx`, anything
    /// unexpected. The APNs reason decides that one case and is NEVER a label.
    Failed,
}

impl ApnsPushOutcome {
    /// Exposition order; the index into the outcome row.
    const ALL: [Self; 4] = [Self::Delivered, Self::Dead, Self::Rejected, Self::Failed];

    fn label(self) -> &'static str {
        match self {
            Self::Delivered => "delivered",
            Self::Dead => "dead",
            Self::Rejected => "rejected",
            Self::Failed => "failed",
        }
    }
}

/// What one row's trip through the Stage-1 refine pass produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage1Verdict {
    /// A model verdict landed on the row.
    Ok,
    /// Refusal or permanent failure: the ingest heuristic's seed stands.
    Fallback,
    /// Older than the pass's cutoff, so marked processed without a call.
    StaleSkipped,
}

/// What one row's trip through the RE-EVALUATION pass produced.
///
/// Its own axis rather than a share of Stage-1's, even though a revisit is
/// literally a Stage-1 call: `stage1_ok` is the answer to "how much NEW mail did
/// we classify today", and folding re-evaluations into it makes that number
/// unreadable exactly when the staleness sweep is busiest — which is the moment
/// someone would be looking. The spend ledger already separates them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisitVerdict {
    /// A re-evaluated verdict landed on the row.
    Ok,
    /// Refusal or permanent failure: the prior verdict stands.
    Fallback,
}

// Declared through `str_enum!` rather than by hand because these labels are ALSO
// the stored vocabulary; see the doc comment on the enum itself.
crate::types::str_enum! {
    /// WHICH LANE decided a notification. The two answer different questions and
    /// want opposite error profiles: the fast lane is recall-biased and runs at
    /// ingest, the deliberate lane is the triage verdict that comes behind it
    /// and can only ADD a buzz the fast lane declined (docs/NOTIFY.md §3).
    ///
    /// A closed enum, like every other label axis in this file: a label is a
    /// series, and a series is forever.
    ///
    /// IT IS ALSO THE STORED VOCABULARY. `notify_decisions.lane` holds exactly
    /// these strings (docs/NOTIFY.md §11.4), so `as_str`/`parse` come from the
    /// ONE variant→literal table `str_enum!` builds rather than from a metrics
    /// label and a separate SQL literal free to drift from it. A drift there
    /// would not be a wrong graph, it would be a ledger whose rows the eval
    /// query cannot read back.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum NotifyLane {
        /// At ingest, on the notify model (`sync::notify_lane`).
        Fast => "fast",
        /// The triage passes' own emission sites (Stage-1 apply, the seed
        /// fallback, Stage-2 apply).
        Deliberate => "deliberate",
    }
}

impl NotifyLane {
    /// Exposition order, and the index into a lane's decision row.
    pub const ALL: [Self; 2] = [Self::Fast, Self::Deliberate];
}

crate::types::str_enum! {
    /// What one lane decided about one message. ONE closed set for both lanes,
    /// so the cross-lane questions (rescued, overturned, confirmed) are joins
    /// over the same vocabulary rather than two that have to be reconciled.
    ///
    /// `Suppressed` IS NOT `DeclinedByModel`, and the split is load-bearing: a
    /// structural gate (a Squelch/Filtered rule, the user's own sent copy) is
    /// "never a candidate", not "the model said no". Folding them together would
    /// make the notify model's false-negative rate read catastrophic for no
    /// reason, and would let a rescue path that asks only "was this declined?"
    /// fire on a row it must never touch.
    ///
    /// Like [`NotifyLane`], this is ALSO the stored vocabulary:
    /// `notify_decisions.decision` holds exactly these strings, one closed set
    /// for both the metric and the ledger.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum NotifyDecision {
        /// This lane appended the `events` row.
        Sent => "sent",
        /// Buzz-worthy, but an event already existed (the other lane got there
        /// first). `UNIQUE(message_id)` means a sent buzz is never rewritten.
        WouldSend => "would_send",
        /// A model scored it and it fell below the line. RESCUABLE.
        DeclinedByModel => "declined_by_model",
        /// No model answer at all: no key, timeout, budget, transport, config
        /// failure. RESCUABLE.
        Unavailable => "unavailable",
        /// A structural gate silenced an ELIGIBLE message (Squelch/Filtered
        /// rule).
        Suppressed => "suppressed",
        /// Eligible and worthy, but past `notify.rescue_window_secs` by the time
        /// this lane reached it. THE DROP THAT USED TO BE SILENT: 24.7% of
        /// notify-worthy mail produced no event ever, with no counter and no log
        /// line to say so (docs/NOTIFY.md §2a).
        Expired => "expired",
        /// An auth push left unsent because the owner explained it: a
        /// sign-in alert beside a code they used (`SignInHold::Explained`).
        Explained => "explained",
    }
}

impl NotifyDecision {
    /// Exposition order; the index into a lane's decision row.
    pub const ALL: [Self; 7] = [
        Self::Sent,
        Self::WouldSend,
        Self::DeclinedByModel,
        Self::Unavailable,
        Self::Suppressed,
        Self::Expired,
        Self::Explained,
    ];
}

/// How a background job the sender falloff sent to the cheaper model came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheapOutcome {
    /// The cheaper model's quiet answer was kept.
    Kept,
    /// It would have surfaced the mail, so the usual model decided.
    Surfaced,
    /// It failed, so the usual model decided.
    Failed,
}

/// What one row's trip through the Stage-2 escalation pass produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentVerdict {
    Applied,
    Stale,
    Retryable,
    Failed,
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage2Verdict {
    Ok,
    Refused,
    /// Permanent failure; the row is marked processed so it cannot loop.
    Failed,
    /// Retryable class exhausted or a transport error; the row stays queued.
    Retryable,
    StaleSkipped,
}

/// The in-process registry. One per daemon, shared (via [`Arc`]) by the sync
/// engine that writes it and the metrics door that reads it.
///
/// Every counter is [`Ordering::Relaxed`]: these are independent tallies, no
/// reader draws a conclusion from the order two of them were bumped in, and a
/// scrape landing between two increments is a scrape, not a race.
#[derive(Debug, Default)]
pub struct SyncMetrics {
    /// Per-route latency of the HTTP doors. See [`HttpMetrics`].
    http: HttpMetrics,

    /// Unix seconds of the last successful sync tick. 0 = never — see
    /// [`render`] for why that value is deliberate rather than absent.
    sync_last_success_unix: AtomicI64,
    sync_runs_ok: AtomicU64,
    sync_runs_err: AtomicU64,
    /// A GAUGE kept in an atomic: it is set to 0 on success and stepped on
    /// failure, so it answers "is this broken NOW", not "how often".
    sync_consecutive_failures: AtomicU64,

    /// A catch-up in flight: how many messages it has to re-fetch, and how many
    /// it has done. BOTH ZERO means no catch-up is running.
    ///
    /// A catch-up is the loop's longest single call by orders of magnitude — a
    /// 30-day re-walk of every message in the mailbox — and until this pair
    /// existed it emitted NOTHING while it ran. Not a log line, not a counter,
    /// not a stamp: `poll_once` had simply not returned yet. Most of the work
    /// is upserts of mail already stored, so the message count and the database
    /// size sit still too, and the only honest reading available from outside
    /// was "indistinguishable from wedged". That is what these two numbers end.
    catchup_total: AtomicU64,
    catchup_done: AtomicU64,

    /// The archive walk, as the engine last saw it: the oldest instant it has
    /// fully covered (unix seconds), and 1 once that reaches `sync.archive_days`
    /// back. BOTH ZERO until the walk has looked at its cursor in this process,
    /// and for good when the archive is off. Its own pair rather than a reuse
    /// of the catch-up one: a catch-up is a wait somebody is watching, and the
    /// walk is hours of background work that must not read as one.
    archive_walked_to_unix: AtomicI64,
    archive_complete: AtomicU64,
    /// The forward pass's edge (unix seconds): how far toward now the walk has
    /// covered mail that carries neither INBOX nor SENT. 0 until read.
    archive_covered_to_unix: AtomicI64,
    /// WHY THE WALK IS NOT WALKING, as an [`ArchiveHold`] index; 0 is "it is
    /// not held". Without it a walk waiting on a hung embedder, a short disk
    /// or a wrong clock reads on a dashboard exactly like a walk switched off.
    archive_hold: AtomicU64,
    /// Messages the walk has stepped over, ever in this process: deleted
    /// before their fetch, or failing on pass after pass.
    archive_skipped: AtomicU64,

    gmail_auth: AtomicU64,
    /// Unix seconds of the FIRST credential failure in the current outage, or 0
    /// while the mailbox is connected. A STATE, not a count, for the same
    /// reason `sync_consecutive_failures` is one: `gmail_auth` answers "how
    /// often has this ever failed", and the only question a person staring at
    /// an empty mailbox has is "is it broken now, and since when".
    ///
    /// Stamped on the first failure and left alone by later ones, so the value
    /// is when the mailbox went dark rather than when it last retried. Cleared
    /// by the next token that works.
    gmail_auth_failed_since: AtomicI64,
    gmail_quota: AtomicU64,
    gmail_quota_retries: AtomicU64,
    gmail_http: AtomicU64,
    gmail_network: AtomicU64,

    agent_applied: AtomicU64,
    agent_stale: AtomicU64,
    agent_retryable: AtomicU64,
    agent_failed: AtomicU64,
    agent_deferred: AtomicU64,

    stage1_ok: AtomicU64,
    stage1_fallback: AtomicU64,
    stage1_stale_skipped: AtomicU64,

    revisit_ok: AtomicU64,
    revisit_fallback: AtomicU64,

    stage2_ok: AtomicU64,
    stage2_refused: AtomicU64,
    stage2_failed: AtomicU64,
    stage2_retryable: AtomicU64,
    stage2_stale_skipped: AtomicU64,

    /// Notification decisions as `[lane][decision]`, both axes closed enums —
    /// 12 series, fixed forever. A MESSAGE IS NEVER A LABEL: nothing here
    /// carries a sender, a subject or an id, which is what lets an
    /// unauthenticated scrape have it at all.
    notify_decisions: [[AtomicU64; NotifyDecision::ALL.len()]; NotifyLane::ALL.len()],

    /// FIRST SIGHT TO EVENT ROW for the fast lane, in seconds: the number the
    /// whole notify-lane redesign is judged on. One series, no labels — the
    /// question is "how long after mail arrives does the phone buzz", and there
    /// is nothing to break it down BY that would not be a message.
    ///
    /// Observed ONLY on a fast-lane `sent`. A decline has no latency worth
    /// measuring (nothing was delivered), and folding one in would drag the
    /// percentile toward whatever the model costs to say no, which is not what
    /// anybody reading this graph is asking.
    notify_fast: NotifyFastHistogram,

    /// Config-level LLM failures (a 4xx shared by every row: bad key,
    /// disallowed model, spent gateway budget — see
    /// [`crate::triage::llm::is_config_failure`]), counted across every pass.
    /// Without it these read as generic retryables; this is the series a
    /// dashboard alerts on.
    llm_config_failures: AtomicU64,
    /// Sender-falloff answers by outcome, [`CheapOutcome`]'s order.
    cheap_triage: [AtomicU64; 3],
    translate_config_failures: AtomicU64,
    /// Unix seconds of the last LLM call ANY pass got a real verdict from.
    /// 0 = never, so `time() - metric` fires on a daemon whose LLM path has
    /// never worked rather than evaluating to nothing. Stamped from the Ok
    /// arms of [`Self::record_stage1`]/[`Self::record_stage2`]/
    /// [`Self::record_revisit`], so no call site can forget it.
    llm_last_ok_unix: AtomicI64,

    /// First backfills that gave up waiting for the embedder to settle and ran
    /// without it (see `sync::EMBEDDER_GATE_CEILING`). Rare to the point that a
    /// single one is worth looking at: each is a mailbox ingested with no
    /// Counted per ATTEMPT: a first run whose backfill errors before the cursor
    /// is stored comes back through the gate on the next lifecycle and pays the
    /// ceiling again, so a wedged init reads as a train of these, not one.
    /// vectors, which the batch pass then has to embed, which is enough memory to
    /// OOM-kill a hosted daemon. A counter and not a stderr
    /// line alone, because nobody reads a tenant's stderr until something has
    /// already fallen over.
    embedder_gate_timeouts: AtomicU64,

    /// Carrier polls as `[carrier][outcome]`, both axes closed enums — 20
    /// series, fixed forever, no matter how many shipments or tracking numbers
    /// pass through. A TRACKING NUMBER IS NEVER A LABEL: it names a parcel and
    /// its recipient to anyone who can reach the scrape.
    carrier_poll: [[AtomicU64; CarrierPollOutcome::ALL.len()]; PollCarrier::ALL.len()],
    /// Polls that moved a shipment's status, which is the only reason the
    /// feature exists: a poller that answers 200 all day and advances nothing is
    /// broken in a way the poll counter alone cannot show.
    shipments_advanced_by_poll: AtomicU64,
    /// Unix seconds of the last poll a carrier answered. 0 = never, for the same
    /// reason as the sync stamp below.
    carrier_poll_last_success_unix: AtomicI64,

    /// 1 while the embedding session is resident, 0 while it is unloaded (or was
    /// never built). A GAUGE, and the series that explains a pod's memory
    /// sawtooth: the session is 85-90% of a tenant daemon's RSS, so a graph of
    /// memory next to this one reads as cause and effect instead of a mystery.
    /// Written by [`crate::embed::LazyEmbedder`] on each load and unload. A
    /// daemon using the shared embedding service (`SQUELCH_EMBED_URL`) builds
    /// no session and never writes it, so it reads 0 for the life of the
    /// process, which is the truth about this process's memory.
    embedder_loaded: AtomicU64,

    /// 1 when the APNs pusher task was spawned at startup, else 0. Together
    /// with the counter below this is what makes a dead push path VISIBLE: without
    /// them nothing measures whether a daemon has a pusher at all, or whether
    /// anything it sent landed.
    apns_pusher_enabled: AtomicU64,
    /// Per-token APNs results, indexed by [`ApnsPushOutcome`].
    apns_push_results: [AtomicU64; ApnsPushOutcome::ALL.len()],

    /// Mirror of the engine's private `poll_healthy`: true once a poll has
    /// succeeded and until the next lifecycle error. The human door has no
    /// handle on the engine, so this registry is where it reads sync health.
    poll_ok: AtomicBool,
    /// Why the last Gmail call failed, as closed constants only. Cleared by the
    /// next successful poll. See [`SyncError`].
    sync_last_error: Mutex<Option<SyncError>>,
    /// Unix seconds of the next lifecycle retry `run()` has scheduled, or 0
    /// when none is (healthy, or never failed). Cleared by a successful poll.
    sync_next_retry_unix: AtomicI64,
    /// Unix seconds until which the triage worker holds off the model provider
    /// after an outage (the engine's `agent_retry_after`). 0 = no cooldown.
    triage_cooldown_until_unix: AtomicI64,
}

/// The last Gmail failure, in words a client can switch on. `reason` is one of
/// a closed set of constants (Google's structured reason, or one of ours for a
/// failure that never got a response); never Google's free-form message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncError {
    pub kind: GmailErrorKind,
    pub reason: &'static str,
    /// Unix seconds.
    pub at: i64,
}

/// The reason recorded for a failure that carries no Gmail reason of its own.
fn default_gmail_reason(kind: GmailErrorKind) -> &'static str {
    match kind {
        GmailErrorKind::Auth => "credential_rejected",
        GmailErrorKind::Network => "no_response",
        GmailErrorKind::Quota | GmailErrorKind::Http => "unavailable",
    }
}

impl SyncMetrics {
    /// A fresh registry, already shared: every call site wants a handle, none
    /// wants ownership.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// The HTTP doors' latency histogram, for the middleware that feeds it.
    pub fn http(&self) -> &HttpMetrics {
        &self.http
    }

    /// A sync run returned cleanly: one more OK run, the freshness stamp moves,
    /// and the failure streak is broken.
    pub fn record_sync_ok(&self) {
        self.sync_runs_ok.fetch_add(1, Ordering::Relaxed);
        self.sync_consecutive_failures.store(0, Ordering::Relaxed);
        self.stamp_sync_success();
    }

    /// A sync run bubbled an error up to the retry loop. The poll is no longer
    /// healthy: that is exactly when the engine clears `poll_healthy` too.
    pub fn record_sync_error(&self) {
        self.sync_runs_err.fetch_add(1, Ordering::Relaxed);
        self.sync_consecutive_failures
            .fetch_add(1, Ordering::Relaxed);
        self.poll_ok.store(false, Ordering::Relaxed);
    }

    /// A poll succeeded: Gmail answered. Stamps freshness, marks the poll
    /// healthy, and ENDS THE FAILURE STREAK. The streak used to be reset only
    /// by [`Self::record_sync_ok`], which runs on shutdown, so a daemon that
    /// failed once and then polled happily for a week still reported one
    /// consecutive failure. The last error and the scheduled retry go with it.
    pub fn note_poll_ok(&self) {
        self.poll_ok.store(true, Ordering::Relaxed);
        self.sync_consecutive_failures.store(0, Ordering::Relaxed);
        self.sync_next_retry_unix.store(0, Ordering::Relaxed);
        if let Ok(mut last) = self.sync_last_error.lock() {
            *last = None;
        }
        self.stamp_sync_success();
    }

    /// `run()` scheduled its next lifecycle attempt for `at` (unix seconds).
    pub fn note_sync_retry_at(&self, at: i64) {
        self.sync_next_retry_unix.store(at, Ordering::Relaxed);
    }

    /// `run()` is starting a lifecycle, so the retry it scheduled is no longer
    /// in the future: it is happening now. Left standing, the old time reads
    /// as "next try at 12:05" at 12:40, in the middle of a half-hour catch-up
    /// that Gmail is answering perfectly well.
    pub fn note_lifecycle_start(&self) {
        self.sync_next_retry_unix.store(0, Ordering::Relaxed);
    }

    /// GMAIL SYNC HAS ACTUALLY FAILED: a lifecycle ended in an error and no
    /// poll has succeeded since. Not merely "no poll yet": a first-run backfill
    /// runs for many minutes before its first poll, and so does every restart,
    /// and neither is an outage. This is what the client door reports as
    /// `sync.ok == false` and `triage.waiting_for_sync`.
    pub fn sync_failing(&self) -> bool {
        !self.poll_ok() && self.sync_consecutive_failures() > 0
    }

    /// The triage worker is holding off the model provider until `until`
    /// (unix seconds). Only ever moves later, like the engine's own cooldown.
    pub fn note_triage_cooldown(&self, until: i64) {
        self.triage_cooldown_until_unix
            .fetch_max(until, Ordering::Relaxed);
    }

    /// Whether the last poll succeeded (and no lifecycle error has followed).
    pub fn poll_ok(&self) -> bool {
        self.poll_ok.load(Ordering::Relaxed)
    }

    /// Unix seconds of the last successful poll, or `None` if none has.
    pub fn sync_last_success(&self) -> Option<i64> {
        match self.sync_last_success_unix.load(Ordering::Relaxed) {
            0 => None,
            at => Some(at),
        }
    }

    /// Failed lifecycles since the last successful poll.
    pub fn sync_consecutive_failures(&self) -> u64 {
        self.sync_consecutive_failures.load(Ordering::Relaxed)
    }

    /// The most recent Gmail failure since the last successful poll.
    pub fn sync_last_error(&self) -> Option<SyncError> {
        self.sync_last_error.lock().ok().and_then(|last| *last)
    }

    /// When `run()` will try again, or `None` when no retry is scheduled.
    pub fn sync_next_retry_at(&self) -> Option<i64> {
        match self.sync_next_retry_unix.load(Ordering::Relaxed) {
            0 => None,
            at => Some(at),
        }
    }

    /// The provider cooldown's end, or `None` when there is none in force.
    pub fn triage_cooldown_until(&self) -> Option<i64> {
        let until = self.triage_cooldown_until_unix.load(Ordering::Relaxed);
        (until > Utc::now().timestamp()).then_some(until)
    }

    /// Move the freshness stamp to now WITHOUT touching the run counters. The
    /// POLL LANE calls this per successful tick: a healthy daemon stays inside
    /// one `run_once` for weeks, so the run-level stamp alone would look like a
    /// mailbox that stopped syncing at boot.
    ///
    /// The poll lane and not the refine lane, deliberately (docs/NOTIFY.md
    /// §11.2). Sync freshness answers "are we still hearing from Gmail", which
    /// is what the staleness alert was always meant to mean; a daemon grinding
    /// through a long queue of model calls is busy, not stale, and stamping this
    /// from the refine lane would let a wedged poll hide behind it.
    pub fn stamp_sync_success(&self) {
        self.sync_last_success_unix
            .store(Utc::now().timestamp(), Ordering::Relaxed);
    }

    pub fn record_gmail_quota_retry(&self) {
        self.gmail_quota_retries.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_gmail_error(&self, kind: GmailErrorKind) {
        self.record_gmail_error_reason(kind, default_gmail_reason(kind));
    }

    /// [`Self::record_gmail_error`] with Google's structured reason (a known
    /// constant from `gmail_error_reason`, never free-form text), which is
    /// what the client shows on hover and in developer mode.
    pub fn record_gmail_error_reason(&self, kind: GmailErrorKind, reason: &'static str) {
        if let Ok(mut last) = self.sync_last_error.lock() {
            *last = Some(SyncError {
                kind,
                reason,
                at: Utc::now().timestamp(),
            });
        }
        self.count_gmail_error(kind);
    }

    /// COUNT a Gmail error WITHOUT showing it to anyone: the per-kind counter
    /// moves, the client-visible last error does not. For background work
    /// whose refusals are not the mailbox being out of sync (the archive
    /// walk): a 429 on a year-old week must not put a sync warning in front of
    /// somebody whose inbox is current. A credential failure is never quiet;
    /// callers send `Auth` through [`Self::record_gmail_error_reason`].
    pub fn count_gmail_error(&self, kind: GmailErrorKind) {
        let slot = match kind {
            GmailErrorKind::Auth => &self.gmail_auth,
            GmailErrorKind::Quota => &self.gmail_quota,
            GmailErrorKind::Http => &self.gmail_http,
            GmailErrorKind::Network => &self.gmail_network,
        };
        slot.fetch_add(1, Ordering::Relaxed);
        // A credential failure is the one Gmail error a person can DO something
        // about, so it gets a state as well as a count. Only the first one in
        // an outage stamps: `compare_exchange` against 0 leaves an existing
        // stamp where it is, so the value keeps meaning "since when".
        if kind == GmailErrorKind::Auth {
            let _ = self.gmail_auth_failed_since.compare_exchange(
                0,
                Utc::now().timestamp(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
    }

    /// A catch-up is starting over `total` messages.
    pub fn catchup_begin(&self, total: u64) {
        self.catchup_total.store(total, Ordering::Relaxed);
        self.catchup_done.store(0, Ordering::Relaxed);
    }

    /// Widen an in-flight catch-up's denominator without resetting its
    /// progress: the SENT phase is more of the same wait, not a new one.
    pub fn catchup_begin_extend(&self, total: u64) {
        self.catchup_total.store(total, Ordering::Relaxed);
    }

    /// One more message of the catch-up is fetched and ingested.
    pub fn catchup_step(&self) -> u64 {
        self.catchup_done.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The catch-up is over, whether it finished or bailed. Cleared on BOTH
    /// paths: a pair left standing after an error would report a run that is
    /// not happening, which is a worse lie than saying nothing.
    pub fn catchup_end(&self) {
        self.catchup_total.store(0, Ordering::Relaxed);
        self.catchup_done.store(0, Ordering::Relaxed);
    }

    /// Where the archive walk stands: its cursor, and whether it has reached
    /// its target. Called each time the walk reads or moves the cursor.
    pub fn note_archive_walk(&self, walked_to: chrono::DateTime<Utc>, complete: bool) {
        self.archive_walked_to_unix
            .store(walked_to.timestamp(), Ordering::Relaxed);
        self.archive_complete
            .store(u64::from(complete), Ordering::Relaxed);
    }

    /// Where the forward pass stands. See the field.
    pub fn note_archive_covered_to(&self, covered_to: chrono::DateTime<Utc>) {
        self.archive_covered_to_unix
            .store(covered_to.timestamp(), Ordering::Relaxed);
    }

    /// What is holding the walk off, or `None` when nothing is.
    pub fn note_archive_hold(&self, hold: Option<ArchiveHold>) {
        self.archive_hold
            .store(hold.map_or(0, |hold| hold as u64), Ordering::Relaxed);
    }

    /// The hold last reported. `None`: walking, finished, or off.
    pub fn archive_hold(&self) -> Option<ArchiveHold> {
        let index = self.archive_hold.load(Ordering::Relaxed);
        ArchiveHold::ALL
            .into_iter()
            .find(|hold| *hold as u64 == index)
    }

    /// The forward edge last reported, unix seconds; 0 before the first.
    pub fn archive_covered_to(&self) -> i64 {
        self.archive_covered_to_unix.load(Ordering::Relaxed)
    }

    /// The walk stepped over one message.
    pub fn count_archive_skipped(&self) {
        self.archive_skipped.fetch_add(1, Ordering::Relaxed);
    }

    /// Messages the walk has stepped over in this process.
    pub fn archive_skipped(&self) -> u64 {
        self.archive_skipped.load(Ordering::Relaxed)
    }

    /// `(walked_to unix seconds, complete)` of the archive walk, or `None`
    /// before it has looked at its cursor in this process.
    pub fn archive_walk(&self) -> Option<(i64, bool)> {
        match self.archive_walked_to_unix.load(Ordering::Relaxed) {
            0 => None,
            at => Some((at, self.archive_complete.load(Ordering::Relaxed) == 1)),
        }
    }

    /// `(done, total)` of a catch-up in flight, or `None` when none is.
    pub fn catchup_progress(&self) -> Option<(u64, u64)> {
        match self.catchup_total.load(Ordering::Relaxed) {
            0 => None,
            total => Some((self.catchup_done.load(Ordering::Relaxed), total)),
        }
    }

    /// A credential just worked: the mailbox is connected again.
    ///
    /// The pair to [`SyncMetrics::record_gmail_error`]'s auth arm, and it has to
    /// be called on the SUCCESS path or the state would only ever latch on. A
    /// reconnect that fixed the mailbox but left a banner up would send the
    /// person round the loop a second time.
    pub fn note_credential_ok(&self) {
        self.gmail_auth_failed_since.store(0, Ordering::Relaxed);
    }

    /// When the current credential outage began, or `None` while connected.
    pub fn gmail_auth_failed_since(&self) -> Option<i64> {
        match self.gmail_auth_failed_since.load(Ordering::Relaxed) {
            0 => None,
            at => Some(at),
        }
    }

    /// Agent-stage outcomes preserve the existing dashboard metric family.
    /// Revisit investigations use the same counter once, rather than pretending
    /// the retired two-stage classifier also executed.
    pub fn record_agent(&self, outcome: AgentVerdict) {
        let slot = match outcome {
            AgentVerdict::Applied => &self.agent_applied,
            AgentVerdict::Stale => &self.agent_stale,
            AgentVerdict::Retryable => &self.agent_retryable,
            AgentVerdict::Failed => &self.agent_failed,
            AgentVerdict::Deferred => &self.agent_deferred,
        };
        slot.fetch_add(1, Ordering::Relaxed);
        if outcome == AgentVerdict::Applied {
            self.stamp_llm_ok();
        }
    }

    pub fn record_stage1(&self, verdict: Stage1Verdict) {
        let slot = match verdict {
            Stage1Verdict::Ok => &self.stage1_ok,
            Stage1Verdict::Fallback => &self.stage1_fallback,
            Stage1Verdict::StaleSkipped => &self.stage1_stale_skipped,
        };
        slot.fetch_add(1, Ordering::Relaxed);
        if verdict == Stage1Verdict::Ok {
            self.stamp_llm_ok();
        }
    }

    pub fn record_revisit(&self, verdict: RevisitVerdict) {
        let slot = match verdict {
            RevisitVerdict::Ok => &self.revisit_ok,
            RevisitVerdict::Fallback => &self.revisit_fallback,
        };
        slot.fetch_add(1, Ordering::Relaxed);
        if verdict == RevisitVerdict::Ok {
            self.stamp_llm_ok();
        }
    }

    pub fn record_stage2(&self, verdict: Stage2Verdict) {
        let slot = match verdict {
            Stage2Verdict::Ok => &self.stage2_ok,
            Stage2Verdict::Refused => &self.stage2_refused,
            Stage2Verdict::Failed => &self.stage2_failed,
            Stage2Verdict::Retryable => &self.stage2_retryable,
            Stage2Verdict::StaleSkipped => &self.stage2_stale_skipped,
        };
        slot.fetch_add(1, Ordering::Relaxed);
        if verdict == Stage2Verdict::Ok {
            self.stamp_llm_ok();
        }
    }

    /// One lane's decision about one message. NOT gated on the decision being
    /// interesting: a lane that declines is as much a fact as one that buzzes,
    /// and the pair is the only way the threshold ever moves from real data.
    pub fn record_notify(&self, lane: NotifyLane, decision: NotifyDecision) {
        self.notify_decisions[lane as usize][decision as usize].fetch_add(1, Ordering::Relaxed);
    }

    /// One fast-lane notification's age at the moment its `events` row landed,
    /// measured from `triage.notify_eligible_at` — WHEN WE FIRST SAW the
    /// message, not when the sender says they sent it.
    ///
    /// Call it on a `sent` and nowhere else: see [`SyncMetrics::notify_fast`].
    /// A non-finite or negative value records as 0 rather than poisoning the
    /// sum, because a clock that went backwards must not make a dashboard
    /// unreadable for the rest of the process's life.
    pub fn observe_notify_fast(&self, secs: f64) {
        self.notify_fast.observe(secs);
    }

    /// One sender-falloff answer (`triage::falloff`).
    pub fn record_cheap_triage(&self, outcome: CheapOutcome) {
        self.cheap_triage[outcome as usize].fetch_add(1, Ordering::Relaxed);
    }

    /// One config-level LLM failure (see [`crate::triage::llm::is_config_failure`]):
    /// the pass stopped, rows stayed queued, and no verdict landed. Every pass
    /// that breaks on a config failure counts here, so one series answers "is
    /// this tenant's LLM path broken" no matter which pass noticed first.
    pub fn record_llm_config_failure(&self) {
        self.llm_config_failures.fetch_add(1, Ordering::Relaxed);
    }

    /// One config-level failure of the TRANSLATE pass, counted apart from
    /// [`Self::record_llm_config_failure`]: translation runs its own model and
    /// its own cooldown, so a translate model missing from an allow-list must
    /// not read as "triage is stalled". Once per row per run of releases.
    pub fn record_translate_config_failure(&self) {
        self.translate_config_failures
            .fetch_add(1, Ordering::Relaxed);
    }

    /// A first backfill stopped waiting for the embedder at the ceiling and went
    /// ahead without one.
    pub fn record_embedder_gate_timeout(&self) {
        self.embedder_gate_timeouts.fetch_add(1, Ordering::Relaxed);
    }

    fn stamp_llm_ok(&self) {
        self.llm_last_ok_unix
            .store(Utc::now().timestamp(), Ordering::Relaxed);
    }

    /// Count one carrier-API poll. A successful one ALSO moves the freshness
    /// stamp, so the two can never disagree about whether a carrier has ever
    /// answered.
    pub fn record_carrier_poll(&self, carrier: PollCarrier, outcome: CarrierPollOutcome) {
        // Both indices come from closed enums whose `ALL` arrays size the table,
        // so this cannot be out of bounds.
        self.carrier_poll[carrier as usize][outcome as usize].fetch_add(1, Ordering::Relaxed);
        if outcome == CarrierPollOutcome::Ok {
            self.carrier_poll_last_success_unix
                .store(Utc::now().timestamp(), Ordering::Relaxed);
        }
    }

    /// The embedding session was just loaded (`true`) or dropped (`false`).
    /// Idempotent: the reaper and the reload path both set an absolute state
    /// rather than stepping a counter, so a missed edge cannot make the gauge
    /// drift away from what is actually resident.
    pub fn set_embedder_loaded(&self, loaded: bool) {
        self.embedder_loaded
            .store(u64::from(loaded), Ordering::Relaxed);
    }

    /// Whether the APNs pusher task was spawned. An absolute state, set once.
    pub fn set_apns_pusher_enabled(&self, enabled: bool) {
        self.apns_pusher_enabled
            .store(u64::from(enabled), Ordering::Relaxed);
    }

    /// Count one device token's APNs result.
    pub fn record_apns_push(&self, outcome: ApnsPushOutcome) {
        self.apns_push_results[outcome as usize].fetch_add(1, Ordering::Relaxed);
    }

    /// A poll advanced a shipment's status (`apply_carrier_track` said so).
    pub fn record_shipment_advanced(&self) {
        self.shipments_advanced_by_poll
            .fetch_add(1, Ordering::Relaxed);
    }

    fn get(&self, slot: &AtomicU64) -> f64 {
        slot.load(Ordering::Relaxed) as f64
    }
}

/// Why the archive walk is holding off. The discriminants are what the
/// metrics slot stores, so 0 stays "not held".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveHold {
    /// No poll has succeeded yet in this lifecycle.
    Poll = 1,
    /// A first backfill or a catch-up is fetching a window of mail.
    Window = 2,
    /// The embedder's init has not resolved either way.
    Embedder = 3,
    /// Under the free-space floor (`sync.archive_min_free_mb` or a fifth of
    /// the volume, at most 5 GiB), or free space could not be read.
    Disk = 4,
    /// The clock reads before 2024.
    Clock = 5,
    /// Gmail refused the walk for quota three times this UTC day.
    QuotaDay = 6,
    /// The database itself is at `sync.archive_max_db_mb`.
    DbSize = 7,
}

impl ArchiveHold {
    pub const ALL: [Self; 7] = [
        Self::Poll,
        Self::Window,
        Self::Embedder,
        Self::Disk,
        Self::Clock,
        Self::QuotaDay,
        Self::DbSize,
    ];

    /// The `reason` label, and the word the log line uses.
    pub fn label(self) -> &'static str {
        match self {
            Self::Poll => "poll",
            Self::Window => "window",
            Self::Embedder => "embedder",
            Self::Disk => "disk",
            Self::Clock => "clock",
            Self::QuotaDay => "quota_day",
            Self::DbSize => "db_size",
        }
    }
}

// --- notify fast-lane latency ---------------------------------------------------

/// Upper bounds of the fast-lane notification histogram, in seconds, ascending.
///
/// A HUMAN-SCALE ladder, not the HTTP one: this measures mail arriving to a
/// phone buzzing, where the interesting range is "immediate" to "too late" and
/// nobody cares about the difference between 300ms and 400ms. 0.5 and 1 are the
/// deterministic paths (a sealed ping, a suppressed row) and the fast happy
/// case; 2, 4 and 8 bracket a model call, with 8 sitting exactly on
/// `notify.fast_timeout_secs` so the bucket boundary and the timeout are the
/// same number; and 16, 32, 60 are the tail that a `+Inf` alone would hide.
/// Anything past 60s is the rescue window's problem, not this histogram's.
pub const NOTIFY_FAST_BUCKETS: [f64; 8] = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 60.0];

/// One unlabeled histogram: fast-lane first sight to `events` row.
///
/// Buckets are stored NON-cumulative (an observation lands in exactly one) and
/// cumulated at render, the same shape [`HttpSeries`] uses, so an observe is one
/// atomic add rather than one per bound.
#[derive(Debug, Default)]
struct NotifyFastHistogram {
    buckets: [AtomicU64; NOTIFY_FAST_BUCKETS.len()],
    /// Observations above the top bound: the `+Inf` bucket's own share.
    overflow: AtomicU64,
    count: AtomicU64,
    /// The sum in MILLISECONDS, so it stays an integer under an atomic;
    /// rendered as seconds. Milliseconds rather than the HTTP histogram's
    /// microseconds because this scale is seconds, not milliseconds, and a
    /// microsecond sum would be counting to a trillion for no resolution
    /// anybody reads.
    sum_millis: AtomicU64,
}

impl NotifyFastHistogram {
    fn observe(&self, seconds: f64) {
        // A negative or non-finite duration is a clock that moved, not a fast
        // notification: clamp rather than poison every percentile after it.
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        match NOTIFY_FAST_BUCKETS
            .iter()
            .position(|bound| seconds <= *bound)
        {
            Some(i) => self.buckets[i].fetch_add(1, Ordering::Relaxed),
            None => self.overflow.fetch_add(1, Ordering::Relaxed),
        };
        self.count.fetch_add(1, Ordering::Relaxed);
        self.sum_millis
            .fetch_add((seconds * 1e3).round() as u64, Ordering::Relaxed);
    }
}

/// The fast-lane latency histogram. PRESENT AT ZERO, like every other family
/// here: a daemon that has not buzzed yet and a daemon whose scrape is broken
/// must not look the same, and `histogram_quantile` over an absent family
/// evaluates to nothing rather than to "no data yet".
fn render_notify_fast(e: &mut Exposition, h: &NotifyFastHistogram) {
    const NAME: &str = "squelchd_notify_fast_seconds";
    e.family(
        NAME,
        MetricKind::Histogram,
        "Fast-lane notification latency: from when the daemon first saw the message \
         (triage.notify_eligible_at) to the events row landing. Observed on a fast-lane \
         `sent` only, so a decline never drags the percentile.",
    );
    let bucket = format!("{NAME}_bucket");
    let mut cumulative = 0u64;
    for (i, bound) in NOTIFY_FAST_BUCKETS.iter().enumerate() {
        cumulative += h.buckets[i].load(Ordering::Relaxed);
        let le = fmt_value(*bound);
        e.sample(&bucket, &[("le", le.as_str())], cumulative as f64);
    }
    let total = h.count.load(Ordering::Relaxed);
    e.sample(&bucket, &[("le", "+Inf")], total as f64);
    e.sample(
        &format!("{NAME}_sum"),
        &[],
        h.sum_millis.load(Ordering::Relaxed) as f64 / 1e3,
    );
    e.sample(&format!("{NAME}_count"), &[], total as f64);
}

// --- HTTP latency --------------------------------------------------------------

/// Upper bounds of the HTTP latency histogram, in seconds, ascending.
///
/// Ten rather than a client library's dozen-plus, and the reason is not
/// resolution: every bound is one sample per (route, method, status) series on
/// every scrape, and the hosted scrape job's `sample_limit` sheds a WHOLE
/// tenant's scrape when the total goes over (deploy/hosted/80-monitoring.yaml
/// sizes that limit from [`HTTP_SERIES_CAP`] and this length; change either
/// and re-do that arithmetic). The top bound is 10s because anything past it
/// is "broken", and the difference between 20s and 40s is not a number a
/// dashboard needs.
///
/// The bottom bounds matter more than they look: every store read is single-digit milliseconds, and a histogram whose lowest
/// bound is 100ms would render that whole regime as one flat line.
pub const HTTP_BUCKETS: [f64; 10] = [0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 10.0];

/// Distinct (route, method, status) series the histogram will hold before it
/// starts DROPPING new ones. The label set is closed by construction (see
/// [`HttpMetrics::observe`]) and a daemon touching every route template with
/// two status classes each sits well under this, so hitting the cap means a
/// bug, and the counter it bumps is the tell. The cap exists because the
/// alternative failure is worse: an unbounded family blows the scrape's
/// `sample_limit` and the tenant vanishes from every panel at once.
pub const HTTP_SERIES_CAP: usize = 200;

/// The one label value a request that matched no route gets. The actual path
/// of such a request is attacker-chosen and must never become a label.
pub const HTTP_ROUTE_UNMATCHED: &str = "unmatched";

/// What a request spends its time WAITING on, as the `class` label of the
/// latency histogram. Assigned per (method, route template) by `ROUTE_CLASSES`
/// in `crates/squelch-api/src/http_metrics.rs`.
///
/// It exists so a dashboard can keep two populations apart without naming
/// routes. A store read is single-digit milliseconds and a model call is
/// seconds; plotted on one axis the second flattens the first, and a p95 over
/// both describes neither. A new kind of slow-by-design route (one that waits
/// on a carrier, say) is a new variant here and a row in that table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RouteClass {
    /// The daemon's own work: the store, the router, auth.
    Local,
    /// The handler awaits a language model before it answers, so its latency
    /// is the provider's and is expected to be seconds.
    Llm,
}

impl RouteClass {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Llm => "llm",
        }
    }
}

/// Latency of the HTTP doors, one histogram series per (route template, method,
/// status class).
///
/// WHY THIS EXISTS: the edge proxy's histogram carries no path. When the hosted
/// p95 sat at "1.1s" for weeks, attributing it meant timing SQL by hand against
/// a copy of a store, because nothing in the fleet could say WHICH request was
/// slow. This can.
///
/// WHAT IT MEASURES: arrival of the request at the router to the moment the
/// handler returns its response HEAD. A streaming body — the SSE feed, a large
/// thread — is not waited for, so this is the daemon's own time and not the
/// client's bandwidth, and a feed connection open for six hours records as the
/// milliseconds it took to start, not as six hours. Traefik's number includes
/// the body; the two are meant to be read against each other.
///
/// LABELS ARE A CLOSED SET, per the module's rule that nothing per-message ever
/// becomes a label: `route` is the router's own template (`/client/thread/{thread_id}`,
/// never the id) or [`HTTP_ROUTE_UNMATCHED`]; `method` is one of the nine
/// standard verbs or `other`; `status` is a class (`2xx`), not a code; `class`
/// is a [`RouteClass`], decided by the route and method, so it adds no series.
/// Series are capped at [`HTTP_SERIES_CAP`] on top of that.
#[derive(Debug, Default)]
pub struct HttpMetrics {
    series: RwLock<HashMap<HttpKey, Arc<HttpSeries>>>,
    /// Observations refused because the series table was full. Present at 0 so
    /// a scrape can alert on it moving.
    dropped: AtomicU64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct HttpKey {
    route: String,
    method: &'static str,
    status: &'static str,
    class: RouteClass,
}

/// One series. Buckets are stored NON-cumulative (each observation lands in
/// exactly one) and cumulated at render, so an observe is one atomic add per
/// bucket rather than one per bound.
#[derive(Debug, Default)]
struct HttpSeries {
    buckets: [AtomicU64; HTTP_BUCKETS.len()],
    /// Observations above the top bound: the `+Inf` bucket's own share.
    overflow: AtomicU64,
    count: AtomicU64,
    /// The sum in MICROSECONDS, so it stays an integer under an atomic; rendered
    /// as seconds.
    sum_micros: AtomicU64,
}

impl HttpMetrics {
    /// Record one request. `route` must already be the template or
    /// [`HTTP_ROUTE_UNMATCHED`]; this method normalizes the method and status
    /// labels itself, and `class` is an enum, so no caller can widen the set.
    pub fn observe(&self, route: &str, method: &str, status: u16, class: RouteClass, seconds: f64) {
        let key = HttpKey {
            route: route.to_owned(),
            method: normalize_method(method),
            status: status_class(status),
            class,
        };
        let series = match self
            .series
            .read()
            .ok()
            .and_then(|map| map.get(&key).cloned())
        {
            Some(series) => series,
            None => {
                let Ok(mut map) = self.series.write() else {
                    return;
                };
                if !map.contains_key(&key) && map.len() >= HTTP_SERIES_CAP {
                    self.dropped.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                map.entry(key).or_default().clone()
            }
        };
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        match HTTP_BUCKETS.iter().position(|bound| seconds <= *bound) {
            Some(i) => series.buckets[i].fetch_add(1, Ordering::Relaxed),
            None => series.overflow.fetch_add(1, Ordering::Relaxed),
        };
        series.count.fetch_add(1, Ordering::Relaxed);
        series
            .sum_micros
            .fetch_add((seconds * 1e6).round() as u64, Ordering::Relaxed);
    }

    /// Every series, sorted by key so an exposition is deterministic.
    fn snapshot(&self) -> Vec<(HttpKey, Arc<HttpSeries>)> {
        let mut rows: Vec<_> = match self.series.read() {
            Ok(map) => map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            Err(_) => Vec::new(),
        };
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
    }
}

/// The nine verbs of RFC 9110, or `other`: an extension method is a string the
/// client chose.
fn normalize_method(method: &str) -> &'static str {
    match method {
        "GET" => "GET",
        "HEAD" => "HEAD",
        "POST" => "POST",
        "PUT" => "PUT",
        "DELETE" => "DELETE",
        "PATCH" => "PATCH",
        "OPTIONS" => "OPTIONS",
        "CONNECT" => "CONNECT",
        "TRACE" => "TRACE",
        _ => "other",
    }
}

/// `2xx`-style class. A code outside 100..=599 cannot come from axum, but the
/// label set stays closed even if one somehow does.
fn status_class(status: u16) -> &'static str {
    match status / 100 {
        1 => "1xx",
        2 => "2xx",
        3 => "3xx",
        4 => "4xx",
        5 => "5xx",
        _ => "other",
    }
}

/// The histogram family plus its drop counter.
fn render_http(e: &mut Exposition, http: &HttpMetrics) {
    const NAME: &str = "squelchd_http_request_duration_seconds";
    e.family(
        NAME,
        MetricKind::Histogram,
        "Request arrival to response head on the HTTP doors, by route template, method and status class. Streaming bodies are not waited for. class=llm marks a route that awaits a model and is slow by design.",
    );
    let bucket = format!("{NAME}_bucket");
    let sum = format!("{NAME}_sum");
    let count = format!("{NAME}_count");
    for (key, series) in http.snapshot() {
        let base = [
            ("route", key.route.as_str()),
            ("method", key.method),
            ("status", key.status),
            ("class", key.class.label()),
        ];
        let mut cumulative = 0u64;
        for (i, bound) in HTTP_BUCKETS.iter().enumerate() {
            cumulative += series.buckets[i].load(Ordering::Relaxed);
            let le = fmt_value(*bound);
            let labels = [base[0], base[1], base[2], base[3], ("le", le.as_str())];
            e.sample(&bucket, &labels, cumulative as f64);
        }
        let total = series.count.load(Ordering::Relaxed);
        let labels = [base[0], base[1], base[2], base[3], ("le", "+Inf")];
        e.sample(&bucket, &labels, total as f64);
        e.sample(
            &sum,
            &base,
            series.sum_micros.load(Ordering::Relaxed) as f64 / 1e6,
        );
        e.sample(&count, &base, total as f64);
    }
    e.scalar(
        "squelchd_http_metrics_series_dropped_total",
        MetricKind::Counter,
        "Requests not recorded because the latency histogram hit its series cap; anything above 0 is a bug.",
        http.dropped.load(Ordering::Relaxed) as f64,
    );
}

// --- text exposition ---------------------------------------------------------

/// Prometheus metric type, as it appears on the `# TYPE` line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricKind {
    Counter,
    Gauge,
    Histogram,
}

impl MetricKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Counter => "counter",
            Self::Gauge => "gauge",
            Self::Histogram => "histogram",
        }
    }
}

/// Builder for the text exposition format (v0.0.4): per family a `# HELP` and a
/// `# TYPE` line, then its samples, then a trailing newline the parser needs on
/// the last line like every other.
#[derive(Debug, Default)]
pub struct Exposition {
    out: String,
}

impl Exposition {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open a family. Must precede that family's samples, and a family must not
    /// be reopened — a scraper rejects an exposition whose samples for one name
    /// are interleaved with another's.
    pub fn family(&mut self, name: &str, kind: MetricKind, help: &str) {
        self.out.push_str("# HELP ");
        self.out.push_str(name);
        self.out.push(' ');
        // HELP escapes backslash and newline only; a quote is literal there.
        for c in help.chars() {
            match c {
                '\\' => self.out.push_str("\\\\"),
                '\n' => self.out.push_str("\\n"),
                c => self.out.push(c),
            }
        }
        self.out.push_str("\n# TYPE ");
        self.out.push_str(name);
        self.out.push(' ');
        self.out.push_str(kind.as_str());
        self.out.push('\n');
    }

    /// One sample line. `labels` are written in the order given and their values
    /// escaped; an empty slice writes the bare metric name.
    pub fn sample(&mut self, name: &str, labels: &[(&str, &str)], value: f64) {
        self.out.push_str(name);
        if !labels.is_empty() {
            self.out.push('{');
            for (i, (k, v)) in labels.iter().enumerate() {
                if i > 0 {
                    self.out.push(',');
                }
                self.out.push_str(k);
                self.out.push_str("=\"");
                push_label_value(&mut self.out, v);
                self.out.push('"');
            }
            self.out.push('}');
        }
        self.out.push(' ');
        self.out.push_str(&fmt_value(value));
        self.out.push('\n');
    }

    /// The common case: a family with exactly one unlabelled sample.
    pub fn scalar(&mut self, name: &str, kind: MetricKind, help: &str, value: f64) {
        self.family(name, kind, help);
        self.sample(name, &[], value);
    }

    pub fn finish(self) -> String {
        self.out
    }
}

/// Escape a label value: backslash, quote and newline are the three characters
/// the format cannot carry raw. Everything reaching here is ours (tier names,
/// ledger categories, a version string), but a category is written by whoever
/// adds the next extractor, so it is escaped rather than trusted.
fn push_label_value(out: &mut String, value: &str) {
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
}

/// Format a sample value. Whole numbers print without a decimal point so the
/// exposition reads like the integers these mostly are; everything else gets
/// Rust's shortest round-tripping form. Non-finite values use the format's own
/// spellings rather than Rust's `inf`/`NaN`.
fn fmt_value(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "+Inf" } else { "-Inf" }.to_string();
    }
    // 1e15 is where f64 stops representing consecutive integers exactly; past
    // it the default form is the honest one.
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{v:.0}");
    }
    format!("{v}")
}

// --- store-derived block -----------------------------------------------------

/// One ledger category's totals over all recorded days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmCategoryUsage {
    /// The ledger's own label (`stage1`, `stage2`, `extract_banking`, ...).
    pub category: String,
    pub calls: u64,
    /// The UNCACHED prompt remainder — cache writes/reads are separate below.
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_creation_tokens: u64,
    pub cache_read_tokens: u64,
}

/// Everything the db-derived half of a scrape needs, gathered by the caller in
/// ONE trip to the store so the endpoint holds the store mutex once.
#[derive(Debug, Clone)]
pub struct StoreSnapshot {
    pub stats: StoreStats,
    /// Every category the ledger has ever seen. NEVER a hand-written list: each
    /// extractor writes its own category, so naming them here would silently
    /// stop reporting the next one added.
    pub llm: Vec<LlmCategoryUsage>,
    /// Estimated spend behind `llm`, from [`estimate_cost_usd`].
    pub llm_cost_usd: f64,
    pub db_bytes: u64,
    /// The `-wal` sidecar; 0 when checkpointed away or absent.
    pub wal_bytes: u64,
    /// Unrevoked, non-console device tokens
    /// ([`crate::store::SqliteStore::count_client_devices`]).
    ///
    /// A GAUGE, and NOT the activation signal: it falls again when somebody
    /// revokes a phone, while activation is a fact about the past that nothing
    /// undoes. The stamp is read out of band by `squelchd token first-paired`;
    /// this is here so an operator can see the fleet's paired devices on a
    /// dashboard, and nothing reads it back.
    pub devices_paired: u64,
    /// Which app versions have connected, and when each last did
    /// ([`crate::store::SqliteStore::client_versions_seen`]): already folded to
    /// one entry per (platform, version) and capped, so this is the series list
    /// as it will be exported.
    pub clients: Vec<crate::store::ClientSeen>,
    /// When an app of each platform last did something
    /// ([`crate::store::SqliteStore::client_actions_seen`]): one entry per
    /// platform at most.
    pub client_actions: Vec<crate::store::ClientActed>,
    /// Durable investigation jobs, including delayed retries; excludes notifications.
    pub triage_jobs: [u64; 2],
    /// Today's investigation runs against the daily caps, and what they hold.
    pub triage_budget: crate::triage::agent_config::DailyBudgetStatus,
    /// The same rolling 24-hour manual re-triage window as /client/retriage.
    pub retriage: crate::types::RetriageProgress,
}

/// Roll the per-day ledger rows up into one total per category.
pub fn usage_from_ledger(rows: Vec<(String, Vec<Stage2UsageDay>)>) -> Vec<LlmCategoryUsage> {
    rows.into_iter()
        .map(|(category, days)| {
            let mut usage = LlmCategoryUsage {
                category,
                calls: 0,
                input_tokens: 0,
                output_tokens: 0,
                cache_creation_tokens: 0,
                cache_read_tokens: 0,
            };
            for d in days {
                usage.calls += d.calls;
                usage.input_tokens += d.input_tokens;
                usage.output_tokens += d.output_tokens;
                usage.cache_creation_tokens += d.cache_creation_tokens;
                usage.cache_read_tokens += d.cache_read_tokens;
            }
            usage
        })
        .collect()
}

/// The usage-ledger category the notify fast lane bills under, and the ONE
/// spelling of it: the sync engine writes rows with it, and both cost estimators
/// (here and `/client/usage`) price it off it. It exists as a shared const
/// because it is the only category whose prices are neither Stage-1's nor
/// Stage-2's, so a typo would not be a missing row, it would be a row costed at
/// 25x by falling through to the Stage-1 arm.
pub const NOTIFY_USAGE_CATEGORY: &str = "notify";

/// The rule card's suggested sentence. Runs the notify model, so it is priced
/// at notify rates; see [`runs_notify_model`].
pub const RULE_SUGGEST_USAGE_CATEGORY: &str = "rule_suggest";

/// The sitrep headline. Runs the notify model, so it is priced at notify rates.
pub const FYE_HEADLINE_USAGE_CATEGORY: &str = "fye_headline";

/// Smart clear's model pass. Runs ITS OWN model
/// ([`crate::config::SmartClearConfig::model`]), so it is priced at neither the
/// notify rates nor Stage-1's: the fourth arm of both cost estimators.
pub const SMART_CLEAR_USAGE_CATEGORY: &str = "smart_clear";

/// The owner-profile pass (docs/UNDERSTANDING.md §2.3). Runs the configured
/// INVESTIGATION model, the one stage 2 runs, so both cost estimators price it
/// at the stage-2 rates ([`runs_investigation_model`]); left to fall through it
/// would be costed at Stage-1's.
pub const PROFILE_USAGE_CATEGORY: &str = "profile";

/// Does this ledger category run the investigation model (stage 2's)? The one
/// list both cost estimators consult, for the reason [`runs_notify_model`] is.
pub fn runs_investigation_model(category: &str) -> bool {
    category == "stage2"
        || category == STAGE2_BATCH_USAGE_CATEGORY
        || category == STAGE2_CHEAP_USAGE_CATEGORY
        || category == PROFILE_USAGE_CATEGORY
}

/// The ledger category for investigations answered through the Message
/// Batches API (`triage::batch`): the stage-2 model at half its price. Its
/// own line so both cost estimators can price it, and so the spend split
/// between the two transports stays visible.
pub const STAGE2_BATCH_USAGE_CATEGORY: &str = "stage2_batch";

/// The ledger category for batched investigations the sender falloff sent to
/// `agent.cheap_model` (`triage::falloff`).
pub const STAGE2_CHEAP_USAGE_CATEGORY: &str = "stage2_batch_cheap";

/// `agent.cheap_model`'s list price over the stage-2 model's: Sonnet 5.5 is
/// half of Opus 5.5 on input, output, cache writes and cache reads alike.
/// Move it with either model.
pub const CHEAP_MODEL_PRICE_FACTOR: f64 = 0.5;

/// What a ledger category pays of the stage-2 model's list price: half for
/// the batch API, that times the cheaper model's ratio for the falloff, all
/// of it for everything else. Both cost estimators apply it.
pub fn price_factor(category: &str) -> f64 {
    if category == STAGE2_BATCH_USAGE_CATEGORY {
        0.5
    } else if category == STAGE2_CHEAP_USAGE_CATEGORY {
        0.5 * CHEAP_MODEL_PRICE_FACTOR
    } else {
        1.0
    }
}

/// Does this ledger category run [`crate::config::NotifyConfig::model`]? The
/// ONE list both cost estimators consult, so a small-model category cannot be
/// priced as small in one and as Stage-1 in the other.
pub fn runs_notify_model(category: &str) -> bool {
    category == NOTIFY_USAGE_CATEGORY
        || category == RULE_SUGGEST_USAGE_CATEGORY
        || category == FYE_HEADLINE_USAGE_CATEGORY
        || category == crate::triage::access::USAGE_CATEGORY
        || category == crate::triage::unsub_page::USAGE_CATEGORY
        || category == crate::triage::unsub_agent::USAGE_CATEGORY
        || category == crate::gcal::place::USAGE_CATEGORY
        || category == crate::gcal::remind::USAGE_CATEGORY
}

/// Estimated spend for a ledger rollup, costed exactly as `/client/usage` does.
/// FIVE arms: [`crate::translate::USAGE_CATEGORY`] runs the translate model at
/// `translate.price_*`, [`SMART_CLEAR_USAGE_CATEGORY`] runs its own model at
/// `smart_clear.price_*`, and then the three below.
/// The three: `stage2` runs the capable model and its prices,
/// [`NOTIFY_USAGE_CATEGORY`] runs the small notify model and ITS prices, and
/// everything else — Stage-1, every extractor, revisits — shares the stage-1
/// small model's config, so it costs at stage-1 rates.
///
/// The notify arm is not a nicety. The fast lane runs on Haiku at roughly a
/// thousandth of a dollar a message while Stage-1 runs Opus; folding it into the
/// stage-1 arm would bill every notify call at ~25x what it cost and make the
/// one lane cheap enough to run on every message look like the expensive one.
/// Switching a model without updating its `price_*_per_mtok` makes this drift,
/// there as here.
pub fn estimate_cost_usd(usage: &[LlmCategoryUsage], config: &Config) -> f64 {
    usage
        .iter()
        .map(|u| {
            let (price_in, price_out) = if runs_investigation_model(&u.category) {
                (
                    config.stage2.price_in_per_mtok,
                    config.stage2.price_out_per_mtok,
                )
            } else if u.category == crate::translate::USAGE_CATEGORY {
                // Its own model (Sonnet 5 by default) and its own prices:
                // neither the Stage-1 arm's nor the notify model's.
                (
                    config.translate.price_in_per_mtok,
                    config.translate.price_out_per_mtok,
                )
            } else if runs_notify_model(&u.category) {
                (
                    config.notify.price_in_per_mtok,
                    config.notify.price_out_per_mtok,
                )
            } else if u.category == SMART_CLEAR_USAGE_CATEGORY {
                (
                    config.smart_clear.price_in_per_mtok,
                    config.smart_clear.price_out_per_mtok,
                )
            } else {
                (
                    config.stage1.price_in_per_mtok,
                    config.stage1.price_out_per_mtok,
                )
            };
            price_factor(&u.category)
                * ((u.input_tokens as f64 / 1_000_000.0) * price_in
                    + (u.output_tokens as f64 / 1_000_000.0) * price_out
                    + (u.cache_creation_tokens as f64 / 1_000_000.0)
                        * price_in
                        * crate::config::CACHE_WRITE_INPUT_MULT
                    + (u.cache_read_tokens as f64 / 1_000_000.0)
                        * price_in
                        * crate::config::CACHE_READ_INPUT_MULT)
        })
        .sum()
}

/// Size of the sqlite db and its `-wal` sidecar. A file that is absent or
/// unreadable reports 0: a scrape must not fail because sqlite checkpointed the
/// wal away between the metadata call and this one.
pub fn db_file_sizes(db_path: &std::path::Path) -> (u64, u64) {
    let size = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let mut wal = db_path.as_os_str().to_os_string();
    wal.push("-wal");
    (size(db_path), size(std::path::Path::new(&wal)))
}

/// The whole exposition: the in-process registry always, plus the db-derived
/// families when the caller managed to read the store.
pub fn render(metrics: &SyncMetrics, db: Option<&StoreSnapshot>) -> String {
    let mut e = Exposition::new();

    // The workspace pins ONE version across every crate, so core's is the
    // daemon's.
    e.family(
        "squelchd_build_info",
        MetricKind::Gauge,
        "Build information for the running daemon; the value is always 1.",
    );
    e.sample(
        "squelchd_build_info",
        &[("version", env!("CARGO_PKG_VERSION"))],
        1.0,
    );

    // 0 UNTIL THE FIRST SUCCESS, not absent: `time() - metric` on a daemon that
    // has never synced then reads as ~56 years stale and fires, which is
    // exactly right. An absent series would instead make the alert silently
    // evaluate to nothing for the one tenant most likely to be broken.
    e.scalar(
        "squelchd_gmail_auth_failed_since_timestamp_seconds",
        MetricKind::Gauge,
        "Unix timestamp of the first credential failure in the current outage; 0 while the mailbox is connected.",
        metrics.gmail_auth_failed_since.load(Ordering::Relaxed) as f64,
    );
    e.scalar(
        "squelchd_sync_last_success_timestamp_seconds",
        MetricKind::Gauge,
        "Unix timestamp of the last successful sync tick; 0 if this daemon has never synced.",
        metrics.sync_last_success_unix.load(Ordering::Relaxed) as f64,
    );

    e.family(
        "squelchd_sync_runs_total",
        MetricKind::Counter,
        "Sync runs by outcome, counted where the run loop retries.",
    );
    e.sample(
        "squelchd_sync_runs_total",
        &[("outcome", "ok")],
        metrics.get(&metrics.sync_runs_ok),
    );
    e.sample(
        "squelchd_sync_runs_total",
        &[("outcome", "error")],
        metrics.get(&metrics.sync_runs_err),
    );

    e.scalar(
        "squelchd_sync_consecutive_failures",
        MetricKind::Gauge,
        "Sync failures since the last success; 0 while sync is healthy.",
        metrics.get(&metrics.sync_consecutive_failures),
    );

    let (done, total) = metrics.catchup_progress().unwrap_or((0, 0));
    e.scalar(
        "squelchd_catchup_messages_done",
        MetricKind::Gauge,
        "Messages fetched in the current catch-up; 0 when idle.",
        done as f64,
    );
    e.scalar(
        "squelchd_catchup_messages_total",
        MetricKind::Gauge,
        "Messages listed for the current catch-up; grows when SENT is listed, 0 when idle.",
        total as f64,
    );

    // Both always emitted, 0 included, so a tenant whose walk never started
    // reads as a 0 a dashboard can see rather than as a missing series.
    e.scalar(
        "squelchd_archive_walked_to_timestamp_seconds",
        MetricKind::Gauge,
        "Unix timestamp the archive walk has fully covered back to; 0 until the walk has run in this process, and while the archive is off.",
        metrics.archive_walked_to_unix.load(Ordering::Relaxed) as f64,
    );
    e.scalar(
        "squelchd_archive_complete",
        MetricKind::Gauge,
        "1 once the archive walk has reached sync.archive_days back, else 0.",
        metrics.get(&metrics.archive_complete),
    );
    e.scalar(
        "squelchd_archive_covered_to_timestamp_seconds",
        MetricKind::Gauge,
        "Unix timestamp the archive walk's forward pass has covered up to (mail carrying neither INBOX nor SENT); 0 until the walk has run in this process.",
        metrics.archive_covered_to_unix.load(Ordering::Relaxed) as f64,
    );
    // Every reason always present, so "held on disk" is a series going to 1
    // and not one appearing. All 0: walking, finished, or switched off.
    e.family(
        "squelchd_archive_held",
        MetricKind::Gauge,
        "1 for the reason the archive walk is currently holding off, else 0: poll (no successful poll yet), window (a backfill or catch-up is fetching), embedder (its init has not resolved), disk (free space under the larger of sync.archive_min_free_mb and a fifth of the volume capped at 5 GiB, or unreadable), clock (the clock reads before 2024), quota_day (Gmail refused the walk three times today), db_size (the database is at sync.archive_max_db_mb).",
    );
    let held = metrics.archive_hold();
    for hold in ArchiveHold::ALL {
        e.sample(
            "squelchd_archive_held",
            &[("reason", hold.label())],
            f64::from(u8::from(held == Some(hold))),
        );
    }
    e.scalar(
        "squelchd_archive_skipped_messages_total",
        MetricKind::Counter,
        "Messages the archive walk stepped over: deleted before their fetch, or failing on three separate passes. Each is logged by Gmail id and error kind.",
        metrics.get(&metrics.archive_skipped),
    );

    e.scalar(
        "squelchd_gmail_quota_retries_total",
        MetricKind::Counter,
        "Gmail quota retries scheduled within catch-up calls; recovered retries are not API failures.",
        metrics.get(&metrics.gmail_quota_retries),
    );

    e.family(
        "squelchd_gmail_api_errors_total",
        MetricKind::Counter,
        "Failed Gmail API calls by kind.",
    );
    for (kind, slot) in [
        (GmailErrorKind::Auth, &metrics.gmail_auth),
        (GmailErrorKind::Quota, &metrics.gmail_quota),
        (GmailErrorKind::Http, &metrics.gmail_http),
        (GmailErrorKind::Network, &metrics.gmail_network),
    ] {
        e.sample(
            "squelchd_gmail_api_errors_total",
            &[("kind", kind.label())],
            metrics.get(slot),
        );
    }

    e.family(
        "squelchd_triage_verdicts_total",
        MetricKind::Counter,
        "Triage rows processed by stage and outcome.",
    );
    for (outcome, slot) in [
        ("ok", &metrics.agent_applied),
        ("stale", &metrics.agent_stale),
        ("retryable", &metrics.agent_retryable),
        ("failed", &metrics.agent_failed),
        ("deferred", &metrics.agent_deferred),
    ] {
        e.sample(
            "squelchd_triage_verdicts_total",
            &[("stage", "agent"), ("outcome", outcome)],
            metrics.get(slot),
        );
    }
    for (outcome, slot) in [
        ("ok", &metrics.stage1_ok),
        ("fallback", &metrics.stage1_fallback),
        ("stale_skipped", &metrics.stage1_stale_skipped),
    ] {
        e.sample(
            "squelchd_triage_verdicts_total",
            &[("stage", "stage1"), ("outcome", outcome)],
            metrics.get(slot),
        );
    }
    for (outcome, slot) in [
        ("ok", &metrics.revisit_ok),
        ("fallback", &metrics.revisit_fallback),
    ] {
        e.sample(
            "squelchd_triage_verdicts_total",
            &[("stage", "revisit"), ("outcome", outcome)],
            metrics.get(slot),
        );
    }
    for (outcome, slot) in [
        ("ok", &metrics.stage2_ok),
        ("refused", &metrics.stage2_refused),
        ("failed", &metrics.stage2_failed),
        ("retryable", &metrics.stage2_retryable),
        ("stale_skipped", &metrics.stage2_stale_skipped),
    ] {
        e.sample(
            "squelchd_triage_verdicts_total",
            &[("stage", "stage2"), ("outcome", outcome)],
            metrics.get(slot),
        );
    }

    e.family(
        "squelchd_triage_cheap_total",
        MetricKind::Counter,
        "Background jobs the sender falloff sent to the cheaper model, by outcome: kept, \
         surfaced (its answer was discarded and the usual model decided) or failed.",
    );
    for (outcome, label) in [
        (CheapOutcome::Kept, "kept"),
        (CheapOutcome::Surfaced, "surfaced"),
        (CheapOutcome::Failed, "failed"),
    ] {
        e.sample(
            "squelchd_triage_cheap_total",
            &[("outcome", label)],
            metrics.get(&metrics.cheap_triage[outcome as usize]),
        );
    }

    // ALL TWELVE SERIES, zeros included, and for the usual reason plus one of
    // its own: most of these combinations are rare by design (a healthy daemon
    // records almost nothing but `sent` and `would_send`), and an absent series
    // and a zero one are the same picture on a graph and opposite facts in a
    // query — `rate()` over a series that only appears once it moves has no
    // baseline to rise from. `notify.sealed_enabled` and `notify.fast_enabled`
    // are also knobs, so a whole lane can legitimately sit at zero for a
    // release and must still graph.
    e.family(
        "squelchd_notify_decisions_total",
        MetricKind::Counter,
        "Notification decisions by lane and decision. `expired` is the one that used to be \
         silent: an eligible, notify-worthy message the pass reached past \
         notify.rescue_window_secs, which is a notification the user wanted and did not get.",
    );
    for lane in NotifyLane::ALL {
        for decision in NotifyDecision::ALL {
            e.sample(
                "squelchd_notify_decisions_total",
                &[("lane", lane.as_str()), ("decision", decision.as_str())],
                metrics.get(&metrics.notify_decisions[lane as usize][decision as usize]),
            );
        }
    }

    // Rendered right after the decisions family it belongs to: the count of
    // `fast/sent` and the latency of those same sends are one story, and a
    // dashboard that puts them side by side is reading the exposition in order.
    render_notify_fast(&mut e, &metrics.notify_fast);

    e.scalar(
        "squelchd_llm_config_failures_total",
        MetricKind::Counter,
        "Config-level LLM failures (4xx shared by every row: bad key, disallowed model, \
         spent gateway budget) in triage and notify. Rows stay queued; alert on any rate. \
         The translate pass counts its own in squelchd_translate_config_failures_total.",
        metrics.get(&metrics.llm_config_failures),
    );
    e.scalar(
        "squelchd_translate_config_failures_total",
        MetricKind::Counter,
        "Config-level failures of the translate pass (its model rejected, its key or budget \
         refused), counted once per row per run of releases. Translations stay queued; \
         triage is not affected.",
        metrics.get(&metrics.translate_config_failures),
    );

    // 0 until an LLM call has ever answered, for the same reason the sync
    // stamp is: `time() - metric` must fire on a daemon whose LLM path has
    // never worked, not evaluate to nothing.
    e.scalar(
        "squelchd_llm_last_success_timestamp_seconds",
        MetricKind::Gauge,
        "Unix timestamp of the last LLM call any pass got a verdict from; 0 if none ever has.",
        metrics.llm_last_ok_unix.load(Ordering::Relaxed) as f64,
    );

    // 0 on a healthy daemon forever, which is the point: the series exists from
    // the first scrape so `increase(...)` reads correctly the one time it moves.
    e.scalar(
        "squelchd_embedder_gate_timeouts_total",
        MetricKind::Counter,
        "First backfills that gave up waiting for the embedder to settle and ran without it; \
         each one leaves a mailbox for the vector pass to embed in batches. Alert on any.",
        metrics.get(&metrics.embedder_gate_timeouts),
    );
    // Always emitted, 0 included: a daemon whose embedder never built and one
    // whose session is currently unloaded are the same shape here, and both are
    // "not holding 250 MB right now", which is what the series is for. Absent
    // would instead read as a scraper problem.
    e.scalar(
        "squelchd_embedder_loaded",
        MetricKind::Gauge,
        "1 while the embedding session is resident in memory, 0 while unloaded or never built.",
        metrics.get(&metrics.embedder_loaded),
    );

    // Always emitted, 0 included: "this daemon has no pusher" must read as a
    // 0 a dashboard can alert on, never as absence.
    e.scalar(
        "squelchd_apns_pusher_enabled",
        MetricKind::Gauge,
        "1 when the APNs pusher task was started (a relay is configured), else 0.",
        metrics.get(&metrics.apns_pusher_enabled),
    );
    // All four outcomes from the first scrape, so `rate(...)` on one that just
    // started moving reads correctly from its first sample.
    e.family(
        "squelchd_apns_push_results_total",
        MetricKind::Counter,
        "Per-device-token APNs results from the pusher, by outcome.",
    );
    for outcome in ApnsPushOutcome::ALL {
        e.sample(
            "squelchd_apns_push_results_total",
            &[("outcome", outcome.label())],
            metrics.get(&metrics.apns_push_results[outcome as usize]),
        );
    }

    // ALL 20 series are emitted, including carriers this daemon has no
    // credentials for: an absent series is indistinguishable from a scraper
    // problem, and a flat 0 is what makes `rate(...)` on a carrier that just
    // started failing read correctly from its first sample.
    e.family(
        "squelchd_carrier_poll_total",
        MetricKind::Counter,
        "Carrier tracking-API polls by carrier and outcome.",
    );
    for carrier in PollCarrier::ALL {
        for outcome in CarrierPollOutcome::ALL {
            e.sample(
                "squelchd_carrier_poll_total",
                &[("carrier", carrier.label()), ("outcome", outcome.label())],
                metrics.get(&metrics.carrier_poll[carrier as usize][outcome as usize]),
            );
        }
    }

    e.scalar(
        "squelchd_shipments_advanced_by_poll_total",
        MetricKind::Counter,
        "Shipments whose status a carrier poll moved (as opposed to confirmed).",
        metrics.get(&metrics.shipments_advanced_by_poll),
    );

    // 0 until a carrier has ever answered, for the same reason the sync stamp
    // is: `time() - metric` must fire on a poller that has never worked, not
    // evaluate to nothing.
    e.scalar(
        "squelchd_shipment_poll_last_success_timestamp_seconds",
        MetricKind::Gauge,
        "Unix timestamp of the last carrier poll that returned a track; 0 if none ever has.",
        metrics
            .carrier_poll_last_success_unix
            .load(Ordering::Relaxed) as f64,
    );

    render_http(&mut e, &metrics.http);

    // The db-derived families are OPTIONAL on purpose: see the caller. A scrape
    // that carries the atomics and omits these is a degraded scrape; a 500 is
    // no scrape at all.
    if let Some(db) = db {
        e.family("squelchd_triage_jobs", MetricKind::Gauge,
            "Durable triage/access jobs by state; queued includes delayed retries, leased includes expired leases awaiting reclamation. Excludes notification jobs.");
        for (state, count) in ["queued", "leased"].into_iter().zip(db.triage_jobs) {
            e.sample("squelchd_triage_jobs", &[("state", state)], count as f64);
        }
        let budget = &db.triage_budget;
        e.family(
            "squelchd_triage_daily_runs",
            MetricKind::Gauge,
            "Investigation runs spent this UTC day. Background and access runs also count toward the total.",
        );
        e.sample(
            "squelchd_triage_daily_runs",
            &[("scope", "total")],
            budget.total_used as f64,
        );
        e.sample(
            "squelchd_triage_daily_runs",
            &[("scope", "background")],
            budget.background_used as f64,
        );
        e.sample(
            "squelchd_triage_daily_runs",
            &[("scope", "access")],
            budget.access_used as f64,
        );
        e.family("squelchd_triage_daily_run_cap", MetricKind::Gauge,
            "The cap squelchd_triage_daily_runs is held to today: the configured cap plus any one-day grant from `squelchd triage grant`.");
        e.sample(
            "squelchd_triage_daily_run_cap",
            &[("scope", "total")],
            budget.total_cap as f64,
        );
        e.sample(
            "squelchd_triage_daily_run_cap",
            &[("scope", "background")],
            budget.background_cap as f64,
        );
        e.sample(
            "squelchd_triage_daily_run_cap",
            &[("scope", "access")],
            budget.access_cap as f64,
        );
        e.family("squelchd_triage_jobs_held", MetricKind::Gauge,
            "Jobs parked until the next UTC day by a daily cap. scope=arrival is newly arrived mail going untriaged; scope=background is backlog draining at the background cap; scope=access is access checks (the owner's sent mail, spam, archive rows a caller asked to read) waiting on a daily cap, an archive check's own sub-cap included; scope=revisit is autonomous revisits, which also answer to [revisit].daily_cap.");
        e.sample(
            "squelchd_triage_jobs_held",
            &[("scope", "arrival")],
            budget.held_arrival as f64,
        );
        e.sample(
            "squelchd_triage_jobs_held",
            &[("scope", "background")],
            budget.held_background as f64,
        );
        e.sample(
            "squelchd_triage_jobs_held",
            &[("scope", "access")],
            budget.held_access as f64,
        );
        e.sample(
            "squelchd_triage_jobs_held",
            &[("scope", "revisit")],
            budget.held_revisit as f64,
        );
        e.scalar(
            "squelchd_retriage_messages_total",
            MetricKind::Gauge,
            "Messages in the rolling 24-hour manual re-triage window, matching /client/retriage.",
            db.retriage.total as f64,
        );
        e.scalar("squelchd_retriage_messages_done", MetricKind::Gauge,
            "Terminal messages in the manual re-triage window; includes completed and failed jobs, not just successful verdicts.", db.retriage.done as f64);

        e.family(
            "squelchd_store_messages",
            MetricKind::Gauge,
            "Non-sealed triaged messages by tier.",
        );
        for (tier, count) in &db.stats.tier_counts {
            e.sample("squelchd_store_messages", &[("tier", tier)], *count as f64);
        }
        e.scalar(
            "squelchd_store_messages_sealed",
            MetricKind::Gauge,
            "Sealed messages (metadata only; never counted per tier).",
            db.stats.sealed as f64,
        );

        e.family(
            "squelchd_llm_calls_total",
            MetricKind::Counter,
            "LLM calls by ledger category, from the persisted usage ledger.",
        );
        for u in &db.llm {
            e.sample(
                "squelchd_llm_calls_total",
                &[("category", &u.category)],
                u.calls as f64,
            );
        }
        e.family(
            "squelchd_llm_tokens_total",
            MetricKind::Counter,
            "LLM tokens by ledger category and direction, from the persisted usage ledger.",
        );
        for u in &db.llm {
            e.sample(
                "squelchd_llm_tokens_total",
                &[("category", &u.category), ("direction", "input")],
                u.input_tokens as f64,
            );
            e.sample(
                "squelchd_llm_tokens_total",
                &[("category", &u.category), ("direction", "output")],
                u.output_tokens as f64,
            );
            // `input` above is the uncached remainder only; the cache split gets
            // its own directions so the exported totals cover the whole prompt.
            e.sample(
                "squelchd_llm_tokens_total",
                &[("category", &u.category), ("direction", "cache_write")],
                u.cache_creation_tokens as f64,
            );
            e.sample(
                "squelchd_llm_tokens_total",
                &[("category", &u.category), ("direction", "cache_read")],
                u.cache_read_tokens as f64,
            );
        }
        e.scalar(
            "squelchd_llm_cost_usd_total",
            MetricKind::Counter,
            "Estimated LLM spend in USD: ledger tokens at the configured per-MTok prices.",
            db.llm_cost_usd,
        );

        // UNLABELLED, which is what keeps it inside this module's rule: a
        // per-device series would put a device name in a label, and a scrape is
        // unauthenticated. One integer says how many clients this mailbox has
        // without saying anything about any of them.
        e.scalar(
            "squelchd_devices_paired",
            MetricKind::Gauge,
            "Client devices currently holding an unrevoked device token; console sessions excluded.",
            db.devices_paired as f64,
        );

        // LABELLED, unlike the gauge above, and still inside this module's
        // rule, because neither label can carry anything about a device or a
        // person: `platform` is a closed enum and `version` is dotted digits
        // by construction (`store::ClientTag::parse`), the same string for
        // everyone on that release. The store hands over at most
        // `CLIENT_VERSIONS_CAP` pairs, which is the cardinality bound.
        //
        // A family with NO samples until a client that names itself connects.
        // There is no honest zero to stand in: 0 here would read as "last seen
        // in 1970" on a dashboard that subtracts it from now.
        e.family(
            "squelchd_client_last_seen_timestamp_seconds",
            MetricKind::Gauge,
            "Unix time an app of this platform and version last made an authenticated request, per the X-Passband-Client header. Clients that do not send the header are not counted.",
        );
        for client in &db.clients {
            e.sample(
                "squelchd_client_last_seen_timestamp_seconds",
                &[
                    ("platform", client.platform.as_str()),
                    ("version", &client.version),
                ],
                client.seen_at.timestamp() as f64,
            );
        }

        // WHEN A PERSON LAST DID SOMETHING, by the app they did it in. The
        // gauge above moves whenever an open app polls; this one moves only on
        // a successful write on the client door. No samples until a named
        // client has made one, for the reason given above.
        e.family(
            "squelchd_client_last_action_timestamp_seconds",
            MetricKind::Gauge,
            "Unix time an app of this platform last made a successful write on the client door (opening a message, done, a draft, a send, a rule), per the X-Passband-Client header. Push registration and pairing are not counted.",
        );
        for acted in &db.client_actions {
            e.sample(
                "squelchd_client_last_action_timestamp_seconds",
                &[("platform", acted.platform.as_str())],
                acted.acted_at.timestamp() as f64,
            );
        }

        e.family(
            "squelchd_db_size_bytes",
            MetricKind::Gauge,
            "On-disk size of the sqlite database and its write-ahead log.",
        );
        e.sample(
            "squelchd_db_size_bytes",
            &[("file", "db")],
            db.db_bytes as f64,
        );
        e.sample(
            "squelchd_db_size_bytes",
            &[("file", "wal")],
            db.wal_bytes as f64,
        );
    }

    e.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_values_escape_the_three_special_characters() {
        let mut e = Exposition::new();
        e.family("x_total", MetricKind::Counter, "help");
        e.sample("x_total", &[("k", "a\\b\"c\nd")], 1.0);
        assert!(e.finish().contains(r#"x_total{k="a\\b\"c\nd"} 1"#));
    }

    #[test]
    fn help_escapes_backslash_and_newline_but_not_quotes() {
        let mut e = Exposition::new();
        e.family("x_total", MetricKind::Counter, "a\\b\nc \"quoted\"");
        assert!(
            e.finish()
                .starts_with("# HELP x_total a\\\\b\\nc \"quoted\"\n")
        );
    }

    #[test]
    fn exposition_writes_help_type_samples_and_a_trailing_newline() {
        let mut e = Exposition::new();
        e.scalar("x_gauge", MetricKind::Gauge, "a gauge", 3.0);
        assert_eq!(
            e.finish(),
            "# HELP x_gauge a gauge\n# TYPE x_gauge gauge\nx_gauge 3\n"
        );
    }

    #[test]
    fn values_print_whole_numbers_without_a_decimal_point() {
        assert_eq!(fmt_value(0.0), "0");
        assert_eq!(fmt_value(42.0), "42");
        assert_eq!(fmt_value(1.5), "1.5");
        assert_eq!(fmt_value(f64::INFINITY), "+Inf");
        assert_eq!(fmt_value(f64::NAN), "NaN");
    }

    #[test]
    fn sync_ok_stamps_freshness_and_clears_the_failure_streak() {
        let m = SyncMetrics::new();
        m.record_sync_error();
        m.record_sync_error();
        assert_eq!(m.sync_consecutive_failures.load(Ordering::Relaxed), 2);
        assert_eq!(m.sync_last_success_unix.load(Ordering::Relaxed), 0);

        m.record_sync_ok();
        assert_eq!(m.sync_consecutive_failures.load(Ordering::Relaxed), 0);
        assert_eq!(m.sync_runs_ok.load(Ordering::Relaxed), 1);
        assert_eq!(m.sync_runs_err.load(Ordering::Relaxed), 2);
        assert!(m.sync_last_success_unix.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn verdict_and_gmail_counters_land_on_their_own_labels() {
        let m = SyncMetrics::new();
        m.record_gmail_error(GmailErrorKind::Quota);
        m.record_gmail_error(GmailErrorKind::Quota);
        m.record_gmail_error(GmailErrorKind::Auth);
        m.record_stage1(Stage1Verdict::Fallback);
        m.record_stage2(Stage2Verdict::Retryable);

        let text = render(&m, None);
        assert!(text.contains("squelchd_gmail_api_errors_total{kind=\"quota\"} 2\n"));
        assert!(text.contains("squelchd_gmail_api_errors_total{kind=\"auth\"} 1\n"));
        assert!(text.contains("squelchd_gmail_api_errors_total{kind=\"network\"} 0\n"));
        assert!(
            text.contains(
                "squelchd_triage_verdicts_total{stage=\"stage1\",outcome=\"fallback\"} 1\n"
            )
        );
        assert!(text.contains(
            "squelchd_triage_verdicts_total{stage=\"stage2\",outcome=\"retryable\"} 1\n"
        ));
    }

    /// THE DROP THAT USED TO BE SILENT gets a sample line. Both axes are
    /// closed, so all twelve series are exported at zero and a dashboard reads
    /// correctly through a release where a knob holds one lane quiet.
    #[test]
    fn notify_decisions_export_every_lane_and_decision_pair() {
        // A FRESH REGISTRY EXPORTS ALL TWELVE, AT ZERO. An absent series and a
        // zero one are the same picture on a graph and opposite facts in a
        // query: `rate()` over a series that only appears once it moves has no
        // baseline to rise from, and an alert on it cannot fire for a daemon
        // that has been quiet.
        let fresh = render(&SyncMetrics::new(), None);
        for lane in NotifyLane::ALL {
            for decision in NotifyDecision::ALL {
                let line = format!(
                    "squelchd_notify_decisions_total{{lane=\"{}\",decision=\"{}\"}} 0\n",
                    lane.as_str(),
                    decision.as_str()
                );
                assert!(fresh.contains(&line), "missing at zero: {line}");
            }
        }

        // ONE record, one sample line, exactly.
        let m = SyncMetrics::new();
        m.record_notify(NotifyLane::Deliberate, NotifyDecision::Expired);
        assert!(
            render(&m, None).contains(
                "squelchd_notify_decisions_total{lane=\"deliberate\",decision=\"expired\"} 1\n"
            ),
            "the expired series is the point of the family"
        );

        m.record_notify(NotifyLane::Deliberate, NotifyDecision::Expired);
        m.record_notify(NotifyLane::Fast, NotifyDecision::DeclinedByModel);

        let text = render(&m, None);
        assert!(
            text.contains(
                "squelchd_notify_decisions_total{lane=\"deliberate\",decision=\"expired\"} 2\n"
            ),
            "the expired series is the point of the family"
        );
        assert!(text.contains(
            "squelchd_notify_decisions_total{lane=\"fast\",decision=\"declined_by_model\"} 1\n"
        ));
        // A lane nobody has wired up yet still exports its whole decision row.
        assert!(
            text.contains("squelchd_notify_decisions_total{lane=\"fast\",decision=\"sent\"} 0\n")
        );
        assert!(text.contains(
            "squelchd_notify_decisions_total{lane=\"deliberate\",decision=\"suppressed\"} 0\n"
        ));
        // Fourteen series, in ONE contiguous family block: the `# TYPE` line
        // appears once and nothing else is interleaved between the samples.
        let body = text
            .split("# TYPE squelchd_notify_decisions_total counter\n")
            .nth(1)
            .expect("the family is declared exactly once");
        let block: Vec<&str> = body
            .lines()
            .take_while(|l| l.starts_with("squelchd_notify_decisions_total{"))
            .collect();
        assert_eq!(block.len(), 14, "2 lanes x 7 decisions, always: {block:?}");
        assert_eq!(
            text.matches("# TYPE squelchd_notify_decisions_total")
                .count(),
            1
        );
    }

    /// THE SAME STRINGS GO ON DISK. `notify_decisions.lane`/`.decision` store
    /// these labels verbatim (docs/NOTIFY.md §11.4), so a variant whose written
    /// form does not read back is not a cosmetic bug: it is a ledger row the
    /// eval query silently drops. Round-tripping every variant is what makes
    /// the metric label and the stored value one vocabulary rather than two.
    #[test]
    fn the_notify_labels_round_trip_because_they_are_also_the_stored_vocabulary() {
        for lane in NotifyLane::ALL {
            assert_eq!(NotifyLane::parse(lane.as_str()), Some(lane));
        }
        for decision in NotifyDecision::ALL {
            assert_eq!(NotifyDecision::parse(decision.as_str()), Some(decision));
        }
        // An unknown string is None, never a default: a ledger row written by a
        // newer daemon must read as unrecognized rather than as some other
        // lane's decision.
        assert_eq!(NotifyLane::parse("slow"), None);
        assert_eq!(NotifyDecision::parse("declined"), None);
    }

    /// THE NUMBER THE WHOLE REDESIGN IS JUDGED ON, and it is present at zero
    /// from the first scrape: `histogram_quantile` over an absent family
    /// evaluates to nothing, so a daemon that has not buzzed yet would be
    /// indistinguishable from a broken scrape on exactly the panel somebody
    /// built to watch this land.
    #[test]
    fn the_fast_lane_histogram_is_present_at_zero_and_cumulates() {
        let m = SyncMetrics::new();
        let text = render(&m, None);
        assert!(text.contains("# TYPE squelchd_notify_fast_seconds histogram\n"));
        for le in ["0.5", "1", "2", "4", "8", "16", "32", "60", "+Inf"] {
            let want = format!("squelchd_notify_fast_seconds_bucket{{le=\"{le}\"}} 0\n");
            assert!(text.contains(&want), "missing {want:?} in\n{text}");
        }
        assert!(text.contains("squelchd_notify_fast_seconds_sum 0\n"));
        assert!(text.contains("squelchd_notify_fast_seconds_count 0\n"));

        // 0.4s = a sealed ping or a suppression, 3s = a model call, 90s = past
        // every bound and therefore visible only in +Inf.
        m.observe_notify_fast(0.4);
        m.observe_notify_fast(3.0);
        m.observe_notify_fast(90.0);
        let text = render(&m, None);
        for (le, n) in [
            ("0.5", 1),
            ("1", 1),
            ("2", 1),
            ("4", 2),
            ("8", 2),
            ("60", 2),
            ("+Inf", 3),
        ] {
            let want = format!("squelchd_notify_fast_seconds_bucket{{le=\"{le}\"}} {n}\n");
            assert!(text.contains(&want), "missing {want:?} in\n{text}");
        }
        assert!(text.contains("squelchd_notify_fast_seconds_sum 93.4\n"));
        assert!(text.contains("squelchd_notify_fast_seconds_count 3\n"));

        // A clock that moved backwards records as 0 rather than poisoning the
        // sum for the life of the process.
        m.observe_notify_fast(-5.0);
        m.observe_notify_fast(f64::NAN);
        let text = render(&m, None);
        assert!(text.contains("squelchd_notify_fast_seconds_sum 93.4\n"));
        assert!(text.contains("squelchd_notify_fast_seconds_count 5\n"));
        assert!(text.contains("squelchd_notify_fast_seconds_bucket{le=\"0.5\"} 3\n"));
    }

    /// The LLM-health pair: the
    /// config-failure counter moves on every pass that broke on a shared 4xx,
    /// and the freshness stamp moves ONLY on a real verdict — a fallback or a
    /// refusal proves the gateway spoke, not that triage works.
    #[test]
    fn agent_worker_outcomes_reach_existing_triage_dashboard_family() {
        let metrics = SyncMetrics::new();
        metrics.record_agent(AgentVerdict::Applied);
        metrics.record_agent(AgentVerdict::Stale);
        metrics.record_agent(AgentVerdict::Retryable);
        let text = render(&metrics, None);
        for outcome in ["ok", "stale", "retryable"] {
            assert!(
                text.contains(&format!(
                    "squelchd_triage_verdicts_total{{stage=\"agent\",outcome=\"{outcome}\"}} 1\n"
                )),
                "{text}"
            );
        }
        assert!(!text.contains("squelchd_llm_last_ok_unixtime 0\n"));
    }

    /// The pusher gauge flips and each outcome counts on its own series; the
    /// four series are the whole label space.
    #[test]
    fn apns_pusher_gauge_and_per_outcome_counts() {
        let m = SyncMetrics::new();
        m.set_apns_pusher_enabled(true);
        m.record_apns_push(ApnsPushOutcome::Delivered);
        m.record_apns_push(ApnsPushOutcome::Rejected);
        m.record_apns_push(ApnsPushOutcome::Rejected);
        let text = render(&m, None);
        assert!(text.contains("squelchd_apns_pusher_enabled 1\n"));
        for (outcome, n) in [
            ("delivered", 1),
            ("dead", 0),
            ("rejected", 2),
            ("failed", 0),
        ] {
            assert!(
                text.contains(&format!(
                    "squelchd_apns_push_results_total{{outcome=\"{outcome}\"}} {n}\n"
                )),
                "{outcome}"
            );
        }
        assert_eq!(text.matches("squelchd_apns_push_results_total{").count(), 4);
    }

    #[test]
    fn llm_config_failures_count_and_the_freshness_stamp_moves_only_on_a_verdict() {
        let m = SyncMetrics::new();
        m.record_llm_config_failure();
        m.record_llm_config_failure();
        m.record_stage1(Stage1Verdict::Fallback);
        m.record_stage2(Stage2Verdict::Refused);
        assert_eq!(
            m.llm_last_ok_unix.load(Ordering::Relaxed),
            0,
            "a fallback or refusal is not a working LLM path"
        );

        let text = render(&m, None);
        assert!(text.contains("squelchd_llm_config_failures_total 2\n"));
        assert!(text.contains("squelchd_llm_last_success_timestamp_seconds 0\n"));

        m.record_stage2(Stage2Verdict::Ok);
        assert!(m.llm_last_ok_unix.load(Ordering::Relaxed) > 0);
        m.record_stage1(Stage1Verdict::Ok);
        m.record_revisit(RevisitVerdict::Ok);
        assert!(m.llm_last_ok_unix.load(Ordering::Relaxed) > 0);
    }

    /// The carrier axis is closed: every carrier/outcome pair is exported, a
    /// slug that is not a carrier maps to no label at all, and the freshness
    /// stamp moves only for an answered poll.
    #[test]
    fn carrier_poll_counters_export_every_pair_and_stamp_only_on_success() {
        let m = SyncMetrics::new();
        assert_eq!(PollCarrier::from_slug("amazon"), None);
        assert_eq!(PollCarrier::from_slug("UPS"), None);
        assert_eq!(PollCarrier::from_slug("dhl"), Some(PollCarrier::Dhl));

        m.record_carrier_poll(PollCarrier::Dhl, CarrierPollOutcome::RateLimited);
        m.record_carrier_poll(PollCarrier::Dhl, CarrierPollOutcome::RateLimited);
        m.record_carrier_poll(PollCarrier::Ups, CarrierPollOutcome::NotFound);
        assert_eq!(
            m.carrier_poll_last_success_unix.load(Ordering::Relaxed),
            0,
            "a failed poll is not a success"
        );

        m.record_carrier_poll(PollCarrier::Ups, CarrierPollOutcome::Ok);
        m.record_shipment_advanced();

        let text = render(&m, None);
        assert!(
            text.contains(
                "squelchd_carrier_poll_total{carrier=\"dhl\",outcome=\"rate_limited\"} 2\n"
            )
        );
        assert!(
            text.contains("squelchd_carrier_poll_total{carrier=\"ups\",outcome=\"not_found\"} 1\n")
        );
        assert!(text.contains("squelchd_carrier_poll_total{carrier=\"ups\",outcome=\"ok\"} 1\n"));
        // A carrier nobody configured still exports its whole outcome row.
        assert!(
            text.contains("squelchd_carrier_poll_total{carrier=\"fedex\",outcome=\"auth\"} 0\n")
        );
        assert!(
            text.contains(
                "squelchd_carrier_poll_total{carrier=\"usps\",outcome=\"transient\"} 0\n"
            )
        );
        assert!(text.contains("squelchd_shipments_advanced_by_poll_total 1\n"));
        assert!(m.carrier_poll_last_success_unix.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn render_without_a_store_snapshot_omits_only_the_db_families() {
        let m = SyncMetrics::new();
        let text = render(&m, None);
        assert!(text.contains(&format!(
            "squelchd_build_info{{version=\"{}\"}} 1\n",
            env!("CARGO_PKG_VERSION")
        )));
        // Never-synced reads as 0, so `time() - metric` fires rather than going
        // silent.
        assert!(text.contains("squelchd_sync_last_success_timestamp_seconds 0\n"));
        // Present at 0 for the same reason: a counter that only appears the
        // first time it moves reads as a scraper problem, not as an event.
        assert!(text.contains("squelchd_embedder_gate_timeouts_total 0\n"));
        // The gauge too: "not holding a session" must render as 0, never as
        // absence, or an unloaded fleet reads as a scraper problem.
        assert!(text.contains("squelchd_embedder_loaded 0\n"));
        assert!(text.contains("squelchd_apns_pusher_enabled 0\n"));
        assert!(text.contains("squelchd_apns_push_results_total{outcome=\"rejected\"} 0\n"));
        assert!(!text.contains("squelchd_db_size_bytes"));
        assert!(!text.contains("squelchd_store_messages"));
        assert!(!text.contains("squelchd_triage_jobs"));
        assert!(!text.contains("squelchd_retriage_messages"));
        assert!(text.contains("squelchd_catchup_messages_total 0\n"));
        assert!(text.contains("squelchd_archive_walked_to_timestamp_seconds 0\n"));
        assert!(text.contains("squelchd_archive_complete 0\n"));
        assert!(text.contains("squelchd_archive_covered_to_timestamp_seconds 0\n"));
        assert!(text.contains("squelchd_archive_skipped_messages_total 0\n"));
        for hold in ArchiveHold::ALL {
            assert!(text.contains(&format!(
                "squelchd_archive_held{{reason=\"{}\"}} 0\n",
                hold.label()
            )));
        }
        assert!(!text.contains("squelchd_devices_paired"));
        assert!(!text.contains("squelchd_client_last_seen_timestamp_seconds"));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn render_with_a_store_snapshot_carries_ledger_categories_verbatim() {
        let m = SyncMetrics::new();
        let stats = StoreStats {
            tier_counts: [("signal".to_string(), 7i64), ("noise".to_string(), 3)]
                .into_iter()
                .collect(),
            total: 10,
            sealed: 2,
            spam: 0,
            spam_synced_at: None,
            last_history_id: None,
            bands: Default::default(),
            last_surfaced_at: None,
        };
        let db = StoreSnapshot {
            stats,
            llm: usage_from_ledger(vec![(
                "extract_banking".to_string(),
                vec![
                    Stage2UsageDay {
                        day: "2026-08-10".to_string(),
                        calls: 2,
                        input_tokens: 100,
                        output_tokens: 10,
                        cache_creation_tokens: 30,
                        cache_read_tokens: 400,
                    },
                    Stage2UsageDay {
                        day: "2026-08-09".to_string(),
                        calls: 1,
                        input_tokens: 50,
                        output_tokens: 5,
                        cache_creation_tokens: 10,
                        cache_read_tokens: 200,
                    },
                ],
            )]),
            llm_cost_usd: 0.25,
            db_bytes: 4096,
            wal_bytes: 0,
            devices_paired: 2,
            clients: vec![
                crate::store::ClientSeen {
                    platform: crate::store::ClientPlatform::Macos,
                    version: "0.0.12".to_string(),
                    seen_at: chrono::DateTime::from_timestamp(1_790_000_000, 0).unwrap(),
                },
                crate::store::ClientSeen {
                    platform: crate::store::ClientPlatform::Ios,
                    version: "0.0.6".to_string(),
                    seen_at: chrono::DateTime::from_timestamp(1_789_000_000, 0).unwrap(),
                },
            ],
            client_actions: vec![crate::store::ClientActed {
                platform: crate::store::ClientPlatform::Ios,
                acted_at: chrono::DateTime::from_timestamp(1_788_000_000, 0).unwrap(),
            }],
            triage_jobs: [9, 2],
            triage_budget: crate::triage::agent_config::DailyBudgetStatus {
                total_used: 1000,
                total_cap: 1500,
                background_used: 200,
                background_cap: 200,
                access_used: 30,
                access_cap: 500,
                held_arrival: 4,
                held_background: 642,
                held_access: 9,
                held_revisit: 12,
            },
            retriage: crate::types::RetriageProgress {
                total: 7,
                done: 3,
                started_at: None,
                budget_parked: 0,
                budget_resumes_at: None,
                blocked: None,
            },
        };
        let text = render(&m, Some(&db));
        assert!(text.contains("squelchd_store_messages{tier=\"signal\"} 7\n"));
        assert!(text.contains("squelchd_store_messages_sealed 2\n"));
        assert!(text.contains("squelchd_triage_jobs{state=\"queued\"} 9\n"));
        assert!(text.contains("squelchd_triage_jobs{state=\"leased\"} 2\n"));
        assert!(text.contains("squelchd_triage_daily_runs{scope=\"total\"} 1000\n"));
        assert!(text.contains("squelchd_triage_daily_run_cap{scope=\"total\"} 1500\n"));
        assert!(text.contains("squelchd_triage_daily_runs{scope=\"background\"} 200\n"));
        assert!(text.contains("squelchd_triage_daily_run_cap{scope=\"background\"} 200\n"));
        assert!(text.contains("squelchd_triage_jobs_held{scope=\"arrival\"} 4\n"));
        assert!(text.contains("squelchd_triage_jobs_held{scope=\"background\"} 642\n"));
        assert!(text.contains("squelchd_triage_daily_runs{scope=\"access\"} 30\n"));
        assert!(text.contains("squelchd_triage_daily_run_cap{scope=\"access\"} 500\n"));
        assert!(text.contains("squelchd_triage_jobs_held{scope=\"access\"} 9\n"));
        assert!(text.contains("squelchd_triage_jobs_held{scope=\"revisit\"} 12\n"));
        assert!(text.contains("squelchd_retriage_messages_total 7\n"));
        assert!(text.contains("squelchd_retriage_messages_done 3\n"));
        assert!(text.contains("squelchd_llm_calls_total{category=\"extract_banking\"} 3\n"));
        assert!(text.contains(
            "squelchd_llm_tokens_total{category=\"extract_banking\",direction=\"input\"} 150\n"
        ));
        assert!(text.contains(
            "squelchd_llm_tokens_total{category=\"extract_banking\",direction=\"cache_write\"} 40\n"
        ));
        assert!(text.contains(
            "squelchd_llm_tokens_total{category=\"extract_banking\",direction=\"cache_read\"} 600\n"
        ));
        assert!(text.contains("squelchd_llm_cost_usd_total 0.25\n"));
        assert!(text.contains("squelchd_db_size_bytes{file=\"wal\"} 0\n"));
        // The device gauge is a bare scalar: no name, no id, nothing that says
        // WHICH devices, because a scrape needs no bearer.
        assert!(text.contains("# TYPE squelchd_devices_paired gauge\n"));
        assert!(text.contains("squelchd_devices_paired 2\n"));
        assert!(!text.contains("squelchd_devices_paired{"));
        // One series per (platform, version), and the value is the stamp
        // itself, not an age: the dashboard does the subtraction.
        assert_eq!(
            text.matches("# TYPE squelchd_client_last_seen_timestamp_seconds gauge\n")
                .count(),
            1,
            "one family header however many samples follow it"
        );
        assert!(text.contains(
            "squelchd_client_last_seen_timestamp_seconds{platform=\"macos\",version=\"0.0.12\"} 1790000000\n"
        ));
        assert!(text.contains(
            "squelchd_client_last_seen_timestamp_seconds{platform=\"ios\",version=\"0.0.6\"} 1789000000\n"
        ));
        // By platform only: which build acted is not a question worth a series.
        assert!(text.contains(
            "squelchd_client_last_action_timestamp_seconds{platform=\"ios\"} 1788000000\n"
        ));
        assert!(!text.contains("squelchd_client_last_action_timestamp_seconds{platform=\"macos\""));
    }

    #[test]
    fn cost_prices_stage2_apart_from_every_other_category() {
        let config = Config::default();
        let usage = vec![
            LlmCategoryUsage {
                category: "stage2".to_string(),
                calls: 1,
                input_tokens: 1_000_000,
                output_tokens: 0,
                cache_creation_tokens: 0,
                cache_read_tokens: 0,
            },
            LlmCategoryUsage {
                category: "extract_banking".to_string(),
                calls: 1,
                input_tokens: 1_000_000,
                output_tokens: 0,
                cache_creation_tokens: 0,
                cache_read_tokens: 0,
            },
        ];
        let expected = config.stage2.price_in_per_mtok + config.stage1.price_in_per_mtok;
        assert!((estimate_cost_usd(&usage, &config) - expected).abs() < f64::EPSILON);
    }

    /// THE THIRD ARM. `notify` runs a different model from everything else in
    /// the ledger and is priced off `notify.price_*`, not Stage-1's. Without
    /// this arm the category falls through to the stage-1 rates every extractor
    /// shares and the lane bills at ~25x what it cost, which would make the one
    /// pass cheap enough to run on every message read as the expensive one.
    #[test]
    fn cost_prices_the_notify_category_off_its_own_model() {
        let config = Config::default();
        let one_mtok_in = |category: &str| {
            vec![LlmCategoryUsage {
                category: category.to_string(),
                calls: 1,
                input_tokens: 1_000_000,
                output_tokens: 1_000_000,
                cache_creation_tokens: 0,
                cache_read_tokens: 0,
            }]
        };
        let expected = config.notify.price_in_per_mtok + config.notify.price_out_per_mtok;
        assert!(
            (estimate_cost_usd(&one_mtok_in(NOTIFY_USAGE_CATEGORY), &config) - expected).abs()
                < 1e-9
        );
        // Every category that runs the notify model is priced the same way:
        // the rule suggester and the agent-access check both ride it.
        for category in [
            RULE_SUGGEST_USAGE_CATEGORY,
            FYE_HEADLINE_USAGE_CATEGORY,
            crate::triage::access::USAGE_CATEGORY,
            crate::gcal::place::USAGE_CATEGORY,
            crate::gcal::remind::USAGE_CATEGORY,
        ] {
            assert!(
                (estimate_cost_usd(&one_mtok_in(category), &config) - expected).abs() < 1e-9,
                "{category} is priced as the notify model"
            );
        }
        // And it is genuinely a different number from the arm it would have
        // fallen through to, so this test cannot pass by coincidence.
        assert!(
            estimate_cost_usd(&one_mtok_in(NOTIFY_USAGE_CATEGORY), &config)
                < estimate_cost_usd(&one_mtok_in("stage1"), &config),
            "the small model must cost less than Stage-1's"
        );
        // A neighbouring category still costs at stage-1 rates: the arm is
        // exact-match on the category, not a prefix.
        let neighbour = estimate_cost_usd(&one_mtok_in("notify_something_else"), &config);
        assert!((neighbour - estimate_cost_usd(&one_mtok_in("stage1"), &config)).abs() < 1e-9);
    }

    /// The translate pass (docs/TRANSLATION.md) runs Claude Sonnet 5 and is
    /// priced at its rates, $2 and $10 per MTok by default, not at the
    /// Stage-1 arm it would otherwise fall through to.
    #[test]
    fn cost_prices_the_translate_category_at_sonnet_5_rates() {
        let config = Config::default();
        let usage = vec![LlmCategoryUsage {
            category: crate::translate::USAGE_CATEGORY.to_string(),
            calls: 1,
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            cache_creation_tokens: 0,
            cache_read_tokens: 0,
        }];
        assert!((estimate_cost_usd(&usage, &config) - 12.0).abs() < 1e-9);
        let mut stage1 = usage.clone();
        stage1[0].category = "stage1".into();
        assert!(
            (estimate_cost_usd(&stage1, &config) - 12.0).abs() > 1e-6,
            "the Stage-1 arm is a different price, so this cannot pass by coincidence"
        );
    }

    /// THE FOURTH ARM. `smart_clear` runs its own model and is priced off
    /// `smart_clear.price_*`: not the notify model's rates and not Stage-1's,
    /// which is where it would land by falling through.
    #[test]
    fn cost_prices_the_smart_clear_category_off_its_own_model() {
        let mut config = Config::default();
        // A pair unlike every other arm's, so no coincidence can pass this.
        config.smart_clear.price_in_per_mtok = 0.03;
        config.smart_clear.price_out_per_mtok = 0.07;
        let one_mtok = |category: &str| {
            vec![LlmCategoryUsage {
                category: category.to_string(),
                calls: 1,
                input_tokens: 1_000_000,
                output_tokens: 1_000_000,
                cache_creation_tokens: 0,
                cache_read_tokens: 0,
            }]
        };
        let cost = estimate_cost_usd(&one_mtok(SMART_CLEAR_USAGE_CATEGORY), &config);
        assert!((cost - 0.10).abs() < 1e-9, "{cost}");
        assert!(!runs_notify_model(SMART_CLEAR_USAGE_CATEGORY));
        assert!(
            (cost - estimate_cost_usd(&one_mtok("stage1"), &config)).abs() > 1e-6
                && (cost - estimate_cost_usd(&one_mtok(NOTIFY_USAGE_CATEGORY), &config)).abs()
                    > 1e-6
        );
        // The defaults are the configured model's list prices.
        let defaults = Config::default().smart_clear;
        assert_eq!(defaults.model, "claude-sonnet-5");
        assert_eq!(defaults.effort.as_deref(), Some("low"));
        assert_eq!(
            (defaults.price_in_per_mtok, defaults.price_out_per_mtok),
            (2.0, 10.0)
        );
    }

    #[test]
    fn cost_prices_cache_tokens_off_the_input_price() {
        let config = Config::default();
        let cached = vec![LlmCategoryUsage {
            category: "stage2".to_string(),
            calls: 1,
            input_tokens: 0,
            output_tokens: 0,
            cache_creation_tokens: 1_000_000,
            cache_read_tokens: 1_000_000,
        }];
        let expected = config.stage2.price_in_per_mtok
            * (crate::config::CACHE_WRITE_INPUT_MULT + crate::config::CACHE_READ_INPUT_MULT);
        assert!((estimate_cost_usd(&cached, &config) - expected).abs() < 1e-9);

        // A cached-read prompt must cost LESS than the same tokens uncached —
        // the whole point of recording the split.
        let raw = vec![LlmCategoryUsage {
            category: "stage2".to_string(),
            calls: 1,
            input_tokens: 1_000_000,
            output_tokens: 0,
            cache_creation_tokens: 0,
            cache_read_tokens: 0,
        }];
        let read_only = vec![LlmCategoryUsage {
            category: "stage2".to_string(),
            calls: 1,
            input_tokens: 0,
            output_tokens: 0,
            cache_creation_tokens: 0,
            cache_read_tokens: 1_000_000,
        }];
        assert!(estimate_cost_usd(&read_only, &config) < estimate_cost_usd(&raw, &config));
    }

    #[test]
    fn wal_path_is_the_db_path_plus_the_suffix_and_missing_files_are_zero() {
        let dir = std::env::temp_dir().join(format!("squelch-metrics-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("squelch.db");
        std::fs::write(&db, b"0123456789").unwrap();
        // No wal alongside it: checkpointed away is the normal steady state.
        assert_eq!(db_file_sizes(&db), (10, 0));

        std::fs::write(dir.join("squelch.db-wal"), b"01234").unwrap();
        assert_eq!(db_file_sizes(&db), (10, 5));
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod gmail_auth_state_tests {
    use super::*;

    /// The state answers "is it broken NOW and since when", which is the only
    /// question the person with the empty mailbox has. The counter beside it
    /// answers "how often, ever", which is nobody's question.
    #[test]
    fn the_first_failure_stamps_and_later_ones_do_not_move_it() {
        let m = SyncMetrics::new();
        assert_eq!(m.gmail_auth_failed_since(), None, "starts connected");

        m.record_gmail_error(GmailErrorKind::Auth);
        let first = m.gmail_auth_failed_since().expect("stamped");

        // Every retry after the first is the SAME outage. If later failures
        // re-stamped, the value would drift forward to "when it last retried"
        // and a client would render "disconnected 4 seconds ago" forever.
        m.record_gmail_error(GmailErrorKind::Auth);
        m.record_gmail_error(GmailErrorKind::Auth);
        assert_eq!(
            m.gmail_auth_failed_since(),
            Some(first),
            "since when, not last"
        );

        // The count still counts.
        assert_eq!(m.gmail_auth.load(Ordering::Relaxed), 3);
    }

    /// A credential that works clears it. Without this the banner latches on and
    /// sends somebody who has already reconnected round the loop again.
    #[test]
    fn a_working_credential_reconnects_the_mailbox() {
        let m = SyncMetrics::new();
        m.record_gmail_error(GmailErrorKind::Auth);
        assert!(m.gmail_auth_failed_since().is_some());

        m.note_credential_ok();
        assert_eq!(m.gmail_auth_failed_since(), None);

        // And a later outage stamps afresh rather than staying cleared.
        m.record_gmail_error(GmailErrorKind::Auth);
        assert!(m.gmail_auth_failed_since().is_some());
    }

    /// Only the credential kind sets it. A quota or transport error is not
    /// something re-consenting fixes, and telling somebody to reconnect over a
    /// 429 would send them through Google for nothing.
    #[test]
    fn only_a_credential_failure_disconnects_the_mailbox() {
        let m = SyncMetrics::new();
        for kind in [
            GmailErrorKind::Quota,
            GmailErrorKind::Http,
            GmailErrorKind::Network,
        ] {
            m.record_gmail_error(kind);
        }
        assert_eq!(m.gmail_auth_failed_since(), None);
    }
}

#[cfg(test)]
mod sync_health_tests {
    use super::*;

    /// THE STREAK ENDS ON A SUCCESSFUL POLL. It used to end only in
    /// `record_sync_ok`, which runs on shutdown, so a daemon that failed once
    /// and then polled happily forever still reported a failure streak.
    #[test]
    fn a_successful_poll_ends_the_outage() {
        let m = SyncMetrics::new();
        assert!(!m.poll_ok(), "nothing has polled yet");
        assert_eq!(m.sync_last_success(), None);

        m.record_gmail_error_reason(GmailErrorKind::Quota, "RATE_LIMIT_EXCEEDED");
        m.record_sync_error();
        m.record_sync_error();
        m.note_sync_retry_at(4_000_000_000);
        assert!(!m.poll_ok());
        assert_eq!(m.sync_consecutive_failures(), 2);
        let error = m.sync_last_error().expect("recorded");
        assert_eq!(error.kind, GmailErrorKind::Quota);
        assert_eq!(error.reason, "RATE_LIMIT_EXCEEDED");
        assert_eq!(m.sync_next_retry_at(), Some(4_000_000_000));

        m.note_poll_ok();
        assert!(m.poll_ok());
        assert_eq!(m.sync_consecutive_failures(), 0, "the streak is over");
        assert_eq!(m.sync_last_error(), None);
        assert_eq!(m.sync_next_retry_at(), None);
        assert!(m.sync_last_success().is_some());

        // And the next failure makes the poll unhealthy again.
        m.record_sync_error();
        assert!(!m.poll_ok());
        assert_eq!(m.sync_consecutive_failures(), 1);
    }

    /// NO POLL YET IS NOT AN OUTAGE. A fresh daemon (first-run backfill, or a
    /// restart before its first poll) has not polled and has not failed, and
    /// must not read as failing; one failed lifecycle does, until a poll lands.
    #[test]
    fn sync_is_failing_only_after_a_lifecycle_failed() {
        let m = SyncMetrics::new();
        assert!(!m.poll_ok());
        assert!(!m.sync_failing(), "not polled yet is not failing");
        m.record_sync_error();
        assert!(m.sync_failing());
        m.note_poll_ok();
        assert!(!m.sync_failing());
    }

    /// The scheduled retry goes away once the retry is under way.
    #[test]
    fn a_lifecycle_start_clears_the_scheduled_retry() {
        let m = SyncMetrics::new();
        m.record_gmail_error_reason(GmailErrorKind::Quota, "RATE_LIMIT_EXCEEDED");
        m.record_sync_error();
        m.note_sync_retry_at(4_000_000_000);
        m.note_lifecycle_start();
        assert_eq!(m.sync_next_retry_at(), None);
        assert!(m.sync_failing(), "still failing until a poll succeeds");
        assert!(m.sync_last_error().is_some());
    }

    /// A failure with no Gmail reason of its own still names a closed constant.
    #[test]
    fn a_reasonless_failure_records_a_known_constant() {
        let m = SyncMetrics::new();
        m.record_gmail_error(GmailErrorKind::Network);
        assert_eq!(m.sync_last_error().unwrap().reason, "no_response");
        m.record_gmail_error(GmailErrorKind::Auth);
        let error = m.sync_last_error().unwrap();
        assert_eq!(
            (error.kind, error.reason),
            (GmailErrorKind::Auth, "credential_rejected")
        );
    }

    /// The cooldown only moves later, and reads as absent once it has passed.
    #[test]
    fn the_triage_cooldown_reads_only_while_in_force() {
        let m = SyncMetrics::new();
        assert_eq!(m.triage_cooldown_until(), None);
        let later = Utc::now().timestamp() + 600;
        m.note_triage_cooldown(later);
        m.note_triage_cooldown(later - 300);
        assert_eq!(m.triage_cooldown_until(), Some(later));

        let past = SyncMetrics::new();
        past.note_triage_cooldown(Utc::now().timestamp() - 1);
        assert_eq!(past.triage_cooldown_until(), None);
    }
}

#[cfg(test)]
mod catchup_progress_tests {
    use super::*;

    /// The archive pair renders what the walk last reported, and the catch-up
    /// pair does not move for it.
    #[test]
    fn archive_exposition_tracks_the_cursor_and_completion() {
        let m = SyncMetrics::new();
        assert_eq!(m.archive_walk(), None);
        let at = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        m.note_archive_walk(at, false);
        assert_eq!(m.archive_walk(), Some((1_700_000_000, false)));
        let text = render(&m, None);
        assert!(text.contains("squelchd_archive_walked_to_timestamp_seconds 1700000000\n"));
        assert!(text.contains("squelchd_archive_complete 0\n"));
        assert!(text.contains("squelchd_catchup_messages_total 0\n"));
        m.note_archive_walk(at, true);
        assert!(render(&m, None).contains("squelchd_archive_complete 1\n"));

        // The forward edge, the skips and the one reason the walk is held.
        m.note_archive_covered_to(at + chrono::Duration::days(1));
        m.count_archive_skipped();
        m.count_archive_skipped();
        m.note_archive_hold(Some(ArchiveHold::Disk));
        assert_eq!(m.archive_hold(), Some(ArchiveHold::Disk));
        let text = render(&m, None);
        assert!(text.contains("squelchd_archive_covered_to_timestamp_seconds 1700086400\n"));
        assert!(text.contains("squelchd_archive_skipped_messages_total 2\n"));
        assert!(text.contains("squelchd_archive_held{reason=\"disk\"} 1\n"));
        for hold in ArchiveHold::ALL {
            if hold != ArchiveHold::Disk {
                assert!(text.contains(&format!(
                    "squelchd_archive_held{{reason=\"{}\"}} 0\n",
                    hold.label()
                )));
            }
        }
        m.note_archive_hold(Some(ArchiveHold::DbSize));
        assert_eq!(m.archive_hold(), Some(ArchiveHold::DbSize));
        let text = render(&m, None);
        assert!(text.contains("squelchd_archive_held{reason=\"db_size\"} 1\n"));
        assert!(text.contains("squelchd_archive_held{reason=\"disk\"} 0\n"));
        m.note_archive_hold(None);
        assert_eq!(m.archive_hold(), None);
        assert!(render(&m, None).contains("squelchd_archive_held{reason=\"disk\"} 0\n"));
    }

    #[test]
    fn catchup_exposition_tracks_sent_extension_and_clears_when_idle() {
        let m = SyncMetrics::new();
        m.catchup_begin(2);
        m.catchup_step();
        assert!(render(&m, None).contains("squelchd_catchup_messages_done 1\n"));
        assert!(render(&m, None).contains("squelchd_catchup_messages_total 2\n"));
        m.catchup_begin_extend(3);
        assert!(render(&m, None).contains("squelchd_catchup_messages_total 3\n"));
        m.catchup_end();
        let text = render(&m, None);
        assert!(text.contains("squelchd_catchup_messages_done 0\n"));
        assert!(text.contains("squelchd_catchup_messages_total 0\n"));
    }

    /// A catch-up has a denominator while it runs and none when it does not.
    /// Absence is what lets every other caller treat the progress step as a
    /// no-op on the ordinary incremental path.
    #[test]
    fn progress_exists_only_while_a_catch_up_is_running() {
        let m = SyncMetrics::new();
        assert_eq!(m.catchup_progress(), None, "no catch-up, no denominator");

        m.catchup_begin(4500);
        assert_eq!(m.catchup_progress(), Some((0, 4500)));
        assert_eq!(m.catchup_step(), 1);
        assert_eq!(m.catchup_step(), 2);
        assert_eq!(m.catchup_progress(), Some((2, 4500)));

        m.catchup_end();
        assert_eq!(m.catchup_progress(), None, "and none once it is over");
    }

    /// The SENT phase widens the same run rather than starting a second one: to
    /// anybody watching this is one wait, and a bar that reached the end and
    /// restarted at zero would read as a loop rather than as two phases.
    #[test]
    fn the_sent_phase_widens_the_run_instead_of_restarting_it() {
        let m = SyncMetrics::new();
        m.catchup_begin(100);
        for _ in 0..100 {
            m.catchup_step();
        }
        assert_eq!(m.catchup_progress(), Some((100, 100)));

        m.catchup_begin_extend(140);
        assert_eq!(
            m.catchup_progress(),
            Some((100, 140)),
            "done is carried, only the denominator moves"
        );
    }

    /// A catch-up that dies halfway leaves nothing behind. The guard around it
    /// clears on the error path too, because a denominator still standing would
    /// report a run that is not happening — a worse lie than the silence this
    /// whole pair replaced.
    #[test]
    fn an_abandoned_catch_up_leaves_no_ghost_denominator() {
        let m = SyncMetrics::new();
        m.catchup_begin(4500);
        m.catchup_step();
        m.catchup_end();
        assert_eq!(m.catchup_progress(), None);
        // And the next one starts clean rather than resuming the ghost.
        m.catchup_begin(12);
        assert_eq!(m.catchup_progress(), Some((0, 12)));
    }
}

#[cfg(test)]
mod http_metrics_tests {
    use super::*;

    // --- the HTTP histogram ---

    fn http_lines(m: &SyncMetrics) -> Vec<String> {
        render(m, None)
            .lines()
            .filter(|l| l.starts_with("squelchd_http_"))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn http_histogram_renders_cumulative_buckets_sum_and_count() {
        let m = SyncMetrics::new();
        m.http()
            .observe("/client/stats", "GET", 200, RouteClass::Local, 0.003);
        m.http()
            .observe("/client/stats", "GET", 200, RouteClass::Local, 0.7);
        m.http()
            .observe("/client/stats", "GET", 200, RouteClass::Local, 30.0);
        let text = render(&m, None);
        assert!(text.contains("# TYPE squelchd_http_request_duration_seconds histogram\n"));
        let labels = r#"route="/client/stats",method="GET",status="2xx",class="local""#;
        // Each observation lands in one bucket and the exposition cumulates.
        for (le, n) in [("0.005", 1), ("0.5", 1), ("1", 2), ("10", 2), ("+Inf", 3)] {
            let want = format!(
                "squelchd_http_request_duration_seconds_bucket{{{labels},le=\"{le}\"}} {n}\n"
            );
            assert!(text.contains(&want), "missing {want:?} in\n{text}");
        }
        assert!(text.contains(&format!(
            "squelchd_http_request_duration_seconds_sum{{{labels}}} 30.703\n"
        )));
        assert!(text.contains(&format!(
            "squelchd_http_request_duration_seconds_count{{{labels}}} 3\n"
        )));
        // The +Inf bucket equals the count, as the format requires.
        assert!(text.contains("squelchd_http_metrics_series_dropped_total 0\n"));
    }

    #[test]
    fn http_histogram_is_present_but_empty_before_any_request() {
        let m = SyncMetrics::new();
        let lines = http_lines(&m);
        // The family lines are HELP/TYPE (not sampled here); the only sample is
        // the drop counter, at 0 rather than absent.
        assert_eq!(
            lines,
            vec!["squelchd_http_metrics_series_dropped_total 0".to_string()]
        );
    }

    #[test]
    fn http_labels_never_widen_past_the_closed_set() {
        let m = SyncMetrics::new();
        // A client-invented verb and codes outside every class still land in
        // fixed label values; the route is the caller's and is used verbatim.
        m.http()
            .observe("/client/rules", "BREW", 599, RouteClass::Local, 0.01);
        m.http()
            .observe("/client/rules", "get", 42, RouteClass::Local, 0.01);
        let lines = http_lines(&m);
        assert!(
            lines
                .iter()
                .any(|l| l.contains(r#"method="other",status="5xx""#))
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains(r#"method="other",status="other""#))
        );
        assert!(
            !lines
                .iter()
                .any(|l| l.contains("BREW") || l.contains("599"))
        );
        // NaN and negative durations are not a crash and not a negative sum.
        m.http()
            .observe("/client/rules", "GET", 200, RouteClass::Local, f64::NAN);
        m.http()
            .observe("/client/rules", "GET", 200, RouteClass::Local, -1.0);
        assert!(http_lines(&m).iter().any(|l| l
            == r#"squelchd_http_request_duration_seconds_sum{route="/client/rules",method="GET",status="2xx",class="local"} 0"#));
    }

    #[test]
    fn http_class_is_a_label_on_the_series_it_names() {
        let m = SyncMetrics::new();
        m.http()
            .observe("/client/rules", "GET", 200, RouteClass::Local, 0.002);
        m.http()
            .observe("/client/rules", "POST", 200, RouteClass::Llm, 3.0);
        let lines = http_lines(&m);
        assert!(lines.iter().any(|l| l
            == r#"squelchd_http_request_duration_seconds_count{route="/client/rules",method="GET",status="2xx",class="local"} 1"#));
        assert!(lines.iter().any(|l| l
            == r#"squelchd_http_request_duration_seconds_bucket{route="/client/rules",method="POST",status="2xx",class="llm",le="10"} 1"#));
    }

    #[test]
    fn http_series_cap_drops_new_keys_and_counts_the_drops() {
        let m = SyncMetrics::new();
        for i in 0..HTTP_SERIES_CAP {
            m.http()
                .observe(&format!("/r{i}"), "GET", 200, RouteClass::Local, 0.01);
        }
        // Existing series keep recording; new ones are refused and counted.
        m.http().observe("/r0", "GET", 200, RouteClass::Local, 0.01);
        m.http()
            .observe("/one-too-many", "GET", 200, RouteClass::Local, 0.01);
        m.http()
            .observe("/r0", "POST", 200, RouteClass::Local, 0.01);
        let lines = http_lines(&m);
        assert!(!lines.iter().any(|l| l.contains("one-too-many")));
        assert!(
            !lines
                .iter()
                .any(|l| l.contains(r#"route="/r0",method="POST""#))
        );
        assert!(lines.iter().any(|l| l
            == r#"squelchd_http_request_duration_seconds_count{route="/r0",method="GET",status="2xx",class="local"} 2"#));
        assert!(lines.contains(&"squelchd_http_metrics_series_dropped_total 2".to_string()));
        // Exactly cap series: (buckets + Inf + sum + count) samples each, plus
        // the drop counter. This is the arithmetic the scrape job's
        // sample_limit is sized from.
        let per_series = HTTP_BUCKETS.len() + 3;
        assert_eq!(lines.len(), HTTP_SERIES_CAP * per_series + 1);
    }
}
