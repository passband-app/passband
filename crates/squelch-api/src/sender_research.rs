//! `/client/person/research`: the contact card's "Who is this?"
//! (docs/SENDER-RESEARCH.md). GET reads what research has on one sender; POST
//! runs it now, once, unless a result already stands.
//!
//! HUMAN DOOR ONLY, like `/client/person`: what research says about a
//! stranger is UNTRUSTED model output for the owner to read, and the agent
//! door has no route to it (`squelch-mcp/tests/research_never_crosses.rs`).

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use squelch_core::config::ResearchConfig;
use squelch_core::store::{SqliteStore, Store};
use squelch_core::triage::research::{
    self, Begin, ResearchStatus, SenderResearchRow, ServedResult, Trigger,
};
use squelch_core::types::AccountId;

use crate::error::ApiError;
use crate::handlers::{no_store, store_call};
use crate::state::ApiState;

#[derive(Debug, Deserialize)]
pub struct ResearchQuery {
    addr: String,
}

/// The card's view. `status` is `none` before anything was asked, `capped`
/// when today's on-demand runs are spent, `paused` for up to an hour after
/// the endpoint refused a request, and otherwise the row's own. A row with
/// nothing left to show reads as `none`, so the button comes back: a run left
/// `running` by a restart once it is stale, a failure past its short retry
/// window, a result that no longer decodes. `capped` and `paused` answer a
/// POST only.
#[derive(Debug, Serialize)]
pub struct ResearchView {
    pub status: &'static str,
    /// Whether the button can do anything here: research is on, a model is
    /// configured, and its wire has the web search tool.
    pub available: bool,
    /// Whether a POST on this sender would run a NEW lookup now
    /// ([`research::can_run`]): nothing stored still stands, today's cap is
    /// not spent, and nothing is paused. The card offers to look again on
    /// this, so the cache policy stays here.
    pub can_run: bool,
    pub researched_at: Option<String>,
    /// As the owner may be shown it ([`research::serve`]).
    pub result: Option<ServedResult>,
}

fn bare(status: &'static str, available: bool) -> ResearchView {
    ResearchView {
        status,
        available,
        can_run: false,
        researched_at: None,
        result: None,
    }
}

pub(crate) fn view(
    row: Option<SenderResearchRow>,
    available: bool,
    can_run: bool,
    now: DateTime<Utc>,
    cache_days: i64,
) -> ResearchView {
    let lapsed = |row: &SenderResearchRow| match row.status {
        ResearchStatus::Running | ResearchStatus::Failed | ResearchStatus::Unavailable => {
            !row.blocks(Trigger::OnDemand, now, cache_days)
        }
        ResearchStatus::Done => row.result.is_none(),
        ResearchStatus::Queued => false,
    };
    let can_run = available && can_run;
    match row.filter(|row| !lapsed(row)) {
        None => ResearchView {
            can_run,
            ..bare("none", available)
        },
        Some(row) => ResearchView {
            status: row.status.as_str(),
            available,
            can_run,
            researched_at: row.researched_at.map(|at| at.to_rfc3339()),
            result: row
                .result
                .filter(|_| row.status == ResearchStatus::Done)
                .map(|result| research::serve(result, row.authenticated)),
        },
    }
}

/// The view of what is stored on `addr` now.
fn stored_view(
    store: &SqliteStore,
    cfg: &ResearchConfig,
    account: AccountId,
    addr: &str,
    available: bool,
) -> squelch_core::Result<ResearchView> {
    let now = Utc::now();
    let row = store.sender_research(account, addr)?;
    let can_run = research::can_run(store, cfg, account, addr, now)?;
    Ok(view(row, available, can_run, now, cfg.cache_days))
}

fn valid_addr(addr: &str) -> Result<String, ApiError> {
    let addr = addr.trim().to_lowercase();
    if addr.is_empty() || !addr.contains('@') || addr.len() > 320 {
        return Err(ApiError::bad_request("addr must be an email address"));
    }
    Ok(addr)
}

fn available(state: &ApiState) -> bool {
    state
        .sender_research
        .as_ref()
        .is_some_and(research::ResearchClient::available)
}

/// GET: a store read. Never runs research.
pub async fn get_research(
    State(state): State<ApiState>,
    Query(params): Query<ResearchQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let addr = valid_addr(&params.addr)?;
    let is_available = available(&state);
    let cfg = state.research_config.clone();
    let view = store_call(&state, move |store, account_id| {
        stored_view(store, &cfg, account_id, &addr, is_available)
    })
    .await?;
    Ok((no_store(), Json(view)))
}

/// POST: run research on this sender now, and answer with the result. A
/// result that stands (inside the cache window, or a run already in flight)
/// is answered as it is, at no cost.
pub async fn run_research(
    State(state): State<ApiState>,
    Query(params): Query<ResearchQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let addr = valid_addr(&params.addr)?;
    let is_available = available(&state);
    let cfg = state.research_config.clone();
    let Some(client) = state.sender_research.clone() else {
        let view = store_call(&state, move |store, account_id| {
            stored_view(store, &cfg, account_id, &addr, false)
        })
        .await?;
        return Ok((no_store(), Json(view)));
    };
    let cache_days = cfg.cache_days;
    let begin_addr = addr.clone();
    let begin_cfg = cfg.clone();
    let begin = store_call(&state, move |store, account_id| {
        research::begin_on_demand(store, &begin_cfg, account_id, &begin_addr, Utc::now())
    })
    .await?;
    let (subject, run) = match begin {
        Begin::Run { subject, run } => (subject, run),
        Begin::Standing(row) => {
            // It stands, so nothing new would run.
            let view = view(Some(row), is_available, false, Utc::now(), cache_days);
            return Ok((no_store(), Json(view)));
        }
        Begin::Capped => return Ok((no_store(), Json(bare("capped", is_available)))),
        Begin::Paused => return Ok((no_store(), Json(bare("paused", is_available)))),
        Begin::Refused => return Err(ApiError::bad_request("this address cannot be researched")),
    };
    // Spawned, so a card closed mid-call still records what was paid for
    // rather than leaving the row running until it goes stale.
    let finish_state = state.clone();
    let view = tokio::spawn(async move {
        let call = client.research(&subject).await;
        store_call(&finish_state, move |store, account_id| {
            research::finish(store, account_id, &addr, run, &call, Utc::now())?;
            stored_view(store, &cfg, account_id, &addr, is_available)
        })
        .await
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal error"))??;
    Ok((no_store(), Json(view)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use squelch_core::triage::research::ResearchResult;

    fn row(status: ResearchStatus, requested: chrono::DateTime<Utc>) -> SenderResearchRow {
        SenderResearchRow {
            sender_addr: "pat@lumen.example".into(),
            status,
            trigger: Trigger::Auto,
            result: None,
            failure: None,
            web_searches: 0,
            requested_at: requested,
            researched_at: (status != ResearchStatus::Running).then_some(requested),
            authenticated: true,
        }
    }

    fn found() -> ResearchResult {
        serde_json::from_value(serde_json::json!({
            "who": "Pat Doe leads partnerships at Lumen Labs.",
            "organization": {"name": null, "website": null, "what_it_does": null,
                             "size_hint": null},
            "checks": [{"claim": "Works at Lumen Labs", "status": "confirmed"}],
            "verdict": "verified",
            "sources": [],
        }))
        .unwrap()
    }

    /// A run a restart (or a store error) left `running` spins the card only
    /// until it is stale; then the button is back.
    #[test]
    fn a_stale_running_row_reads_as_nothing_so_the_button_returns() {
        let now = Utc::now();
        let fresh = row(ResearchStatus::Running, now - Duration::minutes(2));
        assert_eq!(view(Some(fresh), true, false, now, 90).status, "running");
        let stale = row(ResearchStatus::Running, now - Duration::hours(3));
        assert_eq!(view(Some(stale), true, false, now, 90).status, "none");
    }

    #[test]
    fn a_failure_reads_as_failed_only_inside_its_retry_window() {
        let now = Utc::now();
        let recent = row(ResearchStatus::Failed, now - Duration::minutes(5));
        assert_eq!(view(Some(recent), true, false, now, 90).status, "failed");
        let old = row(ResearchStatus::Failed, now - Duration::minutes(20));
        assert_eq!(view(Some(old), true, false, now, 90).status, "none");
        // A result is shown for as long as it is stored, offering another
        // look once one would run.
        let mut done = row(ResearchStatus::Done, now - Duration::days(200));
        done.result = Some(found());
        let shown = view(Some(done.clone()), true, true, now, 90);
        assert_eq!((shown.status, shown.can_run), ("done", true));
        assert!(shown.result.is_some());
        assert!(
            !view(Some(done.clone()), false, true, now, 90).can_run,
            "never without a model that can search"
        );
        // One that no longer decodes is nothing to show.
        done.result = None;
        let shown = view(Some(done), true, true, now, 90);
        assert_eq!((shown.status, shown.can_run), ("none", true));
    }

    /// The card gets a result only through `research::serve`.
    #[test]
    fn the_view_holds_a_match_to_the_senders_newest_mail() {
        let now = Utc::now();
        let mut done = row(ResearchStatus::Done, now);
        done.result = Some(found());
        let json = |row| serde_json::to_value(view(Some(row), true, false, now, 90)).unwrap();
        let matched = json(done.clone());
        assert_eq!(matched["result"]["verdict"], "verified");
        assert_eq!(matched["result"]["address"], "domain_match");
        assert_eq!(matched["result"]["checks"][0]["status"], "confirmed");
        done.authenticated = false;
        let spoofed = json(done);
        assert_eq!(spoofed["result"]["verdict"], "plausible");
        assert_eq!(spoofed["result"]["address"], "not_shown");
        assert_eq!(spoofed["result"]["checks"][0]["status"], "public");
    }
}
