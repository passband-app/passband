//! GET /client/usage — the spend report.
//!
//! THE CONTRACT UNDER TEST is that the endpoint ENUMERATES the usage ledger
//! rather than naming the categories it knows. A literal map of known
//! categories silently drops whatever an extractor added later accrues. So the
//! load-bearing case here is a category this file invents: if that reports, an
//! extractor added next year reports too, with no edit to the endpoint.

mod common;

use axum::http::StatusCode;
use common::{Harness, authed, body_json, harness};
use serde_json::Value;
use squelch_api::{ApiState, router};
use squelch_core::store::{Store, UsageTokens};
use tower::ServiceExt;

/// Stage-1 per-MTok prices used throughout, distinct from the Stage-2 pair so a
/// category costed with the wrong one is visible in the assertion.
const S1_IN: f64 = 0.8;
const S1_OUT: f64 = 4.0;
const S2_IN: f64 = 3.0;
const S2_OUT: f64 = 15.0;
/// The NOTIFY fast lane's prices, a third distinct pair for the same reason:
/// the lane is the one ledger category that runs neither stage's model, so a
/// cost costed off either stage's numbers has to be visible in the assertion.
const N_IN: f64 = 0.1;
const N_OUT: f64 = 0.5;

/// Smart clear's prices: a fourth pair unlike any of the other three, so a
/// category costed off the wrong arm cannot land on the right number.
const SD_IN: f64 = 0.03;
const SD_OUT: f64 = 0.07;

/// A harness whose state carries known models and prices for both stages, for
/// the notify lane and for smart clear.
fn priced_harness(seed: impl FnOnce(&squelch_core::store::SqliteStore, i64)) -> Harness {
    let (state, store, acct) = common::state_with(seed);
    let state: ApiState = state
        .with_stage2_model("sonnet-test", Some("anthropic".into()))
        .with_stage2_prices(S2_IN, S2_OUT)
        .with_stage1_config("haiku-test", S1_IN, S1_OUT, 500)
        .with_notify_config("notify-test", N_IN, N_OUT)
        .with_smart_clear_config("smart-clear-test", SD_IN, SD_OUT);
    Harness {
        app: router(state),
        store,
        acct,
    }
}

async fn get_usage(app: axum::Router) -> Value {
    let resp = app.oneshot(authed("GET", "/client/usage")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    body_json(resp).await
}

/// THE REGRESSION. `extract_banking` is a real extractor category; `extract_fictional`
/// is invented here and exists nowhere in the codebase — which is the point.
#[tokio::test]
async fn categories_include_ledger_writers_the_endpoint_never_heard_of() {
    let app = priced_harness(|store, acct| {
        store
            .stage1_bump_usage(
                acct,
                "2026-07-09",
                UsageTokens {
                    input: 1_000,
                    output: 100,
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .stage2_bump_usage(
                acct,
                "2026-07-09",
                UsageTokens {
                    input: 2_000,
                    output: 200,
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .extract_bump_usage(
                acct,
                "2026-07-09",
                "extract_banking",
                UsageTokens {
                    input: 4_000,
                    output: 400,
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .extract_bump_usage(
                acct,
                "2026-07-09",
                "extract_fictional",
                UsageTokens {
                    input: 8_000,
                    output: 800,
                    ..Default::default()
                },
            )
            .unwrap();
    })
    .app;

    let body = get_usage(app).await;
    let categories = body["categories"].as_object().expect("categories object");

    let mut names: Vec<&str> = categories.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec!["extract_banking", "extract_fictional", "stage1", "stage2"],
        "every ledger category reports, including one the endpoint cannot know about"
    );

    assert_eq!(categories["extract_fictional"]["totals"]["calls"], 1);
    assert_eq!(
        categories["extract_fictional"]["totals"]["input_tokens"],
        8_000
    );
}

/// Only Stage-2 runs the capable model. Stage-1 and every extractor share the
/// stage-1 config and cap (see `extract_pass`), so they cost at stage-1 rates —
/// costing an extractor at Stage-2 prices would overstate it ~4x here.
#[tokio::test]
async fn extractors_cost_at_stage1_rates_and_only_stage2_uses_stage2_rates() {
    let app = priced_harness(|store, acct| {
        store
            .stage1_bump_usage(
                acct,
                "2026-07-09",
                UsageTokens {
                    input: 1_000_000,
                    output: 1_000_000,
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .stage2_bump_usage(
                acct,
                "2026-07-09",
                UsageTokens {
                    input: 1_000_000,
                    output: 1_000_000,
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .extract_bump_usage(
                acct,
                "2026-07-09",
                "extract_banking",
                UsageTokens {
                    input: 1_000_000,
                    output: 1_000_000,
                    ..Default::default()
                },
            )
            .unwrap();
    })
    .app;

    let body = get_usage(app).await;
    let cost = |name: &str| {
        body["categories"][name]["totals"]["est_cost_usd"]
            .as_f64()
            .unwrap()
    };

    // Exactly 1 MTok each way, so the cost IS the price pair summed.
    assert!((cost("stage1") - (S1_IN + S1_OUT)).abs() < 1e-9);
    assert!((cost("stage2") - (S2_IN + S2_OUT)).abs() < 1e-9);
    assert!(
        (cost("extract_banking") - (S1_IN + S1_OUT)).abs() < 1e-9,
        "an extractor runs the small model, so it costs like stage-1"
    );

    // And each category is labelled with the model that actually produced it.
    assert_eq!(body["categories"]["extract_banking"]["model"], "haiku-test");
    assert_eq!(body["categories"]["stage2"]["model"], "sonnet-test");
}

/// THE THIRD ARM. `notify` is the fast lane (docs/NOTIFY.md §11.5) and it runs
/// its OWN small model, not the stage-1 one every extractor shares. Falling
/// through to the stage-1 arm would bill a Haiku call at the capable model's
/// rates and overstate the cheapest pass in the pipeline by the whole ratio
/// between them, which is exactly the shape of bug that hid for ten days when
/// `extract_banking` was missing from this endpoint.
#[tokio::test]
async fn the_notify_category_costs_at_its_own_model_not_stage1s() {
    let app = priced_harness(|store, acct| {
        for category in ["notify", "extract_banking"] {
            store
                .extract_bump_usage(
                    acct,
                    "2026-07-09",
                    category,
                    UsageTokens {
                        input: 1_000_000,
                        output: 1_000_000,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
    })
    .app;

    let body = get_usage(app).await;
    let cost = |name: &str| {
        body["categories"][name]["totals"]["est_cost_usd"]
            .as_f64()
            .unwrap()
    };

    // Exactly 1 MTok each way, so the cost IS the price pair summed.
    assert!(
        (cost("notify") - (N_IN + N_OUT)).abs() < 1e-9,
        "notify costs at the notify prices, got {}",
        cost("notify")
    );
    // ...and not at the arm it would otherwise have fallen through to. The
    // control is the extractor sitting beside it in the same ledger.
    assert!(
        (cost("extract_banking") - (S1_IN + S1_OUT)).abs() < 1e-9,
        "the neighbouring category still costs at stage-1 rates"
    );
    assert!(cost("notify") < cost("extract_banking"));

    // And the label names the model that actually produced the spend, from the
    // SAME arm as the prices: a category priced as Stage-1 but labelled with
    // the notify model would read as a cost regression in the app.
    assert_eq!(body["categories"]["notify"]["model"], "notify-test");
    assert_eq!(body["categories"]["extract_banking"]["model"], "haiku-test");
}

/// The flat top-level fields predate `categories` and stay Stage-2, so an older
/// client reading them is unaffected by everything above.
#[tokio::test]
async fn top_level_fields_stay_stage2_for_older_clients() {
    let app = priced_harness(|store, acct| {
        store
            .stage1_bump_usage(
                acct,
                "2026-07-09",
                UsageTokens {
                    input: 1_000,
                    output: 100,
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .stage2_bump_usage(
                acct,
                "2026-07-09",
                UsageTokens {
                    input: 1_000_000,
                    output: 1_000_000,
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .extract_bump_usage(
                acct,
                "2026-07-09",
                "extract_banking",
                UsageTokens {
                    input: 9_999,
                    output: 9_999,
                    ..Default::default()
                },
            )
            .unwrap();
    })
    .app;

    let body = get_usage(app).await;
    assert_eq!(body["model"], "sonnet-test");
    assert_eq!(body["provider"], "anthropic");
    assert_eq!(body["totals"]["input_tokens"], 1_000_000);
    assert_eq!(body["rows"].as_array().unwrap().len(), 1);
    assert!(
        (body["totals"]["est_cost_usd"].as_f64().unwrap() - (S2_IN + S2_OUT)).abs() < 1e-9,
        "top-level totals are Stage-2 alone, never a sum across categories"
    );
}

/// The two STAGES are permanent parts of the pipeline, so they report at zero
/// rather than vanishing — a reader who escalated nothing today is owed
/// "Stage 2: nothing", not a missing section. Extractors are the opposite: they
/// appear only once the ledger has seen them, which is what lets a new one
/// report without an edit to the endpoint.
#[tokio::test]
async fn stages_always_report_extractors_only_once_seen() {
    let Harness { app, .. } = harness(|_, _| {});
    let body = get_usage(app).await;

    let categories = body["categories"].as_object().unwrap();
    let mut names: Vec<&str> = categories.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, vec!["stage1", "stage2"], "stages, and nothing else");

    assert_eq!(categories["stage1"]["totals"]["calls"], 0);
    assert!(categories["stage1"]["rows"].as_array().unwrap().is_empty());
    assert_eq!(body["totals"]["calls"], 0);
}

/// Every day's row is priced, at the category's own rates, and the rows add
/// up to the window total — so a client charting spend per day and a client
/// reading the total are reading the same arithmetic.
#[tokio::test]
async fn every_row_is_priced_and_the_rows_add_up_to_the_total() {
    let app = priced_harness(|store, acct| {
        for (day, input) in [("2026-07-08", 1_000), ("2026-07-09", 3_000)] {
            store
                .stage2_bump_usage(
                    acct,
                    day,
                    UsageTokens {
                        input,
                        output: 100,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
    })
    .app;

    let body = get_usage(app).await;
    let stage2 = &body["categories"]["stage2"];
    let rows = stage2["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2);

    let summed: f64 = rows
        .iter()
        .map(|r| r["est_cost_usd"].as_f64().expect("a priced row"))
        .sum();
    let total = stage2["totals"]["est_cost_usd"].as_f64().unwrap();
    assert!((summed - total).abs() < 1e-9, "{summed} vs {total}");

    // 1,000 in at $3/MTok + 100 out at $15/MTok.
    let first = rows.iter().find(|r| r["day"] == "2026-07-08").unwrap();
    assert!((first["est_cost_usd"].as_f64().unwrap() - 0.0045).abs() < 1e-12);

    // The flat legacy shape carries it too.
    assert!(body["rows"][0]["est_cost_usd"].is_f64());
}

/// THE TRANSLATE ARM (docs/TRANSLATION.md, invariant 6). Auto-translate runs
/// Claude Sonnet 5, which is neither stage's model nor the notify model, so
/// its ledger category is priced at its own rates. Without the arm it would
/// fall through to Stage-1's.
#[tokio::test]
async fn the_translate_category_costs_at_the_translate_models_rates() {
    let seed = |store: &squelch_core::store::SqliteStore, acct: i64| {
        for category in ["translate", "extract_banking"] {
            store
                .extract_bump_usage(
                    acct,
                    "2026-07-09",
                    category,
                    UsageTokens {
                        input: 1_000_000,
                        output: 1_000_000,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
    };
    // The defaults: Sonnet 5's list price, $2 in and $10 out per MTok.
    let body = get_usage(priced_harness(seed).app).await;
    let cost = |body: &Value, name: &str| {
        body["categories"][name]["totals"]["est_cost_usd"]
            .as_f64()
            .unwrap()
    };
    assert!(
        (cost(&body, "translate") - 12.0).abs() < 1e-9,
        "translate costs at Sonnet 5 rates, got {}",
        cost(&body, "translate")
    );
    assert!((cost(&body, "extract_banking") - (S1_IN + S1_OUT)).abs() < 1e-9);
    assert_eq!(body["categories"]["translate"]["model"], "claude-sonnet-5");

    // And the configured pair, when the config names one.
    let (state, store, acct) = common::state_with(seed);
    let state: ApiState = state.with_translate_config("translate-test", 1.0, 3.0);
    let _ = (store, acct);
    let body = get_usage(router(state)).await;
    assert!((cost(&body, "translate") - 4.0).abs() < 1e-9);
    assert_eq!(body["categories"]["translate"]["model"], "translate-test");
}

/// THE FOURTH ARM. Smart clear's model pass runs its own model, which is not
/// the notify model and not Stage-1's. Falling through to the stage-1 arm
/// would label and bill a mid-sized model's call as the stage-1 model's.
#[tokio::test]
async fn the_smart_clear_category_costs_at_its_own_model() {
    let app = priced_harness(|store, acct| {
        for category in ["smart_clear", "notify", "extract_banking"] {
            store
                .extract_bump_usage(
                    acct,
                    "2026-07-09",
                    category,
                    UsageTokens {
                        input: 1_000_000,
                        output: 1_000_000,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
    })
    .app;

    let body = get_usage(app).await;
    let cost = |name: &str| {
        body["categories"][name]["totals"]["est_cost_usd"]
            .as_f64()
            .unwrap()
    };
    assert!(
        (cost("smart_clear") - (SD_IN + SD_OUT)).abs() < 1e-9,
        "smart_clear costs at its own prices, got {}",
        cost("smart_clear")
    );
    assert_eq!(
        body["categories"]["smart_clear"]["model"],
        "smart-clear-test"
    );
    // The arms beside it are undisturbed.
    assert!((cost("notify") - (N_IN + N_OUT)).abs() < 1e-9);
    assert!((cost("extract_banking") - (S1_IN + S1_OUT)).abs() < 1e-9);
}

/// The batched categories cost their share of the stage-2 rates, and the
/// sender falloff's is labelled with the cheaper model that ran.
#[tokio::test]
async fn batched_categories_are_discounted_and_the_falloff_names_its_model() {
    let app = priced_harness(|store, acct| {
        for category in [
            squelch_core::metrics::STAGE2_BATCH_USAGE_CATEGORY,
            squelch_core::metrics::STAGE2_CHEAP_USAGE_CATEGORY,
        ] {
            store
                .extract_bump_usage(
                    acct,
                    "2026-07-09",
                    category,
                    UsageTokens {
                        input: 1_000_000,
                        output: 1_000_000,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
    })
    .app;

    let body = get_usage(app).await;
    for (category, factor) in [("stage2_batch", 0.5), ("stage2_batch_cheap", 0.25)] {
        let cost = body["categories"][category]["totals"]["est_cost_usd"]
            .as_f64()
            .unwrap();
        assert!(
            (cost - (S2_IN + S2_OUT) * factor).abs() < 1e-9,
            "{category}: {cost}"
        );
    }
    assert_eq!(
        body["categories"]["stage2_batch_cheap"]["model"],
        "claude-sonnet-5-5"
    );
    assert_eq!(
        body["categories"]["stage2_batch"]["model"],
        body["categories"]["stage2"]["model"]
    );
}
