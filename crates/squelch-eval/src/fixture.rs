//! A small mailbox on a temp-file store, staged through the store's own APIs
//! and real decision commits, with timestamps then rewound to a fixed past.
//!
//! t1: A (ingest t0, decided t0+10m), B (t0+1h, gold t0+2h), C (t0+3h,
//! gold t0+3h30m). t2: D (t0+4h, gold t0+5h) with one rule and the contact
//! dated after its run. t3: E, triaged twice, and t4: S, moved to spam
//! after triage (both ineligible). t5: F (t0+4h) triaged twice, then G
//! (t0+4h30m, gold t0+5h30m): G's thread holds a message whose earlier
//! decision is lost, so G is suspect.
use crate::run::{Candidate, FidelityFilter, Provider, RunOptions};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use squelch_core::store::agent_triage::{AgentCommitOutcome, AgentTriageStore};
use squelch_core::store::{ContactEntry, SqliteStore, Store};
use squelch_core::triage::decision::{
    AccessAssessment, AttentionAction, EmailKind, EvidenceRef, MessageDecision, MessageDestination,
    ThreadAttentionDecision,
};
use squelch_core::types::{Disposition, NewMessage};
use std::collections::BTreeMap;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub struct Fixture {
    pub dir: PathBuf,
    pub db: PathBuf,
    pub t0: DateTime<Utc>,
    pub ids: BTreeMap<&'static str, i64>,
    pub kept_rule: i64,
    pub dropped_rule: i64,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "squelch-eval-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn ts(at: DateTime<Utc>) -> String {
    at.to_rfc3339()
}

/// Gold text long enough for the leak check, unique per message.
pub fn gold(id: i64, tag: &str, fye: bool) -> MessageDecision {
    let evidence = vec![EvidenceRef {
        message_id: id,
        location: "body".into(),
    }];
    MessageDecision {
        kinds: vec![EmailKind::General],
        destinations: if fye {
            vec![]
        } else {
            vec![MessageDestination::Reading]
        },
        summary: format!("Gold summary for {tag}, which must never leak"),
        reason: format!("Gold reason for {tag}, written by the incumbent model"),
        external_access: AccessAssessment {
            restricted: false,
            reason: "No credentials".into(),
            evidence: evidence.clone(),
        },
        attention: ThreadAttentionDecision {
            show_in_fye: fye,
            summary: format!("attention after {tag}"),
            actions: vec![AttentionAction {
                id: None,
                description: format!("follow up on {tag}"),
                evidence: evidence.clone(),
                ..Default::default()
            }],
            relevant_message_ids: vec![id],
            evidence,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Stage one applied triage run through the real claim and commit, then
/// rewind its timestamps to `at` (the decision a millisecond earlier, as
/// production stamps it).
#[allow(clippy::too_many_arguments)]
pub fn commit_run(
    store: &SqliteStore,
    conn: &Connection,
    account: i64,
    id: i64,
    trigger: &str,
    at: DateTime<Utc>,
    tokens: u64,
    decision: &MessageDecision,
) {
    store
        .enqueue_agent_triage(account, id, trigger, false)
        .unwrap();
    let job = store
        .claim_agent_job(account, "investigation", Utc::now(), 60)
        .unwrap()
        .unwrap();
    assert_eq!(job.message_id, id);
    let mut context = store.load_agent_context(&job).unwrap();
    context.run_metadata = serde_json::json!({
        "model": "claude-opus-5-5", "prompt_version": "agent-triage-v5",
        "model_turns": 1, "tool_calls": 0,
        "usage": [{"input_tokens": tokens, "output_tokens": 400,
            "cache_read_input_tokens": 6000, "cache_creation_input_tokens": 0}],
    });
    assert_eq!(
        store
            .commit_agent_decision(&job, &context, decision, &[])
            .unwrap(),
        AgentCommitOutcome::Applied
    );
    conn.execute(
        "UPDATE agent_triage_runs SET completed_at=?1 WHERE id=(SELECT MAX(id) FROM agent_triage_runs WHERE message_id=?2)",
        params![ts(at), id],
    )
    .unwrap();
    conn.execute(
        "UPDATE agent_message_decisions SET decided_at=?1 WHERE message_id=?2",
        params![ts(at - Duration::milliseconds(1)), id],
    )
    .unwrap();
}

/// Thread t6: H gets a new action; I's gold carries it forward by the id
/// production assigned at H's commit (and adds one of its own). Thread t7:
/// J's gold cites H, which J's context does not hold. Returns the fixture
/// and the real id.
pub fn carry_forward() -> (Fixture, String) {
    let dir = temp_dir("carry");
    let db = dir.join("live.db");
    let t0: DateTime<Utc> = "2026-09-22T09:00:00Z".parse().unwrap();
    let store = SqliteStore::open(&db).unwrap();
    let account = store.ensure_account("owner@example.com").unwrap();
    let conn = Connection::open(&db).unwrap();
    let mut ids = BTreeMap::new();
    for (name, thread, created) in [
        ("H", "t6", t0),
        ("I", "t6", t0 + Duration::hours(1)),
        ("J", "t7", t0 + Duration::hours(3)),
    ] {
        let id = store
            .upsert_message(&NewMessage {
                account_id: account,
                gmail_msg_id: format!("gmail-{name}"),
                thread_id: thread.into(),
                from_addr: "landlord@h.example".into(),
                from_name: None,
                subject: format!("Lease {name}"),
                received_at: created,
                snippet: String::new(),
                body: format!("Message {name} about the lease."),
                body_html: None,
                is_sent: false,
                is_spam: false,
                to_addrs: None,
                cc_addrs: None,
                bcc_addrs: None,
                list_unsubscribe: None,
                list_unsub_one_click: false,
                auth_pass: None,
                sender_signals: None,
            })
            .unwrap();
        conn.execute(
            "INSERT INTO triage(account_id,message_id,created_at) VALUES(?1,?2,?3)",
            params![account, id, ts(created)],
        )
        .unwrap();
        ids.insert(name, id);
    }
    let first = gold(ids["H"], "H", true);
    commit_run(
        &store,
        &conn,
        account,
        ids["H"],
        "arrival",
        t0 + Duration::minutes(5),
        100,
        &first,
    );
    let committed: String = conn
        .query_row(
            "SELECT attention_json FROM agent_thread_attention WHERE thread_id='t6'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let committed: ThreadAttentionDecision = serde_json::from_str(&committed).unwrap();
    let real = committed.actions[0]
        .id
        .clone()
        .expect("commit assigns an id");
    let mut second = gold(ids["I"], "I", true);
    let mut carried = first.attention.actions[0].clone();
    carried.id = Some(real.clone());
    second.attention.actions.insert(0, carried);
    commit_run(
        &store,
        &conn,
        account,
        ids["I"],
        "arrival",
        t0 + Duration::hours(2),
        120,
        &second,
    );
    // J's gold cites a message its run could not have seen without a tool,
    // and its run used none: the reconstruction cannot be trusted.
    let mut third = gold(ids["J"], "J", true);
    third.attention.evidence[0].message_id = ids["H"];
    commit_run(
        &store,
        &conn,
        account,
        ids["J"],
        "arrival",
        t0 + Duration::hours(4),
        100,
        &third,
    );
    drop(conn);
    drop(store);
    (
        Fixture {
            dir,
            db,
            t0,
            ids,
            kept_rule: 0,
            dropped_rule: 0,
        },
        real,
    )
}

pub fn build() -> Fixture {
    let dir = temp_dir("fixture");
    let db = dir.join("live.db");
    let t0: DateTime<Utc> = "2026-09-21T10:00:00Z".parse().unwrap();
    let h = Duration::hours;
    let m = Duration::minutes;
    let store = SqliteStore::open(&db).unwrap();
    let account = store.ensure_account("owner@example.com").unwrap();
    let conn = Connection::open(&db).unwrap();
    let mut ids = BTreeMap::new();
    for (name, thread, from, created) in [
        ("A", "t1", "alice@a.example", t0),
        ("B", "t1", "alice@a.example", t0 + h(1)),
        ("C", "t1", "alice@a.example", t0 + h(3)),
        ("D", "t2", "d@d.example", t0 + h(4)),
        ("E", "t3", "e@e.example", t0 + h(4)),
        ("S", "t4", "s@s.example", t0 + h(4)),
        ("F", "t5", "f@f.example", t0 + h(4)),
        ("G", "t5", "f@f.example", t0 + h(4) + m(30)),
    ] {
        let id = store
            .upsert_message(&NewMessage {
                account_id: account,
                gmail_msg_id: format!("gmail-{name}"),
                thread_id: thread.into(),
                from_addr: from.into(),
                from_name: None,
                subject: format!("Subject {name}"),
                received_at: created - m(5),
                snippet: String::new(),
                body: format!("Message {name}. {}", "lorem ipsum dolor ".repeat(1100)),
                body_html: Some(format!("<p>html {name}</p>")),
                is_sent: false,
                is_spam: false,
                to_addrs: None,
                cc_addrs: None,
                bcc_addrs: None,
                list_unsubscribe: None,
                list_unsub_one_click: false,
                auth_pass: None,
                sender_signals: None,
            })
            .unwrap();
        conn.execute(
            "INSERT INTO triage(account_id,message_id,created_at) VALUES(?1,?2,?3)",
            params![account, id, ts(created)],
        )
        .unwrap();
        ids.insert(name, id);
    }
    let kept_rule = store
        .set_sender_rule(account, "*@d.example", "domain mail", Disposition::Surface)
        .unwrap();
    let dropped_rule = store
        .set_sender_rule(account, "d@d.example", "this sender", Disposition::Surface)
        .unwrap();
    conn.execute(
        "UPDATE sender_rules SET updated_at=?1 WHERE id=?2",
        params![ts(t0), kept_rule],
    )
    .unwrap();
    conn.execute(
        "UPDATE sender_rules SET updated_at=?1 WHERE id=?2",
        params![ts(t0 + h(6)), dropped_rule],
    )
    .unwrap();
    let contact = |addr: &str| ContactEntry {
        addr: addr.into(),
        display_name: None,
        sent_count: 1,
        last_sent_at: None,
    };
    store
        .merge_harvested_contacts(
            account,
            &[contact("alice@a.example"), contact("d@d.example")],
        )
        .unwrap();
    conn.execute(
        "UPDATE contacts SET first_seen=?1 WHERE addr='alice@a.example'",
        [ts(t0 - Duration::days(1))],
    )
    .unwrap();
    conn.execute(
        "UPDATE contacts SET first_seen=?1 WHERE addr='d@d.example'",
        [ts(t0 + h(6))],
    )
    .unwrap();
    // Gold runs in production order. Tokens sized so every case's prompt is
    // about 4 bytes per token (bodies are ~20k bytes, siblings ride along).
    let stage = |name: &str, trigger: &str, at: DateTime<Utc>, tokens: u64, fye: bool| {
        let id = ids[name];
        commit_run(
            &store,
            &conn,
            account,
            id,
            trigger,
            at,
            tokens,
            &gold(id, name, fye),
        );
    };
    stage("A", "arrival", t0 + m(10), 5_000, true);
    stage("B", "arrival", t0 + h(2), 10_000, true);
    stage("C", "arrival", t0 + h(3) + m(30), 15_000, true);
    stage("D", "arrival", t0 + h(5), 5_000, false);
    stage("E", "arrival", t0 + h(5), 5_000, false);
    stage("E", "manual:again", t0 + h(6), 5_000, false);
    stage("F", "arrival", t0 + h(4) + m(10), 5_000, false);
    stage("F", "manual:again", t0 + h(4) + m(20), 5_000, false);
    stage("G", "arrival", t0 + h(5) + m(30), 10_000, false);
    stage("S", "arrival", t0 + h(5), 5_000, false);
    // Moved to spam after it was triaged (spam at ingest only ever gets an
    // access job, never a triage run).
    conn.execute("UPDATE messages SET is_spam=1 WHERE id=?1", [ids["S"]])
        .unwrap();
    // User state as it stands now; each stamp lands after some case's T.
    conn.execute(
        "UPDATE triage SET status='done',resolved_at=?1 WHERE message_id=?2",
        params![ts(t0 + m(90)), ids["A"]],
    )
    .unwrap();
    conn.execute(
        "UPDATE triage SET status='open',surfaced_at=?1,opened_at=?2 WHERE message_id=?3",
        params![ts(t0 + h(3)), ts(t0 + m(150)), ids["B"]],
    )
    .unwrap();
    drop(conn);
    drop(store);
    Fixture {
        dir,
        db,
        t0,
        ids,
        kept_rule,
        dropped_rule,
    }
}

/// An empty mailbox on a temp file, for staging one as-of rule at a time.
/// Every case's T is [`Mailbox::t`]; write facts on either side of it.
pub struct Mailbox {
    pub fixture: Fixture,
    pub store: SqliteStore,
    pub conn: Connection,
    pub account: i64,
}

impl Mailbox {
    pub fn new(tag: &str) -> Self {
        let dir = temp_dir(tag);
        let db = dir.join("live.db");
        let store = SqliteStore::open(&db).unwrap();
        let account = store.ensure_account("owner@acme.example").unwrap();
        let conn = Connection::open(&db).unwrap();
        Self {
            fixture: Fixture {
                dir,
                db,
                t0: "2026-09-21T10:00:00Z".parse().unwrap(),
                ids: BTreeMap::new(),
                kept_rule: 0,
                dropped_rule: 0,
            },
            store,
            conn,
            account,
        }
    }

    pub fn t(&self) -> DateTime<Utc> {
        self.fixture.t0 + Duration::hours(1)
    }

    /// `hours` from T, as the store writes it.
    pub fn at(&self, hours: i64) -> String {
        ts(self.t() + Duration::hours(hours))
    }

    /// A message ingested `hours` from T, sent by the owner when `from` is
    /// their own address.
    pub fn message(&self, from: &str, thread: &str, hours: i64) -> i64 {
        let at = self.t() + Duration::hours(hours);
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
            .unwrap();
        let id = self
            .store
            .upsert_message(&NewMessage {
                account_id: self.account,
                gmail_msg_id: format!("gmail-{count}"),
                thread_id: thread.into(),
                from_addr: from.into(),
                from_name: None,
                subject: format!("Hello {count}"),
                received_at: at,
                snippet: String::new(),
                body: format!("Synthetic message {count} from {from}."),
                body_html: None,
                is_sent: from == "owner@acme.example",
                is_spam: false,
                to_addrs: None,
                cc_addrs: None,
                bcc_addrs: None,
                list_unsubscribe: None,
                list_unsub_one_click: false,
                auth_pass: None,
                sender_signals: None,
            })
            .unwrap();
        self.conn
            .execute(
                "INSERT INTO triage(account_id,message_id,created_at) VALUES(?1,?2,?3)",
                params![self.account, id, ts(at)],
            )
            .unwrap();
        id
    }

    /// A contact dated `hours` from T.
    pub fn contact(&self, addr: &str, hours: i64) {
        self.undated_contact(addr, &self.at(hours));
    }

    pub fn undated_contact(&self, addr: &str, first_seen: &str) {
        self.conn
            .execute(
                "INSERT INTO contacts(account_id,addr,sent_count,first_seen) VALUES(?1,?2,1,?3)",
                params![self.account, addr, first_seen],
            )
            .unwrap();
    }

    /// The owner's own event with `guest` on it, last changed `updated`.
    pub fn event(&self, guest: &str, response: &str, updated: Option<String>) {
        let id = format!("{guest}-{response}");
        self.conn
            .execute(
                "INSERT INTO calendar_events(account_id,calendar_id,event_id,status,starts_at,
                   start_sort,all_day,organizer_email,self_response,updated_at)
                 VALUES(?1,'c',?2,'confirmed','2026-09-30','2026-09-30',1,'host@x.example',?3,?4)",
                params![self.account, id, response, updated],
            )
            .unwrap();
        self.conn
            .execute(
                "INSERT INTO calendar_event_guests(account_id,calendar_id,event_id,position,email,response)
                 VALUES(?1,'c',?2,0,?3,'accepted')",
                params![self.account, id, guest],
            )
            .unwrap();
    }

    /// A stored decision that assessed `id` as outreach, `hours` from T.
    pub fn pitch(&self, id: i64, hours: i64, fye: bool) {
        let mut decision = gold(id, "pitch", fye);
        decision.outreach = Some(pitch("sales", "unsure"));
        self.conn
            .execute(
                "INSERT INTO agent_message_decisions(account_id,message_id,revision,decision_json,decided_at)
                 VALUES(?1,?2,1,?3,?4)",
                params![
                    self.account,
                    id,
                    serde_json::to_string(&decision).unwrap(),
                    self.at(hours)
                ],
            )
            .unwrap();
    }

    pub fn facts(&self, id: i64) -> crate::asof::ReplayedFacts {
        crate::asof::FirstContactReplay::open(&self.fixture.db)
            .unwrap()
            .facts(self.account, id, self.t())
            .unwrap()
    }
}

pub fn pitch(kind: &str, wanted: &str) -> squelch_core::triage::decision::OutreachAssessment {
    serde_json::from_value(json!({
        "kind": kind, "shape": "templated", "follow_up": false, "wanted": wanted,
        "reason": "A stranger offering something to the owner", "claimed_role": null,
        "claimed_organization": null,
    }))
    .unwrap()
}

#[derive(Clone)]
pub enum Reply {
    Valid,
    Invalid,
    Status(u16),
    ReadThread(String),
}

/// An OpenAI-wire provider on a loopback port. Each case (found by the
/// `message_id` in the user message) follows its own script, then answers
/// with a valid decision.
#[derive(Default)]
pub struct Mock {
    pub scripts: Mutex<HashMap<i64, VecDeque<Reply>>>,
    pub calls: AtomicUsize,
}

async fn provider(
    axum::extract::State(mock): axum::extract::State<Arc<Mock>>,
    axum::Json(request): axum::Json<Value>,
) -> (axum::http::StatusCode, axum::Json<Value>) {
    mock.calls.fetch_add(1, Ordering::SeqCst);
    let user = request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "user")
        .unwrap()["content"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = serde_json::from_str::<Value>(&user).unwrap()["context"]["message_id"]
        .as_i64()
        .unwrap();
    let reply = mock
        .scripts
        .lock()
        .unwrap()
        .get_mut(&id)
        .and_then(VecDeque::pop_front)
        .unwrap_or(Reply::Valid);
    let step = match reply {
        Reply::Status(code) => {
            return (
                axum::http::StatusCode::from_u16(code).unwrap(),
                axum::Json(json!({"error": {"type": "mock_error"}})),
            );
        }
        Reply::Valid => {
            json!({"step": "finish", "decision": gold(id, "candidate", true)})
        }
        Reply::Invalid => {
            let mut decision = gold(id, "candidate", true);
            decision.attention.relevant_message_ids = vec![999_999];
            json!({"step": "finish", "decision": decision})
        }
        Reply::ReadThread(thread) => json!({"step": "read_evidence",
            "requests": [{"tool": "read_thread", "thread_id": thread}]}),
    };
    (
        axum::http::StatusCode::OK,
        axum::Json(json!({
            "choices": [{"message": {"content": json!({"result": step}).to_string()}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 12, "completion_tokens": 8,
                "prompt_tokens_details": {"cached_tokens": 2}}
        })),
    )
}

/// Bind the mock on an ephemeral loopback port.
pub async fn serve(mock: Arc<Mock>) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let app = axum::Router::new()
        .route("/", axum::routing::post(provider))
        .with_state(mock);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, server)
}

/// A priced OpenAI-wire candidate named `mock` at `url`, consented.
pub fn run_options(dataset: &std::path::Path, url: &str) -> RunOptions {
    RunOptions {
        dataset: dataset.to_path_buf(),
        candidate_name: "mock".into(),
        candidate: Candidate {
            provider: Provider::Openai,
            model: "mock-model".into(),
            url: Some(url.to_owned()),
            api_key_env: None,
            effort: None,
            input: Some(1.0),
            output: Some(2.0),
            cache_read: None,
            cache_write_5m: None,
            cache_write_1h: None,
            batch: false,
        },
        reps: 1,
        concurrency: 2,
        sample: None,
        sample_total: None,
        sample_floor: crate::run::SAMPLE_FLOOR,
        fidelity: FidelityFilter::Reconstructed,
        contact: Default::default(),
        cases: Vec::new(),
        effort: None,
        yes: true,
        backoff: std::time::Duration::from_millis(1),
        max_usd: None,
    }
}

/// The Message Batches API on a loopback port, answering every request with
/// a valid decision as an Anthropic `submit_triage_step` tool call. Records
/// each batch's size.
#[derive(Default)]
pub struct BatchMock {
    pub batches: Mutex<Vec<Vec<Value>>>,
}

/// Bind the batch mock; returns the candidate's Messages URL.
pub async fn serve_batches(mock: Arc<BatchMock>) -> (String, tokio::task::JoinHandle<()>) {
    use axum::extract::{Path, State};
    use axum::routing::{get, post};
    async fn create(
        State(mock): State<Arc<BatchMock>>,
        axum::Json(body): axum::Json<Value>,
    ) -> axum::Json<Value> {
        let mut batches = mock.batches.lock().unwrap();
        batches.push(body["requests"].as_array().unwrap().clone());
        let id = format!("b{}", batches.len() - 1);
        axum::Json(json!({"id": id, "processing_status": "in_progress"}))
    }
    async fn status(
        Path(id): Path<String>,
        axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
        headers: axum::http::HeaderMap,
    ) -> axum::Json<Value> {
        let host = headers["host"].to_str().unwrap();
        axum::Json(json!({"id": id, "processing_status": "ended",
            "results_url": format!("http://{host}{}/results", uri.path())}))
    }
    async fn results(State(mock): State<Arc<BatchMock>>, Path(id): Path<String>) -> String {
        let index: usize = id.trim_start_matches('b').parse().unwrap();
        let requests = mock.batches.lock().unwrap()[index].clone();
        requests
            .iter()
            .map(|r| {
                let user = r["params"]["messages"][0]["content"].as_str().unwrap();
                let id = serde_json::from_str::<Value>(user).unwrap()["context"]["message_id"]
                    .as_i64()
                    .unwrap();
                let step = json!({"step": "finish", "decision": gold(id, "candidate", true)});
                json!({"custom_id": r["custom_id"], "result": {"type": "succeeded", "message": {
                    "type": "message", "role": "assistant", "model": r["params"]["model"],
                    "stop_reason": "tool_use",
                    "content": [{"type": "tool_use", "id": "tu", "name": "submit_triage_step",
                        "input": {"result": step}}],
                    "usage": {"input_tokens": 10, "output_tokens": 8, "cache_read_input_tokens": 2}}}})
                .to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/messages", listener.local_addr().unwrap());
    let app = axum::Router::new()
        .route("/v1/messages/batches", post(create))
        .route("/v1/messages/batches/{id}", get(status))
        .route("/v1/messages/batches/{id}/results", get(results))
        .with_state(mock);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, server)
}
