//! The operator's door and the console behind it: the overview, the people
//! list and each person's page, the direct-invite page, the buttons on all of
//! them, and the features page ([`features_page`]), which decides which tenants
//! see what this build still hides. What they look like is
//! [`crate::admin_views`].
//!
//! EVERY ACTION COMES BACK TO THE PAGE IT WAS PRESSED ON. The forms carry a
//! [`views::NEXT_FIELD`], read here into a [`Place`] and never used as a URL:
//! a refusal re-renders that page with its banner, and a success redirects to
//! it with a `done` code (POST, redirect, GET), so a refresh re-reads the page
//! instead of pressing the button again.
//!
//! ONE CREDENTIAL, AND IT IS NOT MOUNTED WITHOUT ONE. These routes exist only
//! when the waitlist trio is configured (see [`crate::config::WaitlistConfig`]),
//! so a deployment with no admin token answers 404 here rather than 403: there
//! is nothing at this URL to guess at.
//!
//! WHAT GUARDS IT, in the order an attacker meets it: a 32-character minimum on
//! the token, a constant-time compare, one uniform refusal for every way a login
//! can fail, its own tight rate bucket (`limit_admin_login`), and a
//! `SameSite=Strict` cookie.
//!
//! CSRF TAKES BOTH HALVES, and the cookie is only the first. `SameSite=Strict`
//! narrows to the registrable domain, so `passband.app`, `warden.passband.app`,
//! and the gateway are all "same site" as this service and a page on any of them
//! can post these forms with the cookie attached. [`same_origin`] is what
//! narrows it to this origin, and it is why these POSTs still carry no token of
//! their own.
//!
//! THE PLAINTEXT INVITE CODE EXISTS BETWEEN TWO LINES OF [`mint_and_send`]:
//! [`crate::invites::mint`] produces it and the Resend request body consumes it.
//! It is never rendered into a page and never logged, so "resend the invite" is
//! not a thing this service can do. What the buttons do instead is revoke the
//! old code and mint a new one, which is the same outcome for the person
//! waiting and a much smaller promise for this crate to keep.
//!
//! It IS put in a URL, in one place: the emailed link carries `?invite=` so the
//! signup form arrives filled in. That reverses this crate's original rule and
//! the reasons for the rule did not go away, so they are written down where the
//! link is built ([`crate::resend`]) and where it is read
//! ([`crate::handlers::signup_form`]) rather than only here.
//!
//! PRIVACY: a waitlist address is shown in the console and nowhere else. Every
//! log line here names the ROW ID.

use axum::{
    body::Bytes,
    extract::{Path, RawQuery, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::Utc;

use crate::admin_views::{self as views, Banner, Counts, Done, Place};
use crate::cookie::{self, AdminClaim};
use crate::handlers::{field, field_capped};
use crate::invites;
use crate::state::ControlState;
use crate::store::{USER_APPROVED, UserRow};
use crate::warden::WardenError;

/// Ceiling on the presented admin token. Well above any token an operator
/// would generate, because a value truncated on the way in fails the compare
/// and is indistinguishable from a wrong one: the lockout would look like a
/// forgotten password.
const MAX_TOKEN: usize = 512;

/// What every refused login says. ONE sentence for "no token", "wrong token",
/// and "not a token at all", for the same reason the invite refusal is one
/// sentence: anything that tells them apart is a signal to whoever is guessing.
const LOGIN_REFUSED: &str = "That token was not accepted.";

/// What an action taken without a live session says. Deliberately not
/// [`LOGIN_REFUSED`]: nothing was guessed here, a session aged out, and the fix
/// is to sign in again.
const SIGNED_OUT: &str = "Your admin session has ended. Sign in again.";

/// The approval guard, reported. Covers a double-clicked button, a refreshed
/// POST, and an id that names no row, because the one statement that decides
/// this cannot tell them apart and none of the three minted anything.
const ALREADY_APPROVED: &str = "That row is not waiting any more. It was already approved, or there is no row with that id, \
     and nothing was minted or sent.";

const NO_SUCH_ROW: &str = "There is no waitlist row with that id.";

/// A fresh invite REPLACES one, so there has to be one.
const NOT_APPROVED: &str = "Approve that row first.";

/// The one thing a re-send will not do. A spent code means somebody set a
/// mailbox up with it, and quietly minting a second is an extra tenant nobody
/// approved.
const INVITE_SPENT: &str = "That invite has already been used, so nothing was sent. If they need another mailbox, \
     issue a code with the CLI.";

const STORE_TROUBLE: &str = "The store did not answer. Nothing changed, so try again.";

/// A delete pressed on a row that never became a mailbox.
const NO_MAILBOX: &str = "That row has no mailbox to delete.";

/// The warden has no purge route: it is older than this button. Said plainly,
/// because the alternative reading ("nothing to delete") is false and would
/// leave the operator re-signing up into the old mail.
const WARDEN_TOO_OLD: &str = "The warden does not support deleting a mailbox yet. Roll the warden to a release \
     that has the purge route, then try again. Nothing was deleted.";

/// The purge outlasted its budget. The warden may well have finished, and the
/// route is idempotent, so the answer is the same button.
const PURGE_TIMED_OUT: &str = "The warden did not answer in time and may still be deleting. Press Delete again \
     to finish: it is safe to repeat.";

/// Any other warden failure. The warden stops at its first error and leaves a
/// cancelled tenant, which nothing brings back up on its own, so a retry is
/// the whole remedy.
const PURGE_FAILED: &str = "The warden could not finish deleting that mailbox. It is stopped, and pressing \
     Delete again picks up where it left off. Nothing in the control store was changed.";

/// The warden destroyed the mailbox and the control store did not forget it.
/// The label stays taken here until a retry lands.
const PURGE_UNRECORDED: &str = "The mailbox was destroyed but the control store did not record it. Press \
     Delete again to finish.";

/// Destroyed and forgotten, and one of the LLM keys is still live in Bifrost.
/// That matters for the very thing this button is for: the gateway enforces
/// unique key names, so a re-signup under the same label cannot mint its own
/// until the old one goes.
const KEYS_NOT_REVOKED: &str = "The mailbox was deleted, but its LLM keys could not be revoked in Bifrost. \
     A new signup under the same username will come up without keys until they are; the ids \
     are in the control log.";

/// A direct invite typed as something that is not an address. Says what is
/// wrong, unlike the refusals above it: this one is the operator's own typo and
/// there is nobody to keep it from.
const INVALID_ADDRESS: &str = "That is not an email address. Nothing was sent.";

/// A direct invite for somebody already approved. The row is on the page below
/// the banner, with the button that replaces a lost code.
const ALREADY_INVITED: &str = "That address has already been invited, so nothing extra was sent. Its row is below, and \
     \"Send fresh invite\" replaces a code that never arrived.";

/// The compare-and-swap in [`mint_and_send`], reported. Two presses of the same
/// button raced and the other one won: its code is the one on the row and the
/// one in the mail, and this call took its own mint back.
const ALREADY_HANDLED: &str =
    "That row was already handled by another click, so nothing extra was sent.";

/// A re-send that would tear up a signup already in progress.
const INVITE_HELD: &str =
    "Somebody is redeeming that code right now, so it was left alone. Try again in a few minutes.";

/// What a browser must say about where an admin POST came from.
///
/// `SameSite=Strict` narrows the cookie to this SITE, which is not this ORIGIN:
/// every `passband.app` name (the marketing site, the warden, the gateway) is
/// same-site with this one, so a page on any of them can post these forms and
/// the browser attaches the cookie. This check is what narrows it the rest of
/// the way. A request with neither header is not a browser making it, and the
/// cookie is still required.
pub(crate) fn same_origin(state: &ControlState, headers: &HeaderMap) -> bool {
    origin_matches(&state.config().public_url, headers)
}

/// [`same_origin`] against a stated origin, so it can be tested without a
/// deployment's whole config behind it.
///
/// TWO SOURCES, AND THE STATED ORIGIN IS NOT ALWAYS THE BETTER ONE. `Origin` is
/// the specific answer when it names something, and `Sec-Fetch-Site` is the
/// unforgeable one: it is a `Sec-` prefixed forbidden header name, so no page,
/// no script, and no `fetch` option can write it, and only the browser that
/// built the request decides its value. That is why the fallbacks below lean on
/// it rather than on failing closed.
///
/// The trailing slash is trimmed off BOTH sides. A serialized origin has no
/// path, so no browser sends one, but something that rewrites the header in
/// flight is not a browser and does not always agree; matching on that is a
/// lockout with no error to read.
fn origin_matches(expected: &str, headers: &HeaderMap) -> bool {
    let site = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        // "none" is a typed URL or a bookmark, which no other page can forge.
        .map(|site| site == "same-origin" || site == "none");

    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        // `null` is an origin the browser declined to NAME: a sandboxed frame,
        // a redirect chain, or a header rewritten by a proxy between the form
        // and this service. It is the absence of a stated origin rather than a
        // statement of a different one, so matching it against ours refuses a
        // request the browser itself calls same-origin. Deciding it on fetch
        // metadata is not a loosening: a cross-site page's POST arrives with
        // `cross-site` written by the browser and is refused here, and an
        // attacker cannot write that header at all. Absent metadata IS refused,
        // which is stricter than the no-Origin case below: a client that sends
        // `null` and no metadata is claiming an opaque origin with nothing to
        // corroborate it. Real browsers do send this shape.
        Some("null") => site.unwrap_or(false),
        Some(origin) => origin.trim_end_matches('/') == expected.trim_end_matches('/'),
        // Nothing stated at all. A request with neither header is not a browser
        // making it, and the cookie is still required.
        None => site.unwrap_or(true),
    }
}

/// Ceiling on an echoed header value. An origin is a scheme, a host, and maybe
/// a port; anything past this is not one, and the operator reading it does not
/// need the rest to recognize what their client is doing.
const MAX_ECHOED: usize = 128;

/// The two headers the refusal turned on, as a line a log and a page can both
/// carry.
///
/// These are the CALLER'S bytes, so they are filtered to the characters an
/// origin is made of before they go anywhere. Nothing here is a secret: it is
/// what the client itself sent, and the deployment's own origin is the URL in
/// the address bar and in every invite email.
fn origin_report(headers: &HeaderMap) -> String {
    let field = |name: &str| -> String {
        let Some(raw) = headers.get(name).and_then(|v| v.to_str().ok()) else {
            return "absent".to_string();
        };
        let mut out: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || "-_.:/[]".contains(*c))
            .take(MAX_ECHOED)
            .collect();
        if out.is_empty() {
            out.push_str("unreadable");
        }
        out
    };
    format!(
        "Origin: {} / Sec-Fetch-Site: {}",
        field("origin"),
        field("sec-fetch-site")
    )
}

/// `GET /admin` — the overview, or the door.
pub async fn page(
    State(state): State<ControlState>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    if !is_admin(&state, &headers) {
        // No message: this is the front door, not a refusal. A stranger who
        // asked for `/admin` learns only that the form exists.
        return views::admin_login(None);
    }
    view(&state, &Place::Overview, done_banner(query.as_deref())).await
}

/// `GET /admin/users` — everybody, filtered by `stage` and searched by `q`.
pub async fn users(
    State(state): State<ControlState>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    if !is_admin(&state, &headers) {
        return views::admin_login(None);
    }
    let query = query.unwrap_or_default();
    let (filter, q) = views::users_query(&query);
    view(
        &state,
        &Place::Users { filter, q },
        done_banner(Some(&query)),
    )
    .await
}

/// `GET /admin/users/{id}` — one person.
///
/// The id is taken as text and read here, so a path that is not a row id gets
/// this console's own "nobody here" page rather than the router's plain-text
/// rejection.
pub async fn person(
    State(state): State<ControlState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
) -> Response {
    if !is_admin(&state, &headers) {
        return views::admin_login(None);
    }
    match Place::parse(&format!("/admin/users/{id}")) {
        Some(place) => view(&state, &place, done_banner(query.as_deref())).await,
        None => {
            let counts = counts(&state).await;
            views::admin_no_person(counts.as_ref(), NO_SUCH_ROW)
        }
    }
}

/// The console's script. See `admin.js` for what it does and
/// [`crate::pages`] for the one policy that lets it run.
const APP_JS: &str = include_str!("admin.js");

/// `GET /admin/app.js` — the script that swaps pages in place.
///
/// NO ADMIN CHECK: it is the same bytes for everybody, carries no data, and
/// does nothing on a page that is not the console. `no-cache` so a deploy's
/// new script is the one the next page load runs, revalidated rather than
/// refetched blind.
pub async fn app_js() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        APP_JS,
    )
        .into_response()
}

/// `POST /admin/logout` — end this session deliberately.
///
/// IT EXISTS BECAUSE THE SESSION GOT LONG. At twelve hours the browser signed
/// itself out by lunchtime and a button would have been decoration; at thirty
/// days ([`cookie::ADMIN_COOKIE_TTL_SECS`]) the only way off a machine that is
/// not yours would have been rotating the admin token in Secrets Manager, which signs
/// out every other browser too. This is the small exit, and the token rotation
/// stays the big one.
///
/// NO ADMIN CHECK, deliberately: it clears the cookie and renders the door
/// either way. Refusing to sign out a session that is already dead would be a
/// refusal with nothing behind it, and answering the same way for a live
/// session and an expired one says nothing about which was presented.
///
/// The origin check stays, because a POST that clears an operator's session
/// from another site's page is a nuisance somebody else can cause.
pub async fn logout(State(state): State<ControlState>, headers: HeaderMap) -> Response {
    if state.config().waitlist.is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !same_origin(&state, &headers) {
        return cross_origin(&state, &headers);
    }
    clearing(&state, views::admin_signed_out())
}

/// `POST /admin/login` — present the token, open a session.
pub async fn login(State(state): State<ControlState>, headers: HeaderMap, body: Bytes) -> Response {
    let config = state.config();
    let Some(waitlist) = config.waitlist.as_ref() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !same_origin(&state, &headers) {
        return cross_origin(&state, &headers);
    }

    let presented = field_capped(&body, "token", MAX_TOKEN);
    if !squelch_httpauth::ct_eq(presented.as_bytes(), waitlist.admin_token.as_bytes()) {
        // PRIVACY: that a login was refused. Never what was presented, and
        // never how close it was.
        tracing::warn!("admin login refused");
        return views::admin_login(Some(LOGIN_REFUSED));
    }

    let value = cookie::sign_admin(
        &config.cookie_key,
        &AdminClaim::new(&waitlist.admin_token, Utc::now().timestamp()),
    );
    tracing::info!("admin signed in");
    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, "/admin".to_string()),
            (
                header::SET_COOKIE,
                cookie::set_admin_cookie(&value, !config.is_insecure()),
            ),
        ],
    )
        .into_response()
}

/// `POST /admin/invite` — invite an address that never asked.
///
/// The waitlist is a queue of people who found the site first. This is the
/// other direction: someone the operator already knows, invited by typing their
/// address. It lands on the SAME ledger as an approved waitlist row, so the
/// history, the "email not sent" badge, and the re-send button all work on it
/// without knowing which door it came in by.
pub async fn invite(
    State(state): State<ControlState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !is_admin(&state, &headers) {
        return signed_out(&state);
    }
    if !same_origin(&state, &headers) {
        return cross_origin(&state, &headers);
    }
    let back = back(&body, Place::users(views::Filter::All));

    // Capped one over the limit so a value AT the limit is still whole and an
    // address longer than we accept is refused rather than truncated into a
    // different, deliverable one.
    let email = field_capped(&body, "email", crate::handlers::MAX_EMAIL + 1);
    if !crate::handlers::is_email(&email) {
        return refuse(&state, &back, INVALID_ADDRESS).await;
    }

    // After the address is known to be one, so the confirmation page never
    // quotes a typo back as though it were somebody. Before the row is created,
    // so cancelling does not leave an approved row for a person nobody meant to
    // approve. The address rides the form rather than a row id because at this
    // point there is no row to name.
    if !confirmed(&body) {
        return views::admin_confirm(
            "/admin/invite",
            &[("email", &email)],
            &email,
            "Yes, mint and email the invite",
            &back,
        );
    }

    let id = match state.store().invite_directly(&email, Utc::now()).await {
        Ok(Some(id)) => id,
        // Already on the approved half. Not an error worth a red banner, but
        // not silence either: the row is on the page with its own button, and
        // saying so is what stops the operator from typing it again.
        Ok(None) => return refuse(&state, &back, ALREADY_INVITED).await,
        Err(e) => {
            tracing::error!(error = %e, "recording a direct invite failed");
            return refuse(&state, &back, STORE_TROUBLE).await;
        }
    };

    // PRIVACY: the row id, like every other line in this module. The address is
    // in scope right here and does not go in the log.
    tracing::info!(id, "invited an address directly");
    // A row that was just created or just promoted names no invite yet, which
    // is the NULL this mint expects to replace.
    finish(
        &state,
        &back,
        mint_and_send(&state, id, None).await,
        Done::Invited,
    )
    .await
}

/// `POST /admin/link` — a signup link for somebody the operator is texting.
///
/// The third door in, beside approving a waitlist row and inviting an address:
/// a code minted with NO PERSON BEHIND IT, handed back as the `?invite=` link
/// the emailed invite already carries, so a phone number is enough. It is the
/// CLI's `invite issue` with a button on it, which is why it touches no user
/// row and mails nothing: the person shows up on the ledger when they sign up,
/// the same way a CLI code's does.
///
/// SHORT-LIVED ON PURPOSE (see [`invites::LINK_TTL_HOURS`]). A text thread is
/// forwarded, screenshotted, and backed up to places an inbox is not, so the
/// link lives a day instead of the emailed code's month. Single use either way.
///
/// THE PAGE IS THE ONLY COPY. The answer renders the link rather than
/// redirecting to it, because a redirect would put a live code in an admin
/// URL that the edge's access log and the operator's browser history keep. A refresh of this POST
/// mints a fresh link, which costs nothing: the unused one lapses tomorrow.
/// No confirmation page either: there is no address to check against
/// anything, and one click is the point.
pub async fn link(State(state): State<ControlState>, headers: HeaderMap, body: Bytes) -> Response {
    if !is_admin(&state, &headers) {
        return signed_out(&state);
    }
    if !same_origin(&state, &headers) {
        return cross_origin(&state, &headers);
    }
    let back = back(&body, Place::users(views::Filter::All));

    let minted = match invites::mint() {
        Ok(m) => m,
        Err(e) => {
            tracing::error!(error = %e, "the system random source failed");
            return refuse(&state, &back, STORE_TROUBLE).await;
        }
    };
    let expires_at = Utc::now() + chrono::Duration::hours(invites::LINK_TTL_HOURS);
    let invite_id = match state
        .store()
        .insert_invite(&minted.code_hash, expires_at, None)
        .await
    {
        Ok(id) => id,
        Err(e) => {
            tracing::error!(error = %e, "recording a signup link failed");
            return refuse(&state, &back, STORE_TROUBLE).await;
        }
    };
    // PRIVACY: the invite id. The code and the link holding it are in scope
    // and go nowhere but the page.
    tracing::info!(invite_id, "minted a signup link");
    let url = crate::resend::invite_link(&minted.code, &state.config().public_url);
    view(&state, &back, Some(Banner::Link(&url))).await
}

/// `POST /admin/approve` — let one person in.
///
/// The store's own guard decides whether this call is the one that approves:
/// [`crate::store::ControlStore::approve_user`] moves the row out of
/// `pending` in a single statement, so a double click, a refreshed POST, and
/// two operators on the same row produce exactly one minted invite and one
/// email between them.
pub async fn approve(
    State(state): State<ControlState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !is_admin(&state, &headers) {
        return signed_out(&state);
    }
    if !same_origin(&state, &headers) {
        return cross_origin(&state, &headers);
    }
    let back = back(&body, Place::Overview);
    let Some(id) = row_id(&body) else {
        return refuse(&state, &back, NO_SUCH_ROW).await;
    };

    // THE ASK COMES BEFORE THE APPROVAL, not between it and the mail. A row that
    // left `pending` and then waited on a second click would sit on the board as
    // approved-with-nobody-told, which is the exact state the red "email not
    // sent" flag exists to shout about, and this would be manufacturing it on
    // purpose. Cancelling here leaves the row waiting, untouched.
    if !confirmed(&body) {
        let id_field = id.to_string();
        return match state.store().user_entry(id).await {
            Ok(Some(row)) => views::admin_confirm(
                "/admin/approve",
                &[("id", &id_field)],
                &row.email,
                "Yes, approve and email the invite",
                &back,
            ),
            Ok(None) => refuse(&state, &back, NO_SUCH_ROW).await,
            Err(e) => {
                tracing::error!(id, error = %e, "reading a user row failed");
                refuse(&state, &back, STORE_TROUBLE).await
            }
        };
    }

    match state.store().approve_user(id, Utc::now()).await {
        Ok(true) => {}
        Ok(false) => return refuse(&state, &back, ALREADY_APPROVED).await,
        Err(e) => {
            tracing::error!(id, error = %e, "approving a user row failed");
            return refuse(&state, &back, STORE_TROUBLE).await;
        }
    }

    // A row that just left `pending` names no invite yet, so that NULL is what
    // this call expects to replace.
    finish(
        &state,
        &back,
        mint_and_send(&state, id, None).await,
        Done::Approved,
    )
    .await
}

/// `POST /admin/send` — replace an approved row's invite with a fresh one.
///
/// Both the repair path (the first send failed) and the lost-email path. The
/// old code is revoked FIRST, because the alternative is two live invites for
/// one approval, which is one more mailbox than anybody approved.
pub async fn send(State(state): State<ControlState>, headers: HeaderMap, body: Bytes) -> Response {
    if !is_admin(&state, &headers) {
        return signed_out(&state);
    }
    if !same_origin(&state, &headers) {
        return cross_origin(&state, &headers);
    }
    let back = back(&body, Place::Overview);
    let Some(id) = row_id(&body) else {
        return refuse(&state, &back, NO_SUCH_ROW).await;
    };

    let row = match state.store().user_entry(id).await {
        Ok(Some(row)) => row,
        Ok(None) => return refuse(&state, &back, NO_SUCH_ROW).await,
        Err(e) => {
            tracing::error!(id, error = %e, "reading a user row failed");
            return refuse(&state, &back, STORE_TROUBLE).await;
        }
    };
    if row.status != USER_APPROVED {
        return refuse(&state, &back, NOT_APPROVED).await;
    }

    // Asked here too, and for the same reason it is asked on approval: the
    // repair path and the lost-email path both end in a fresh code landing in
    // somebody's mailbox, and the wall Google puts in front of an account that
    // is not on the test-user list does not care which button minted the code.
    // Before the revoke below, so a cancelled confirmation does not leave the
    // row holding nothing.
    if !confirmed(&body) {
        let id_field = id.to_string();
        return views::admin_confirm(
            "/admin/send",
            &[("id", &id_field)],
            &row.email,
            "Yes, send the invite",
            &back,
        );
    }

    if let Some(old) = row.invite_id {
        // The reservation check travels WITH the delete. Asking first and
        // deleting second releases the lock in between, and that gap is long
        // enough for a signup to take the hold the check just said was absent:
        // the code would then be deleted out from under somebody who has
        // already granted Google consent they cannot grant twice.
        match state.store().revoke_unheld_invite(old, Utc::now()).await {
            Ok(true) => {}
            // Why it declined, asked only now that nothing destructive is left
            // to do: a race here changes the sentence, not the outcome.
            Ok(false) => {
                // A store that will not answer counts as held, which is the
                // closed direction: refusing costs a click, and guessing wrong
                // the other way costs somebody their signup.
                if state
                    .store()
                    .invite_is_held(old, Utc::now())
                    .await
                    .unwrap_or(true)
                {
                    return refuse(&state, &back, INVITE_HELD).await;
                }
                // SPENT is a refusal: somebody set a mailbox up with that code,
                // and minting a second is a tenant nobody approved.
                if invite_is_spent(&state, old).await {
                    return refuse(&state, &back, INVITE_SPENT).await;
                }
                // GONE is not. An operator who revoked the code from the CLI
                // leaves a row pointing at nothing, and refusing that too would
                // strand the person waiting behind a message that is not true.
            }
            Err(e) => {
                tracing::error!(id, error = %e, "revoking the replaced invite failed");
                return refuse(&state, &back, STORE_TROUBLE).await;
            }
        }
    }

    finish(
        &state,
        &back,
        mint_and_send(&state, id, row.invite_id).await,
        Done::Sent,
    )
    .await
}

/// `POST /admin/delete` — destroy a mailbox, so the same person can be
/// invited and sign up again from nothing.
///
/// THE QUESTION IS THE LABEL, TYPED. Every other button on this board can be
/// undone by another one; this deletes somebody's mail. So the confirmation is
/// not a second press of a button in the same place but the tenant's label typed
/// into a box, and a mismatch asks again rather than acting.
///
/// ORDER, from the outside in: the warden first, because it holds the data and
/// is the step that can half-fail; then the LLM keys, while the store still
/// names them; then the store, which is what frees the label and the address
/// here. Each step is idempotent, so every failure is answered by pressing the
/// button again.
pub async fn delete(
    State(state): State<ControlState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !is_admin(&state, &headers) {
        return signed_out(&state);
    }
    if !same_origin(&state, &headers) {
        return cross_origin(&state, &headers);
    }
    let back = back(&body, Place::users(views::Filter::All));
    // Where a finished delete lands: the page it was pressed on, unless that
    // page was the person who no longer exists.
    let gone_to = match back {
        Place::Person(_) => Place::users(views::Filter::All),
        ref other => other.clone(),
    };
    let Some(id) = row_id(&body) else {
        return refuse(&state, &back, NO_SUCH_ROW).await;
    };
    let row = match state.store().user_entry(id).await {
        Ok(Some(row)) => row,
        Ok(None) => return refuse(&state, &gone_to, NO_SUCH_ROW).await,
        Err(e) => {
            tracing::error!(id, error = %e, "reading a user row failed");
            return refuse(&state, &back, STORE_TROUBLE).await;
        }
    };
    let Some(label) = row.tenant_label.clone() else {
        return refuse(&state, &back, NO_MAILBOX).await;
    };

    let typed = field_capped(&body, "label", crate::labels::MAX_LABEL_LEN + 1);
    if !confirmed(&body) || typed.trim() != label {
        // A typed label that is wrong says so; arriving from the board's button
        // (nothing typed yet) does not.
        let mismatch =
            confirmed(&body).then_some("That does not match the username. Nothing was deleted.");
        return views::admin_confirm_delete(id, &row.email, &label, mismatch, &back);
    }

    match state.warden().purge(&label).await {
        Ok(()) => {}
        Err(e) => {
            tracing::error!(id, label = %label, error = %e, "purging the tenant failed");
            let message = match e {
                WardenError::NotFound => WARDEN_TOO_OLD,
                WardenError::TimedOut { .. } => PURGE_TIMED_OUT,
                _ => PURGE_FAILED,
            };
            return refuse(&state, &back, message).await;
        }
    }

    let keys_ok = revoke_llm_keys(&state, &label).await;

    match state.store().purge_tenant(&label, id).await {
        Ok(_) => {}
        Err(e) => {
            tracing::error!(id, label = %label, error = %e, "forgetting the purged tenant failed");
            return refuse(&state, &back, PURGE_UNRECORDED).await;
        }
    }
    tracing::warn!(id, label = %label, "admin deleted a mailbox");

    if keys_ok {
        redirect(gone_to.href_done(Done::Deleted))
    } else {
        refuse(&state, &gone_to, KEYS_NOT_REVOKED).await
    }
}

/// Revoke both of a tenant's Bifrost keys, by the ids the store holds.
/// `false` when either one could not be revoked; the ids are logged so the
/// operator can finish by hand. A deployment with no gateway has nothing to
/// revoke and answers `true`.
async fn revoke_llm_keys(state: &ControlState, label: &str) -> bool {
    let Some((bifrost, _)) = state.bifrost() else {
        return true;
    };
    let (triage, assistant) = match (
        state.store().tenant_vk(label).await,
        state.store().tenant_assistant_vk(label).await,
    ) {
        (Ok(t), Ok(a)) => (t, a),
        (Err(e), _) | (_, Err(e)) => {
            tracing::error!(label = %label, error = %e, "reading the tenant's LLM key ids failed");
            return false;
        }
    };
    let mut ok = true;
    for (kind, id) in [("triage", triage), ("assistant", assistant)] {
        if let Some(id) = id
            && let Err(e) = bifrost.revoke_virtual_key(&id).await
        {
            tracing::error!(
                label = %label,
                kind,
                vk_id = %id,
                error = %e,
                "LLM KEY NOT REVOKED for a deleted mailbox; revoke it by hand"
            );
            ok = false;
        }
    }
    ok
}

/// Mint one invite for an approved row and mail it. `Err(message)` is a banner
/// the caller must render; `Ok(delivered)` means the row itself now tells the
/// story, and says whether the mail went, for the banner the redirect carries.
///
/// THE POINTER WRITE IS THE GATE ON THE SEND. Two presses of one button both
/// mint, and [`crate::store::ControlStore::set_user_invite`] compares the
/// pointer each of them read before it writes, so exactly one wins. The loser
/// revokes what it just minted and mails NOTHING: a second live code in the
/// applicant's inbox is a second mailbox they can provision, and one no row
/// names is one no button can ever take back.
///
/// A send that reaches nobody leaves `notified_at` NULL, which is exactly the
/// "email not sent" pill the operator is looking at, so that failure is
/// `Ok(false)` and a redirect rather than a refusal: the row keeps saying it
/// after a refresh, which a banner does not.
///
/// PRIVACY: the id and the error's `Display`. The address is in the row that is
/// in scope here and the code is in a local one, and neither may be formatted
/// into a line.
async fn mint_and_send(
    state: &ControlState,
    id: i64,
    expected_prior: Option<i64>,
) -> Result<bool, &'static str> {
    // Unreachable: these routes are mounted only with the waitlist configured.
    let Some((resend, _)) = state.waitlist() else {
        return Err(STORE_TROUBLE);
    };
    let row = match state.store().user_entry(id).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            tracing::warn!(id, "the user row went away before its invite was minted");
            return Err(NO_SUCH_ROW);
        }
        Err(e) => {
            tracing::error!(id, error = %e, "reading the user row failed");
            return Err(STORE_TROUBLE);
        }
    };

    let minted = match invites::mint() {
        Ok(m) => m,
        Err(e) => {
            tracing::error!(id, error = %e, "the system random source failed");
            return Err(STORE_TROUBLE);
        }
    };
    let expires_at = Utc::now() + chrono::Duration::days(invites::DEFAULT_TTL_DAYS);
    let invite_id = match state
        .store()
        .insert_invite(&minted.code_hash, expires_at, None)
        .await
    {
        Ok(invite_id) => invite_id,
        Err(e) => {
            tracing::error!(id, error = %e, "recording the minted invite failed");
            return Err(STORE_TROUBLE);
        }
    };
    match state
        .store()
        .set_user_invite(id, invite_id, expected_prior)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            discard(state, id, invite_id).await;
            return Err(ALREADY_HANDLED);
        }
        Err(e) => {
            tracing::error!(id, invite_id, error = %e, "pointing the user row at its invite failed");
            discard(state, id, invite_id).await;
            return Err(STORE_TROUBLE);
        }
    }

    match resend
        .send_invite(&row.email, &minted.code, &state.config().public_url)
        .await
    {
        Ok(()) => {
            // The personal note rides on the first invite that lands and on no
            // later one: a re-send is an operator repairing delivery, and a
            // second "glad you're here" is how the first stops sounding meant.
            if row.notified_at.is_none() {
                schedule_note(state, id, &row, &minted.code).await;
            }
            match state
                .store()
                .mark_user_notified(id, invite_id, Utc::now())
                .await
            {
                // The row moved to a newer code while this send was in flight,
                // so the delivery this stamp would claim is not the one the row
                // is waiting on. The newer send stamps its own.
                Ok(false) => {
                    tracing::info!(id, "an invite was delivered after its row moved on");
                    Ok(true)
                }
                Ok(true) => {
                    tracing::info!(id, "invite sent");
                    Ok(true)
                }
                // Delivered and not stamped, so the row says "not sent". The
                // banner agrees with the row rather than with the provider:
                // two answers on one page is worse than one slightly wrong one,
                // and the button on the row fixes both.
                Err(e) => {
                    tracing::error!(id, error = %e, "stamping the user row as notified failed");
                    Ok(false)
                }
            }
        }
        // The row stays approved with no stamp, which is the pill and the
        // button. The provider's own words are not in this error type.
        Err(e) => {
            tracing::warn!(id, error = %e, "sending the invite failed");
            Ok(false)
        }
    }
}

/// Schedule the personal note for a row whose invite was just accepted, when
/// this deployment has a note sender. BEST EFFORT: the invite is what lets
/// somebody in, and a note that does not go out changes nothing about the row,
/// so a failure here is a log line and never a banner.
///
/// PRIVACY: same as [`mint_and_send`]. The id and the error, nothing else.
async fn schedule_note(state: &ControlState, id: i64, row: &crate::store::UserRow, code: &str) {
    let Some((resend, waitlist)) = state.waitlist() else {
        return;
    };
    let Some(from) = waitlist.note_from.as_deref() else {
        return;
    };
    let send_at = Utc::now()
        + chrono::Duration::from_std(crate::config::NOTE_DELAY)
            .unwrap_or_else(|_| chrono::Duration::minutes(5));
    match resend
        .send_note(
            from,
            &row.email,
            row.name.as_deref(),
            code,
            &state.config().public_url,
            send_at,
        )
        .await
    {
        Ok(()) => tracing::info!(id, "personal note scheduled"),
        Err(e) => tracing::warn!(id, error = %e, "scheduling the personal note failed"),
    }
}

/// Take back a code this call minted and then lost the row for. Best effort: a
/// code nothing points at expires on its own, and there is nobody to tell.
async fn discard(state: &ControlState, id: i64, invite_id: i64) {
    if let Err(e) = state.store().revoke_invite(invite_id).await {
        tracing::error!(id, invite_id, error = %e, "revoking an unclaimed invite failed");
    }
}

/// Whether an invite row is there and has been SPENT.
///
/// Asked only when [`crate::store::ControlStore::revoke_unheld_invite`]
/// answered false, which it does for three causes that must not be treated
/// alike: a code somebody redeemed, a code somebody is holding, and a row that
/// is not there at all. The listing is a scan, and it is affordable here
/// because this runs once per press of a button a human presses.
///
/// A store that will not answer counts as spent. That is the closed direction:
/// the worst case is an operator sending themselves a CLI code, rather than this
/// page minting an invite it could not rule out.
async fn invite_is_spent(state: &ControlState, invite_id: i64) -> bool {
    match state.store().list_invites().await {
        Ok(rows) => rows
            .iter()
            .any(|r| r.id == invite_id && r.used_at.is_some()),
        Err(e) => {
            tracing::error!(invite_id, error = %e, "listing invites failed");
            true
        }
    }
}

/// Ceiling on a posted features page. It carries one field per ticked box, so
/// unlike every other form here it grows with the fleet: a few hundred tenants
/// with a handful of features each is tens of kilobytes. Still a bound on work
/// done for a request, and far below anything that is not this form.
pub const MAX_FEATURES_BODY: usize = 512 * 1024;

/// How long a daemon may go before it hears about a change made here, in
/// minutes, for the sentence on the page. The daemon's own poll interval is
/// `squelch_api::FEATURE_REFRESH`; this is that number plus a minute for
/// the round trip and the app's own next stats read, and it is copy rather
/// than a contract.
const FEATURE_REFRESH_MINUTES: u64 = 6;

/// `GET /admin/features` — who has been let into what.
pub async fn features_page(
    State(state): State<ControlState>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    if !is_admin(&state, &headers) {
        return views::admin_login(None);
    }
    // The acknowledgement a save redirects to. It names nothing and changes
    // nothing, so it is read off the URL rather than kept in a session.
    let saved = query.as_deref() == Some("saved");
    features_board(&state, None, saved).await
}

/// `POST /admin/features` — make the grants match the page that was submitted.
///
/// THE WHOLE PAGE IS ONE FORM, because there is no JavaScript here and a form
/// per checkbox would be a page reload per click. What that costs is that a
/// save speaks for every box at once, and the store method this calls is
/// written around making that safe: it changes only the tenants and features
/// the page actually listed. See [`crate::store::ControlStore::save_features`].
///
/// NOTHING IS PUSHED. Each daemon asks for its own list every few minutes, so
/// this writes rows and is done; there is no pod to roll and no warden call to
/// half-fail.
pub async fn features_save(
    State(state): State<ControlState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !is_admin(&state, &headers) {
        return signed_out(&state);
    }
    if !same_origin(&state, &headers) {
        return cross_origin(&state, &headers);
    }

    let mut posted_keys: Vec<String> = Vec::new();
    let mut tenants: Vec<i64> = Vec::new();
    let mut grants: Vec<(i64, String)> = Vec::new();
    let mut everyone: Vec<String> = Vec::new();
    for (name, value) in url::form_urlencoded::parse(&body) {
        match name.as_ref() {
            views::FEATURE_KEY_FIELD => posted_keys.push(value.into_owned()),
            views::FEATURE_TENANT_FIELD => {
                if let Ok(id) = value.parse() {
                    tenants.push(id);
                }
            }
            views::FEATURE_GRANT_FIELD => {
                if let Some((id, key)) = value.split_once('.')
                    && let Ok(id) = id.parse()
                {
                    grants.push((id, key.to_string()));
                }
            }
            views::FEATURE_EVERYONE_FIELD => everyone.push(value.into_owned()),
            _ => {}
        }
    }

    // THE COLUMNS ARE THE ONES THE PAGE DREW, NARROWED TO THIS BUILD'S LIST.
    // Narrowed, because a posted key that is not in the registry is not a
    // feature anybody can be granted. The page's, because a tab rendered before
    // a deploy added a feature has no boxes for it and must not untick it. A
    // body that names no columns (cut short, or hand-built) changes nothing.
    let keys: Vec<String> = state
        .feature_registry()
        .iter()
        .map(|f| f.key.to_string())
        .filter(|key| posted_keys.contains(key))
        .collect();

    match state
        .store()
        .save_features(&tenants, &keys, &grants, &everyone, Utc::now())
        .await
    {
        Ok(()) => {
            // Counts only. Which tenant has which feature is on the page for
            // whoever holds the token, and nowhere else.
            tracing::info!(
                tenants = tenants.len(),
                grants = grants.len(),
                everyone = everyone.len(),
                "features saved"
            );
            (
                StatusCode::SEE_OTHER,
                [(header::LOCATION, "/admin/features?saved")],
            )
                .into_response()
        }
        Err(e) => {
            tracing::error!(error = %e, "saving features failed");
            features_board(&state, Some(STORE_TROUBLE), false).await
        }
    }
}

/// The features page, read fresh. A store that does not answer gets the banner
/// and NO form; see [`views::admin_features`] for why that matters here more
/// than on the overview.
async fn features_board(state: &ControlState, error: Option<&str>, saved: bool) -> Response {
    let registry = state.feature_registry();
    let counts = counts(state).await;
    match state.store().feature_board().await {
        Ok(board) => views::admin_features(
            registry,
            Some(&board),
            counts.as_ref(),
            error,
            saved,
            FEATURE_REFRESH_MINUTES,
        ),
        Err(e) => {
            tracing::error!(error = %e, "reading the features board failed");
            views::admin_features(
                registry,
                None,
                counts.as_ref(),
                Some(STORE_TROUBLE),
                false,
                FEATURE_REFRESH_MINUTES,
            )
        }
    }
}

/// Whether this request carries a live admin session.
///
/// The cookie is the whole answer: it is signed with this deployment's key,
/// carries the `aud` marker no signup claim has, names the token it was opened
/// with, and expires on its own. See [`crate::cookie::verify_admin`].
fn is_admin(state: &ControlState, headers: &HeaderMap) -> bool {
    let config = state.config();
    let Some(waitlist) = config.waitlist.as_ref() else {
        return false;
    };
    headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(cookie::admin_from_header)
        .and_then(|v| {
            cookie::verify_admin(
                &config.cookie_key,
                &waitlist.admin_token,
                v,
                Utc::now().timestamp(),
            )
        })
        .is_some()
}

/// The funnel, listed fresh, or `None` when the store did not answer.
async fn rows(state: &ControlState) -> Option<Vec<UserRow>> {
    match state.store().list_users().await {
        Ok(rows) => Some(rows),
        Err(e) => {
            tracing::error!(error = %e, "listing the funnel failed");
            None
        }
    }
}

/// The sidebar's counts alone, for the pages that list nothing themselves.
async fn counts(state: &ControlState) -> Option<Counts> {
    rows(state).await.map(|rows| Counts::of(&rows))
}

/// One page of the console, read fresh, with `flash` over it. A banner is over
/// a correct list, never a page in place of one.
///
/// A STORE THAT DID NOT ANSWER WINS THE BANNER. Its page draws no list (see
/// [`views::admin_overview`]), and a banner about some other refusal over a page
/// with nothing on it would explain the wrong absence.
async fn view(state: &ControlState, place: &Place, flash: Option<Banner<'_>>) -> Response {
    if let Place::Person(id) = place {
        let counts = counts(state).await;
        return match state.store().user_entry(*id).await {
            Ok(Some(row)) => views::admin_person(&row, counts.as_ref(), flash),
            Ok(None) => views::admin_no_person(counts.as_ref(), NO_SUCH_ROW),
            Err(e) => {
                tracing::error!(id, error = %e, "reading a user row failed");
                views::admin_overview(None, None, None, Some(Banner::Stop(STORE_TROUBLE)))
            }
        };
    }
    let rows = rows(state).await;
    let flash = if rows.is_none() {
        Some(Banner::Stop(STORE_TROUBLE))
    } else {
        flash
    };
    match place {
        Place::Users { filter, q } => views::admin_users(rows.as_deref(), *filter, q, flash),
        // Nothing posts here with the features page as its `next`; it has its
        // own save. The overview is the honest landing for anything else.
        Place::Overview | Place::Features | Place::Person(_) => {
            // Its own read, uncapped by the listing (see
            // `ControlStore::retention_facts`). A failure here costs the
            // Retention panel only, which says so; the pipeline still draws.
            let retention = match state.store().retention_facts().await {
                Ok(facts) => Some(facts),
                Err(e) => {
                    tracing::error!(error = %e, "reading retention facts failed");
                    None
                }
            };
            // The same terms: a failure costs its own panel.
            let gmail = match state
                .store()
                .gmail_step_counts(Utc::now() - views::GMAIL_SETTLE)
                .await
            {
                Ok(counts) => Some(counts),
                Err(e) => {
                    tracing::error!(error = %e, "reading the gmail signup steps failed");
                    None
                }
            };
            views::admin_overview(rows.as_deref(), retention.as_deref(), gmail.as_ref(), flash)
        }
    }
}

/// Where a POST's page is, out of its [`views::NEXT_FIELD`], or `default` when it
/// names none of the console's pages.
fn back(body: &Bytes, default: Place) -> Place {
    Place::parse(&field(body, views::NEXT_FIELD)).unwrap_or(default)
}

/// A refusal: the page the button was on, re-rendered with the reason.
async fn refuse(state: &ControlState, back: &Place, message: &str) -> Response {
    view(state, back, Some(Banner::Stop(message))).await
}

/// The end of every action that minted: a refusal re-renders, and anything
/// else redirects back with what happened.
async fn finish(
    state: &ControlState,
    back: &Place,
    outcome: Result<bool, &'static str>,
    done: Done,
) -> Response {
    match outcome {
        Err(problem) => refuse(state, back, problem).await,
        Ok(true) => redirect(back.href_done(done)),
        Ok(false) => redirect(back.href_done(Done::Unsent)),
    }
}

/// The `done` banner a page was redirected to, if its query names one.
fn done_banner(query: Option<&str>) -> Option<Banner<'static>> {
    query.and_then(Done::from_query).map(Banner::Done)
}

/// What an action with no live session gets: the door, a 401, and the stale
/// cookie cleared so the browser stops presenting it.
fn signed_out(state: &ControlState) -> Response {
    clearing(state, views::admin_login(Some(SIGNED_OUT)))
}

/// The same cookie clear on a page that is NOT a refusal. Both doors have to
/// drop the cookie, and only one of them is bad news.
fn clearing(state: &ControlState, mut resp: Response) -> Response {
    let cleared = cookie::clear_admin_cookie(!state.config().is_insecure());
    if let Ok(value) = header::HeaderValue::from_str(&cleared) {
        resp.headers_mut().append(header::SET_COOKIE, value);
    }
    resp
}

/// A POST that did not come from this origin's own page.
///
/// This used to be a bare 403 on the theory that the operator never sees it and
/// the page that caused it is not owed a reason. The first half was wrong: an
/// extension, a proxy, or a sandboxed frame rewrites these headers on a page
/// whose address bar looks correct, and then the only person reading this is
/// the operator, locked out with nothing to act on. The second half still
/// holds, which is why the page says what was expected and what arrived and
/// nothing else: an attacker learns their own request back.
fn cross_origin(state: &ControlState, headers: &HeaderMap) -> Response {
    let report = origin_report(headers);
    tracing::warn!(%report, "admin action refused: cross-origin");
    views::admin_cross_origin(&state.config().public_url, &report)
}

/// Every action that did something ends here rather than rendering, so a
/// refresh re-reads the page instead of pressing the button again. `location`
/// is always one [`Place::href`] wrote, so it is a path this service built.
fn redirect(location: String) -> Response {
    (StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response()
}

/// The row a button was on. An integer or nothing: an id that is not an id is a
/// refusal, not a lookup.
fn row_id(body: &Bytes) -> Option<i64> {
    field(body, "id").parse().ok()
}

/// Whether this POST is the one that comes back from [`views::admin_confirm`]
/// with the test-user question answered.
///
/// A MISSING FIELD IS AN UNANSWERED QUESTION, which is the direction that costs
/// a click rather than a signup: an operator who has genuinely added the person
/// presses one more button, and a stale bookmark or a replayed form that never
/// saw the page gets asked instead of acted on.
fn confirmed(body: &Bytes) -> bool {
    field(body, views::CONFIRM_FIELD) == "yes"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                header::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                header::HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    const HERE: &str = "https://signup.passband.app";

    #[test]
    fn takes_this_origin_however_it_is_spelled() {
        assert!(origin_matches(HERE, &headers(&[("origin", HERE)])));
        // A rewritten header with a path separator on the end is still this
        // origin, and refusing it locks the operator out over a slash.
        assert!(origin_matches(
            HERE,
            &headers(&[("origin", "https://signup.passband.app/")])
        ));
        assert!(origin_matches(
            &format!("{HERE}/"),
            &headers(&[("origin", HERE)])
        ));
    }

    #[test]
    fn an_unnamed_origin_is_decided_by_the_header_no_page_can_write() {
        // The browser calls it same-origin; the Origin header did not survive
        // whatever sat between the form and here.
        assert!(origin_matches(
            HERE,
            &headers(&[("origin", "null"), ("sec-fetch-site", "same-origin")])
        ));
        assert!(origin_matches(
            HERE,
            &headers(&[("origin", "null"), ("sec-fetch-site", "none")])
        ));
        // A sandboxed frame on somebody else's page is still somebody else's
        // page, and the browser says so.
        assert!(!origin_matches(
            HERE,
            &headers(&[("origin", "null"), ("sec-fetch-site", "cross-site")])
        ));
        assert!(!origin_matches(
            HERE,
            &headers(&[("origin", "null"), ("sec-fetch-site", "same-site")])
        ));
        // Opaque and uncorroborated: refused, where a request stating no origin
        // at all is not. Nothing that reaches here is a browser.
        assert!(!origin_matches(HERE, &headers(&[("origin", "null")])));
    }

    #[test]
    fn refuses_every_other_origin() {
        for bad in [
            "https://passband.app",
            "https://warden.passband.app",
            "http://signup.passband.app",
            "null",
            "https://signup.passband.app.evil.test",
        ] {
            assert!(
                !origin_matches(HERE, &headers(&[("origin", bad)])),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn falls_back_to_the_fetch_metadata_only_with_no_origin() {
        assert!(origin_matches(
            HERE,
            &headers(&[("sec-fetch-site", "same-origin")])
        ));
        assert!(origin_matches(
            HERE,
            &headers(&[("sec-fetch-site", "none")])
        ));
        assert!(!origin_matches(
            HERE,
            &headers(&[("sec-fetch-site", "cross-site")])
        ));
        // Not a browser at all. The cookie is still required.
        assert!(origin_matches(HERE, &headers(&[])));
        // The stated origin decides on its own: a browser that names another
        // origin is refused however friendly its fetch metadata reads.
        assert!(!origin_matches(
            HERE,
            &headers(&[
                ("origin", "https://passband.app"),
                ("sec-fetch-site", "same-origin")
            ])
        ));
    }

    #[test]
    fn reports_both_headers_and_keeps_nothing_that_could_end_a_page() {
        assert_eq!(
            origin_report(&headers(&[
                ("origin", HERE),
                ("sec-fetch-site", "cross-site")
            ])),
            "Origin: https://signup.passband.app / Sec-Fetch-Site: cross-site"
        );
        assert_eq!(
            origin_report(&headers(&[])),
            "Origin: absent / Sec-Fetch-Site: absent"
        );
        let nasty = origin_report(&headers(&[("origin", "<script>alert(1)</script>")]));
        assert!(!nasty.contains('<'), "{nasty}");
        assert!(!nasty.contains('>'), "{nasty}");
        let long = "https://".to_string() + &"a".repeat(400);
        let capped = origin_report(&headers(&[("origin", &long)]));
        assert!(
            capped.contains(&"a".repeat(MAX_ECHOED - "https://".len())),
            "kept what fits"
        );
        assert!(!capped.contains(&"a".repeat(MAX_ECHOED)), "and no more");
    }

    #[test]
    fn reads_the_row_a_button_was_on() {
        assert_eq!(row_id(&Bytes::from("id=42")), Some(42));
        assert_eq!(row_id(&Bytes::from("id=42&id=7")), Some(42));
        for bad in ["", "id=", "id=ada", "id=1.5", "id=9999999999999999999999"] {
            assert_eq!(row_id(&Bytes::from(bad)), None, "{bad:?}");
        }
    }
}
