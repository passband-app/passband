//! The routes: the signup form, the form post, the public waitlist post, the
//! two login hops, Google's callback, and liveness. The operator's half of the
//! waitlist (the dashboard and its two buttons) lives next door in
//! [`crate::admin`].
//!
//! THE CONSOLE HOP is the second thing that walks through Google here, and it is
//! deliberately the smaller half. Google forbids wildcard redirect URIs, so a
//! tenant console at `https://<label>.<base>` cannot run OAuth itself; it links
//! to `GET /console/auth?tenant=<label>` here, this service proves who is signed
//! in, and the "ticket" handed back is an ordinary PAIRING CODE minted through
//! the warden. The daemon claims it into a device token like any other device.
//! No new crypto, no new trust relationship, and revocation, audit, one-shot and
//! TTL are all the ones already shipped.
//!
//! THE APP HOP is the third, and it is the console hop with its one input taken
//! away. `GET /app/auth` accepts nothing: the native app has no label to send
//! (its user knows their address, not their tenant record) and no console to be
//! returned to. So the mailbox Google names is looked up in REVERSE to find the
//! tenant it owns, the same warden mints the same kind of pairing code, and the
//! page at the end carries a `passband://pair` deep link instead of a redirect
//! to a console. It exists so that somebody who already has a mailbox never
//! touches an invite code again: invites provision tenants, and this flow is for
//! people whose tenant already exists.
//!
//! THE FIRST APP HOP AFTER A SIGNUP ASKS ONE QUESTION INSTEAD OF GOING TO
//! GOOGLE. A signup that finishes leaves a signed handoff cookie (see
//! [`cookie::HandoffClaim`]): one-shot, two hours, bound to this host and to
//! `/app`, naming the tenant row and the address it was set up with. When the
//! newly installed app opens `/app/auth` in that browser, the page asks
//! whether to continue as that mailbox, and the person confirms with a
//! same-origin press (`POST /app/handoff`) before the nonce is spent and the
//! same pairing page comes back. "Use a different account" is the ordinary
//! Google sign-in. Anything else about the cookie (absent, forged, expired,
//! already spent, a tenant that is no longer that row) falls through to Google
//! as if it had never been sent: the handoff is a shortcut, never a new way to
//! be refused.
//!
//! THE AGENT HOP is the fourth, and it is the app hop run on somebody else's
//! behalf. WorkOS AuthKit is the OAuth authorization server agents use to reach
//! a tenant's `/mcp`, in "Standalone Connect" mode: it runs the OAuth dance with
//! the agent and sends the person's browser HERE to log in, with one opaque
//! `external_auth_id`. `GET /agent/auth` takes that and nothing else, runs the
//! app hop's identity-only Google round trip, finds the tenant from the mailbox
//! Google names, shows a confirmation page of our own (the link can be mailed to
//! a victim, so the person is asked in plain words before anything is granted),
//! and only on `POST /agent/confirm` tells WorkOS who it was (see
//! [`crate::workos`]), sending the browser on to the URL WorkOS answers with. A
//! Google account with no mailbox here is told so after Google, and WorkOS is
//! never called for it.
//!
//! WHY THE REVERSE LOOKUP IS NOT AN ORACLE, which is the question the console
//! hop's design raises: its key is an address GOOGLE VERIFIED on this request,
//! so the only mailbox anybody can ask about is the one they just proved they
//! hold. `/console/auth` had to be careful because a stranger picks the label;
//! here nobody picks anything, so the app hop can afford to say plainly that a
//! signed-in account has no mailbox, where the console hop cannot.
//!
//! THE REDIRECT IS CONSTRUCTED, NEVER ECHOED. There is no return-URL parameter
//! on `/console/auth`, so there is no open redirect to find: the destination is
//! this deployment's own base domain plus a label this crate validated. See
//! [`crate::pages::console_callback_url`].
//!
//! THE CONSOLE HOP ANSWERS EVERY WELL-FORMED LABEL THE SAME WAY: a 302 to
//! Google. It does NOT look the tenant up first, and that is a deliberate
//! reversal of this file's other rule (check everything before Google). Looking
//! it up meant a real address got a redirect and an unprovisioned one got a
//! page, which is a directory of which hosted addresses exist, answerable by
//! anybody, one label at a time. The only thing that shapes the answer now is
//! whether the label could BE a label: a malformed one is a `400` and tells a
//! stranger nothing they did not type themselves.
//!
//! WHAT PAYS FOR THAT is the callback: the mailbox check there refuses "the
//! wrong Google account" and "no such tenant" with one page and one status, so
//! walking the label space costs a full consent per guess and still learns
//! nothing. A person who mistypes their own address spends one Google screen,
//! which is the price of not running an address oracle.
//!
//! REFUSALS ON THE CONSOLE PATH ARE UNIFORM. A tenant that does not exist, a
//! tenant that is not active, and a Google account that is not the one that owns
//! the mailbox all produce one page, because anything that told them apart would
//! answer "which addresses are real" and "who owns this one" to anybody who
//! asked. They are also CONSOLE pages: a person who was signing in to a mailbox
//! they already own is never handed the signup form (see
//! [`crate::pages::console_problem`]).
//!
//! THE SHAPE OF THE FLOW, and why it is split where it is:
//!
//! 1. `POST /signup` validates everything that can be validated BEFORE a human
//!    is sent to Google: the invite, the label, and whether the label is free
//!    in the cluster. A user who has already approved a Google consent screen
//!    and is then told their address was taken has spent something they cannot
//!    get back.
//! 2. Nothing is spent at that point either. The invite is RESERVED, not
//!    consumed; the tenant is not created. A signup abandoned at Google leaves
//!    no trace but an expired session and a reservation that lapses with it.
//! 3. `GET /oauth/callback` is where the irreversible things happen, in this
//!    order: exchange, CREATE the tenant (learning its recipient), seal to that
//!    recipient, INSTALL the credential, record, consume the invite. The invite
//!    is spent LAST so that a failure anywhere above leaves the user able to try
//!    again with the code they were given, and every one of those failures hands
//!    the reservation back so the retry does not have to wait it out.
//!
//! THE RESERVATION IS WHAT MAKES "ONE CODE, ONE TENANT" TRUE. Checking the code
//! at step 1 and spending it at step 3 leaves minutes in between, and one code
//! posted from N tabs used to pass N checks and provision N tenants, with only
//! the last consume losing. The hold is taken in the same statement that checks
//! availability, so the second tab is refused at the door; it names the session
//! holding it, so only that session can spend or release it; and it expires with
//! the session, so an abandoned signup costs the code nothing.
//!
//! PROVISIONING IS TWO CALLS under wire v2, and the gap between them is a state
//! a user can land in: the warden has minted this tenant's age identity and is
//! holding it `pending`, and the credential never arrived. That is retriable
//! rather than broken, so the page says so, the invite stays unspent, and a
//! retry with the SAME address and the SAME Google account walks back through
//! call 1 to the SAME recipient. `POST /signup` therefore lets a pending label
//! through its availability check; the warden is the thing that decides whether
//! the mailbox coming back is the one that reserved it.
//!
//! PRIVACY, again because this is the file where it would slip: the invite
//! code, its hash, the authorization code, `state`, the PKCE verifier, the
//! session id, the pairing code, and both tokens never reach a log line. The
//! label does; the mailbox address does not (it is the user's identity, and
//! this service's logs are not the place for a list of customers' addresses).
//! A WAITLIST ADDRESS DOES NOT EITHER, and it is the stricter case: whoever
//! submitted it is not a customer and has consented to nothing, so the route
//! that takes it logs whether a row was created and nothing more.

use std::time::Instant;

use axum::{
    body::Bytes,
    extract::{RawQuery, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::alert;
use crate::config::OUTBOUND_TIMEOUT;
use crate::cookie::{self, SessionClaim};
use crate::invites;
use crate::labels;
use crate::oauth::{self, Flow, GoogleEndpoints, Identity, Provider};
use crate::pages;
use crate::posthog::HostedIdentity;
use crate::seal;
use crate::sessions::{self, InsertError, Purpose, SessionKind};
use crate::share;
use crate::state::ControlState;
use crate::store::{GmailStep, StoreError};
use crate::warden::WardenError;

/// Ceiling on the signup form body. The largest legitimate one is two short
/// fields.
pub const MAX_BODY: usize = 8 * 1024;

/// Ceiling on either submitted field before it is even normalized. A label is
/// at most 30 characters and a code is 19; this is slack, and it exists so that
/// a megabyte of "label" is not run through Unicode case folding.
const MAX_FIELD: usize = 128;

/// Ceiling on an authorization code. Google's run around 250 characters;
/// Microsoft's (Entra work and school accounts especially) run past 1,000, and
/// a 512 ceiling refuses every Outlook signup with the generic "could not be
/// verified" page. 4096 is slack for both, and still small enough
/// that nothing large reaches the token exchange.
const MAX_CODE: usize = 4096;

/// The longest address anybody may submit, RFC 5321's limit. It is read one
/// character OVER this so that too long arrives too long and is REFUSED: a
/// truncated address is a well-formed address belonging to somebody else, and
/// silently mailing an invite there is the one failure mode worth spending a
/// constant on.
pub(crate) const MAX_EMAIL: usize = 254;

/// The longest `hint` `/reconnect` will consider: RFC 3696's 64 + 1 + 255,
/// rounded to the figure everyone quotes. Longer is not an address and is
/// ignored rather than truncated, because a truncated address is a DIFFERENT
/// address.
pub(crate) const MAX_HINT: usize = 320;

/// How much of a submitted name is READ off the wire, which is not how much is
/// kept: the ceiling on what is STORED is
/// [`crate::store::NAME_MAX_CHARS`], applied after the value is normalized.
///
/// THE TWO ARE DIFFERENT ON PURPOSE, and the difference is the bug they were
/// one constant. Cutting the wire value at the storage ceiling spends the
/// budget on whitespace: a name pasted out of a document behind two hundred
/// leading spaces cuts to two hundred spaces, normalizes to nothing, and the
/// person is stored nameless. So the wire read is generous — the body limit on
/// this route is the real bound — and the ceiling is applied to what survives.
const MAX_NAME_READ: usize = 1024;

/// Entropy behind a session id and behind the CSRF `state`. 32 bytes is 43
/// unpadded base64url characters.
const RANDOM_BYTES: usize = 32;

/// What every invite failure says. ONE message for "no such code", "already
/// used", "expired", "held by another signup", "revoked", and "not even shaped
/// like a code", because anything that tells those apart is an oracle for the
/// code space.
const INVITE_REFUSED: &str = "That invite code is not usable.";

/// What a claimed label says, whichever authority reported it. Both this
/// control plane's record and the warden's answer produce it, so a person
/// cannot tell which of the two knows about an address.
const LABEL_TAKEN: &str = "That username is already taken.";

/// What every failure of a pending session says on the callback. Expired,
/// missing, tampered, and state-mismatched are one answer for the same reason.
const SESSION_REFUSED: &str =
    "That signup could not be verified, or it took too long. Start again.";

/// THE ONE ANSWER the console login gives to every identity-shaped refusal: a
/// label that is not a label, a tenant nobody has provisioned, a tenant that is
/// not running, and a Google account that does not own the mailbox.
///
/// One sentence for all four because they are the same question asked four
/// ways. Distinguishing them would hand a stranger a directory of which
/// addresses exist and, worse, a check for whether a given Google account owns
/// one. The copy is written to be actionable ANYWAY: whichever of the four it
/// was, the fix is the same two things.
const CONSOLE_REFUSED_HEADING: &str = "That sign in could not be completed";
const CONSOLE_REFUSED: &str = "Check that you opened this from your own mailbox address, and sign \
     in with the Google account that mailbox belongs to.";

/// [`SESSION_REFUSED`] in the console flow's own words. Same four causes
/// (expired, missing, tampered, state-mismatched) and the same single answer;
/// what changes is that it says SIGN IN rather than sign up, and the page it
/// renders on links back to the console rather than to the signup form.
const CONSOLE_SESSION_REFUSED: &str =
    "That sign in could not be verified, or it took too long. Open your console and sign in again.";

/// THE ONE ANSWER the app login gives when Google came back with a mailbox this
/// deployment does not run a daemon for.
///
/// SPECIFIC, unlike its console counterpart, and safely so: the only way to read
/// it is to have completed a consent AS that Google account, so the only mailbox
/// it can be asked about is the reader's own. There is no directory here to walk
/// and nobody else's address to test. Saying "you have no mailbox with us" to
/// the person who just proved they are that mailbox costs nothing and is the
/// difference between a dead end and knowing to sign up.
const APP_NO_TENANT_HEADING: &str = "No Passband mailbox for that Google account";
const APP_NO_TENANT: &str = "Nothing is set up for the account you signed in with yet. If you \
     have a Passband mailbox on another Google account, sign in with that one. Otherwise, sign up \
     below. When your mailbox is ready, you get a button straight back into the app.";

/// [`CONSOLE_SESSION_REFUSED`] in the app flow's words. Same four causes and the
/// same single answer; what changes is where it sends you, and an app login's
/// only way back is the app that started it.
const APP_SESSION_REFUSED: &str = "That sign in could not be verified, or it took too long. Go back to Passband and sign in \
     again.";

/// [`CONSOLE_SESSION_REFUSED`] in the reconnect flow's words. The way back is
/// the link they arrived by, which is the only one this page can name: a
/// reconnect does not learn its label until Google answers.
const RECONNECT_SESSION_REFUSED: &str = "That reconnection could not be verified, or it took too long. Nothing changed. Open the \
     reconnect link again and approve access with the Google account your mailbox reads.";

/// [`APP_NO_TENANT`] in the reconnect flow's words, and not an oracle for the
/// same reason: the person reading it has just proved to Google that they own
/// this mailbox, so it tells them nothing about anyone else's.
const RECONNECT_NO_TENANT_HEADING: &str = "No Passband mailbox for that Google account";
const RECONNECT_NO_TENANT: &str = "Nothing is set up for the account you approved. If your Passband mailbox reads a \
     different Google account, start again and pick that one.";

/// What a reconnect or calendar consent gets when the link named a Google
/// account (`hint`) and a DIFFERENT one consented. Names NEITHER address: the
/// link is attacker-craftable, so echoing the hint would be reflecting a
/// stranger's text, and echoing the consenting account would tell whoever
/// crafted it which account this browser is signed in to.
const WRONG_ACCOUNT_HEADING: &str = "That was a different Google account";
const WRONG_ACCOUNT: &str = "That was a different Google account than this Passband mailbox. Go back to the app \
     and try again.";

/// What a calendar consent gets when Google's answer did not include calendar:
/// the person unticked it. Calendar is optional, so this is an outcome and not
/// an error, and NOTHING was installed: their mailbox's credential is the one it
/// was before they clicked.
const CALENDAR_NOT_GRANTED_HEADING: &str = "Calendar was not connected";
const CALENDAR_NOT_GRANTED: &str = "Google did not include calendar access, so nothing about your Passband mailbox \
     changed. To connect your calendar, start again from Passband and leave the calendar \
     boxes checked.";
/// [`CONSOLE_SESSION_REFUSED`] in the agent flow's words. The way back is the
/// agent that started it: this service has no link to offer, because the only
/// way into an agent login is AuthKit sending the browser here.
const AGENT_SESSION_REFUSED: &str = "That sign in could not be verified, or it took too long. Nothing was connected. \
     Go back to your agent and connect again.";

/// THE ONE ANSWER the agent login gives when Google came back with a mailbox
/// this deployment does not run a daemon for. Specific, like the app login's
/// [`APP_NO_TENANT`], and safe for the same reason: it is only ever rendered
/// after Google has authenticated the reader as that account, so the only
/// mailbox it can answer about is their own. Nothing is sent to WorkOS on this
/// path, so the agent gets no token and learns only that the login did not
/// finish.
const AGENT_NO_TENANT_HEADING: &str = "No Passband mailbox for that Google account";
const AGENT_NO_TENANT: &str = "This Google account has no Passband mailbox, so nothing was connected. \
     If your mailbox is on another Google account, go back to your agent, connect again, \
     and pick that account.";

/// What a calendar consent gets when the mailbox it came back for does not
/// have the `calendar` hidden feature yet. Shown only after Google has
/// authenticated the reader as that mailbox, so it is about their own.
/// NOTHING was installed: their mail keeps working as it was.
const CALENDAR_NOT_AVAILABLE_HEADING: &str = "Calendar isn't available yet";
const CALENDAR_NOT_AVAILABLE: &str = "Calendar isn't available for this mailbox yet. Nothing about your Passband \
     mailbox changed.";

/// The longest `external_auth_id` this service will carry. AuthKit's are ULIDs
/// (26 characters) today; this is slack for a format change, and a bound on
/// what a stranger can park in the session table.
const MAX_EXTERNAL_AUTH_ID: usize = 128;

/// The three answers `POST /waitlist` gives. JSON rather than a page: the only
/// client is the site's own form, which shows its own copy in its own voice, so
/// what crosses the wire is a machine reason and never a sentence.
///
/// `{"ok":true}` is the answer to a NEW address and to one already on the list.
/// See [`waitlist`].
const WAITLIST_JOINED: &str = r#"{"ok":true}"#;
const INVALID_EMAIL: &str = r#"{"ok":false,"error":"invalid_email"}"#;
const WAITLIST_UNAVAILABLE: &str = r#"{"ok":false,"error":"unavailable"}"#;

pub async fn healthz() -> &'static str {
    "ok"
}

/// `GET /` — the form, with the invite filled in when the link carried one.
///
/// `?invite=` IS THE EMAILED LINK, and it is a deliberate reversal of this
/// crate's older rule that a code never appears in a URL. The cost is real and
/// unchanged: the query string reaches the edge's access log, the recipient's
/// history, and any proxy between them, and what sits there is a live code
/// until it is redeemed or expires. What buys it is the click: an invite that
/// has to be copied out of an email and pasted into a field loses people who
/// would otherwise have finished. The code is single use, and the trade is
/// deliberate.
///
/// A value that is not shaped like a code renders an EMPTY field rather than
/// itself. It is escaped either way, so this is not what stops a script; it is
/// what stops the page from repeating an arbitrary stranger-supplied string
/// back to whoever was sent the link.
/// Appearance middleware handles `?theme=light|dark`. Any other parameter
/// a link picked up on the way (a mail client's own
/// tracking cruft) is ignored rather than refused: it must not be able to break
/// a signup.
pub async fn signup_form(State(state): State<ControlState>, RawQuery(query): RawQuery) -> Response {
    let invite = param(query.as_deref(), "invite")
        .map(|code| code.chars().take(MAX_FIELD).collect::<String>())
        .filter(|code| invites::is_plausible(code))
        .unwrap_or_default();
    pages::signup_form_with(
        &state.config().base_domain,
        waitlist_url(&state).as_deref(),
        None,
        &invite,
        None,
        state.config().microsoft.is_some(),
    )
}

/// Where the form sends somebody who has no invite code, or `None` on a
/// deployment that has no waitlist to send them to.
///
/// STILL UNCONDITIONAL NOW THAT THE EMAILED LINK PREFILLS THE FIELD. Rendering
/// it only when `?invite=` was absent would look like a tidy improvement and
/// would put back the oracle it was written to avoid: whether the link is on
/// the page would start answering something about the code in the URL. It is on
/// every signup page, prefilled or not, refused or not.
///
/// Read from `config.waitlist` rather than [`ControlState::waitlist`]: that
/// accessor also requires the Resend client, because the paths that MAIL an
/// invite need both. This is a link on a page, and a deployment whose sender is
/// misconfigured should still show the way to the list rather than quietly drop
/// the only route a person without a code has.
fn waitlist_url(state: &ControlState) -> Option<String> {
    state
        .config()
        .waitlist
        .as_ref()
        .map(crate::config::WaitlistConfig::join_url)
}

/// `POST /signup` — validate, open a session, and send the user to Google.
///
/// A GMAIL SIGNUP POSTS TWICE. The first, from the form, is validated and
/// answered with [`pages::google_warning`]; the second, from that page, carries
/// `warned=1`, is validated again from scratch, and goes on to Google. `warned`
/// is not a security check. Outlook goes straight through.
pub async fn signup(
    State(state): State<ControlState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let config = state.config();
    let raw_label = field(&body, "label");
    let raw_invite = field(&body, "invite");
    let raw_provider = field(&body, "provider");
    let warned = field(&body, "warned") == "1";

    // The form is re-rendered on every refusal with both fields echoed, so a
    // person fixes one thing rather than retyping everything. The waitlist link
    // rides along with it, because "that code is not usable" is exactly the
    // moment somebody discovers they do not have a working one.
    let waitlist = waitlist_url(&state);
    // A form that showed no username field is re-rendered without one, so a
    // refused CODE does not suddenly ask for a username too.
    let reject = |error: &str, label: Option<&str>| {
        pages::signup_form_with(
            &config.base_domain,
            waitlist.as_deref(),
            label,
            &raw_invite,
            Some(error),
            config.microsoft.is_some(),
        )
    };

    // NO USERNAME IS THE ORDINARY CASE: the form does not ask for one, and the
    // callback makes one from the mailbox address (see `pick_label`). A typed
    // one only arrives from the form a conflict re-rendered with the field.
    let typed = if raw_label.trim().is_empty() {
        None
    } else {
        match labels::parse(&raw_label) {
            Ok(l) => Some(l),
            Err(e) => return reject(&e.message(), Some(&raw_label)),
        }
    };
    let label = typed.clone().unwrap_or_default();
    let shown = typed.as_deref();
    let Some(provider) = provider_choice(&state, Some(&raw_provider)) else {
        return reject("Outlook signup is not available yet.", shown);
    };

    // The invite is GATED here and held below, once the address is known to be
    // free. Nothing is spent either way, and every failure produces the
    // identical message.
    //
    // Gate first, hold later, so a signup refused for its ADDRESS does not leave
    // a hold on a perfectly good code; and gate at all, so a nonsense code costs
    // a point lookup rather than a round trip to the warden.
    if !invites::is_plausible(&raw_invite) {
        return reject(INVITE_REFUSED, shown);
    }
    let code_hash = invites::hash(&raw_invite);
    let find = async || {
        state
            .store()
            .find_available_invite(&code_hash, chrono::Utc::now())
            .await
    };
    let mut found = find().await;
    // THE HOLD MAY BE THIS BROWSER'S OWN: somebody went to the provider, came
    // Back to read the steps again, and pressed the button a second time. Their
    // earlier attempt is dropped, its code is handed back, and the gate is
    // asked once more. Only for the code that attempt holds: a wrong one typed
    // in another tab must not end a signup that is going fine.
    if let (Ok(None), Some(claim)) = (&found, flow_claim(&state, &headers))
        && matches!(
            state
                .store()
                .invite_held_by(&code_hash, &sessions::fingerprint(&claim.sid))
                .await,
            Ok(true)
        )
        && abandon_signup(&state, &claim.sid, None).await
    {
        found = find().await;
    }
    let found_id = match found {
        Ok(Some(id)) => id,
        Ok(None) => return reject(INVITE_REFUSED, shown),
        Err(e) => {
            tracing::error!(error = %e, "invite lookup failed");
            return reject("Something went wrong on our side. Please try again.", shown);
        }
    };

    if let Some(label) = shown {
        // Two authorities on whether a typed label is free, and both are asked: this
        // control plane's own record, and the warden, which is the one that knows
        // what actually exists in the cluster.
        match state.store().label_exists(label).await {
            Ok(true) => return reject(LABEL_TAKEN, Some("")),
            Ok(false) => {}
            Err(e) => {
                tracing::error!(error = %e, "label lookup failed");
                return reject("Something went wrong on our side. Please try again.", shown);
            }
        }
        match state.warden().status(label).await {
            Ok(None) => {}
            // A PENDING tenant is a half-finished signup, and this is how its owner
            // gets to finish it: the label is let through here and the warden
            // decides at call 1 whether the Google account coming back is the one
            // that reserved it. A stranger who guesses a pending label spends a
            // consent and gets "already taken"; they cannot take it, and their
            // invite is not spent either.
            Ok(Some(s)) if s.is_pending() => {}
            Ok(Some(_)) => return reject(LABEL_TAKEN, Some("")),
            Err(e) => {
                // PRIVACY: the warden error type, never the bearer or the URL.
                tracing::error!(error = %e, "warden availability check failed");
                return reject(
                    "Signup is temporarily unavailable. Please try again in a few minutes.",
                    shown,
                );
            }
        }
    }

    // Everything that can be checked without holding anything has passed, so
    // nobody reads the steps only to be told their code is no good.
    if provider == Provider::Google && !warned {
        log_gmail_count(
            state
                .store()
                .record_gmail_shown(found_id, chrono::Utc::now())
                .await,
        );
        return pages::google_warning(shown, &raw_invite);
    }

    let (sid, csrf_state) = match (random_token(), random_token()) {
        (Ok(a), Ok(b)) => (a, b),
        _ => {
            tracing::error!("the system random source failed");
            return reject("Something went wrong on our side. Please try again.", shown);
        }
    };

    let consent = match endpoints_for(&state, provider)
        .ok_or(oauth::OAuthError::Config("no microsoft app".into()))
        .and_then(|e| oauth::consent_url(&e, csrf_state, Flow::Signup))
    {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "building the consent url failed");
            return reject("Something went wrong on our side. Please try again.", shown);
        }
    };

    // THE HOLD. Atomic with the availability check it repeats, and the last
    // thing that can refuse this signup for its invite code: from here the user
    // is going to Google.
    let holder = sessions::fingerprint(&sid);
    let now = chrono::Utc::now();
    let reserved_until = now + reservation_window();
    let invite_id = match state
        .store()
        .reserve_invite(&code_hash, &holder, now, reserved_until)
        .await
    {
        Ok(Some(id)) => id,
        // Lost the race with another tab, or the code went away between the
        // gate above and here. Same message as every other invite failure.
        Ok(None) => return reject(INVITE_REFUSED, shown),
        Err(e) => {
            tracing::error!(error = %e, "reserving the invite failed");
            return reject("Something went wrong on our side. Please try again.", shown);
        }
    };

    // The guard is taken and dropped by this ONE statement. Holding it across
    // the `if` below would deadlock the moment the arm asked for the session
    // count, because a std `Mutex` is not reentrant.
    let inserted = state.sessions().insert_full(
        sid.clone(),
        SessionKind::Signup { invite_id },
        consent.state,
        consent.pkce_verifier,
        label.clone(),
        None,
        provider,
        Instant::now(),
    );
    if let Err(InsertError::Full) = inserted {
        tracing::warn!(
            sessions = state.live_sessions(),
            "signup session table full"
        );
        // The session that would have held this code does not exist, so the
        // hold is handed back rather than left to lapse on its own.
        release_invite(&state, invite_id, &holder).await;
        return reject(
            "Too many signups are in flight right now. Please try again in a few minutes.",
            shown,
        );
    }

    let claim = SessionClaim {
        sid,
        label: label.clone(),
        invite: Some(invite_id),
        app: false,
        reconnect: false,
        agent: false,
        iat: chrono::Utc::now().timestamp(),
    };
    let cookie_value = cookie::sign(&config.cookie_key, &claim);

    if provider == Provider::Google {
        log_gmail_count(
            state
                .store()
                .record_gmail_step(invite_id, GmailStep::SentToGoogle)
                .await,
        );
    }

    // PRIVACY: the label and a count. Never the session id or the state.
    tracing::info!(label = %label, sessions = state.live_sessions(), "signup started");

    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, consent.url),
            (
                header::SET_COOKIE,
                cookie::set_cookie(&cookie_value, !config.is_insecure()),
            ),
        ],
    )
        .into_response()
}

/// `POST /waitlist` — an address asking to be told when there is room.
///
/// ONE ANSWER FOR A NEW ADDRESS AND FOR ONE ALREADY ON THE LIST. A route that
/// said "you are already on it" is a membership oracle: it answers, to anybody
/// who asks, whether a given person wants hosted Passband. So a fresh row and a
/// swallowed duplicate are the same `200 {"ok":true}`, and the only thing that
/// answers differently is a string that is not an address at all, which tells a
/// stranger nothing they did not type themselves.
///
/// CORS ON EVERY ANSWER, including the refusals. The form is served from the
/// marketing site and posted to this one, so the browser only shows the answer
/// if the header is on it; a 400 without one is a form whose error state is
/// "network failure". `Cache-Control: no-store` because nothing about a
/// submission is cacheable, and `Vary: Origin` because the header depends on
/// who asked. The answers this handler never writes (a 429, a 413) get the
/// same headers from [`waitlist_cors`].
pub async fn waitlist(State(state): State<ControlState>, body: Bytes) -> Response {
    // The route is mounted only when the feature is configured, so this is
    // belt and braces: an answer with no allowed origin would be a public
    // write with no browser telling anybody where it may be posted from.
    let Some((_, waitlist)) = state.waitlist() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let origin = &waitlist.allowed_origin;

    let email = field_capped(&body, "email", MAX_EMAIL + 1);
    if !is_email(&email) {
        return waitlist_answer(origin, StatusCode::BAD_REQUEST, INVALID_EMAIL);
    }

    // TRUNCATED RATHER THAN REFUSED, which is the opposite of the rule one line
    // up, and the difference is what happens to a value that is too long. A
    // truncated address is a well-formed address belonging to somebody else, so
    // it has to be refused; a truncated name is the same person with their name
    // cut short, and refusing a signup over it would lose somebody the list
    // wanted for a field nothing is ever decided on. The truncation itself
    // happens in the store, on the normalized value; this is only the read.
    //
    // MISSING IS FINE AND STAYS FINE. The field is required by the browser and
    // by nothing else: an older cached bundle of the site posts an address
    // alone, and that has to keep landing on the list rather than becoming the
    // one shape of submission that silently fails.
    let name = field_capped(&body, "name", MAX_NAME_READ);

    match state.store().add_user_waiting(&email, Some(&name)).await {
        // PRIVACY: the log gets whether this submission created a row, and
        // nothing else. Never the address, on either branch.
        Ok(created) => {
            tracing::info!(created, "waitlist submission");
            if created {
                // The name as the store saved it, so Slack shows what the
                // admin page shows. Never the address.
                let name = crate::store::normalize_name(&name);
                state.alert(alert::waitlist_joined(
                    &state.config().public_url,
                    name.as_deref(),
                ));
            }
            waitlist_answer(origin, StatusCode::OK, WAITLIST_JOINED)
        }
        Err(e) => {
            tracing::error!(error = %e, "recording a waitlist submission failed");
            waitlist_answer(
                origin,
                StatusCode::INTERNAL_SERVER_ERROR,
                WAITLIST_UNAVAILABLE,
            )
        }
    }
}

/// Middleware: put the CORS headers on EVERYTHING the waitlist route answers,
/// including the answers the handler never gets to write.
///
/// The handler's own three headers cover the answers it produces. They do not
/// cover the 429 from the rate limiter or the 413 from the body limit, and
/// those are exactly the refusals a browser meets: without the header the fetch
/// rejects as a network error and the form cannot tell "slow down" from "we are
/// down". Outermost layer on the sub-router, so it wraps both.
///
/// `insert`, not `append`: the handler sets the same headers on its own path
/// and two copies of `Access-Control-Allow-Origin` are treated as none.
pub async fn waitlist_cors(
    State(state): State<ControlState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut resp = next.run(req).await;
    if let Some((_, waitlist)) = state.waitlist()
        && let Ok(origin) = header::HeaderValue::from_str(&waitlist.allowed_origin)
    {
        let headers = resp.headers_mut();
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(header::VARY, header::HeaderValue::from_static("origin"));
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
    }
    resp
}

/// `OPTIONS /waitlist` — the preflight.
///
/// The site posts `application/x-www-form-urlencoded`, which is a CORS SIMPLE
/// request and never preflighted. This exists so that stays a fact about today's
/// form rather than a load-bearing one: a content type or a header added on the
/// site later turns the post into a preflighted request, and without this route
/// that change would be a 405 nobody could see from the Rust side.
pub async fn waitlist_preflight(State(state): State<ControlState>) -> Response {
    let Some((_, waitlist)) = state.waitlist() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        StatusCode::NO_CONTENT,
        [
            (
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                waitlist.allowed_origin.clone(),
            ),
            (header::ACCESS_CONTROL_ALLOW_METHODS, "POST".to_string()),
            (
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                "content-type".to_string(),
            ),
            (header::VARY, "origin".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
    )
        .into_response()
}

/// `GET /console/auth?tenant=<label>` — the console login hop.
///
/// THE ONE THING CHECKED HERE IS SHAPE. This route deliberately does NOT ask
/// whether the tenant exists, because the answer would be visible from outside:
/// a real address would get a 302 and an unprovisioned one a page, and that
/// difference is a directory of every hosted mailbox, one guess at a time. A
/// well-formed label goes to Google whether or not anybody owns it, and the
/// callback refuses "not your mailbox" and "no such mailbox" with one page.
///
/// The cost is a consent screen spent by somebody who mistyped their own
/// address. The alternative was answering "does ada exist" to anybody who asked,
/// so this is the trade taken.
///
/// NO RETURN URL, and no parameter that could become one. The only thing this
/// route accepts is a label, and the only place it can send anybody is that
/// label's own console under this deployment's own base domain.
pub async fn console_auth(
    State(state): State<ControlState>,
    RawQuery(query): RawQuery,
) -> Response {
    let config = state.config();
    let raw_label = param(query.as_deref(), "tenant").unwrap_or_default();
    // Bounded before it is case-folded, exactly as the form field is: a
    // megabyte of "tenant" is not run through Unicode.
    let raw_label: String = raw_label.chars().take(MAX_FIELD).collect();

    // SHAPE ONLY, and the validator's own messages are dropped: they are useful
    // on the signup form, where the person is choosing the label, and here they
    // would say which rule a guess broke. A label nobody has provisioned is NOT
    // refused here at all; it goes to Google like any other and is refused on
    // the way back, so this route cannot be asked which addresses exist.
    let Ok(label) = labels::parse(&raw_label) else {
        return console_refused();
    };
    let Some(provider) = provider_choice(&state, param(query.as_deref(), "provider").as_deref())
    else {
        return console_refused();
    };

    let (sid, csrf_state) = match (random_token(), random_token()) {
        (Ok(a), Ok(b)) => (a, b),
        _ => {
            tracing::error!("the system random source failed");
            return console_unavailable();
        }
    };

    let consent = match endpoints_for(&state, provider)
        .ok_or(oauth::OAuthError::Config("no microsoft app".into()))
        .and_then(|e| oauth::consent_url(&e, csrf_state, Flow::Console))
    {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "building the console consent url failed");
            return console_unavailable();
        }
    };

    let inserted = state.sessions().insert_full(
        sid.clone(),
        SessionKind::Console,
        consent.state,
        consent.pkce_verifier,
        label.clone(),
        None,
        provider,
        Instant::now(),
    );
    if let Err(InsertError::Full) = inserted {
        tracing::warn!(sessions = state.live_sessions(), "session table full");
        return console_unavailable();
    }

    let claim = SessionClaim {
        sid,
        label: label.clone(),
        // A console login spends nothing, and the callback holds this against
        // the session's own kind: a cookie that claimed an invite here would be
        // refused as a mismatch.
        invite: None,
        app: false,
        reconnect: false,
        agent: false,
        iat: chrono::Utc::now().timestamp(),
    };
    let cookie_value = cookie::sign(&config.cookie_key, &claim);

    // PRIVACY: the label and a count. Never the session id, the state, or which
    // mailbox owns the label.
    tracing::info!(label = %label, sessions = state.live_sessions(), "console login started");

    (
        StatusCode::FOUND,
        [
            (header::LOCATION, consent.url),
            (
                header::SET_COOKIE,
                cookie::set_cookie(&cookie_value, !config.is_insecure()),
            ),
        ],
    )
        .into_response()
}

/// `GET /app/auth` — the app login hop.
///
/// THE CONSOLE HOP WITH ITS INPUT REMOVED. `/console/auth` needs a label because
/// a tenant console is a per-label web page that has to be returned to; the app
/// is one app for every mailbox, so there is nothing for a caller to name and
/// this route accepts no identity input. The appearance middleware accepts
/// `?theme=light|dark` for the return page. Which tenant this was for is DISCOVERED
/// from the mailbox Google names, on the way back.
///
/// THAT MAKES IT THE SAFER OF THE TWO, not the looser one. `/console/auth` had
/// to answer every well-formed label identically to avoid becoming a directory
/// of which addresses exist; this route takes no label, so there is no question
/// to answer and nothing to walk. The reverse lookup on the way back is keyed by
/// a Google-verified address, which means the only mailbox anybody can ask about
/// is the one they just proved they hold.
///
/// NO RETURN URL, and no parameter that could become one, exactly as next door.
/// The only place it can send anybody is a `passband://` link built from this
/// deployment's own base domain.
///
/// RIGHT AFTER A SIGNUP, ONE QUESTION INSTEAD OF GOOGLE. The browser that just
/// finished a signup holds a handoff cookie naming the tenant it created. A
/// valid, unspent one for a tenant that is still exactly that tenant is
/// answered with a page asking "continue as {mailbox}?" (see
/// [`app_handoff_offer`]). Nothing is minted or spent here: that is
/// [`app_handoff`], on the page's same-origin POST. The page's other link is
/// this route with `skip_handoff=1`, which is the ordinary Google sign-in for
/// that one request. It leaves the cookie where it is: this is a GET that any
/// site can send a browser to, so it must not be a way to wipe a handoff, and
/// the cookie ends with the browser session or its two hours anyway.
///
/// The handoff wins over `?provider=`, because it names the tenant just made
/// whichever company that mailbox is at, and the page names the mailbox so a
/// person who meant another account can take the other link. A cookie that
/// cannot be used goes on to Google below, unchanged, and is cleared.
pub async fn app_auth(
    State(state): State<ControlState>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let secure = !state.config().is_insecure();
    let query = query.as_deref();
    let presented = if param(query, "skip_handoff").as_deref() == Some("1") {
        false
    } else {
        match usable_handoff(&state, &headers).await {
            Handoff::Usable(claim) => return app_handoff_offer(&state, &claim, query),
            Handoff::Unusable => true,
            Handoff::Absent => false,
        }
    };
    let resp = app_auth_at_google(&state, query);
    if presented {
        with_cleared_handoff(resp, secure)
    } else {
        resp
    }
}

/// What [`usable_handoff`] made of the request's handoff cookie.
enum Handoff {
    /// No cookie. Google, as always.
    Absent,
    /// A cookie that cannot be used, for whatever reason. Google, and the
    /// cookie is cleared so it is not presented again.
    Unusable,
    /// Valid, unspent, and naming a tenant that is still exactly that tenant.
    Usable(cookie::HandoffClaim),
}

/// The raw handoff cookie on a request, if there is one.
fn handoff_cookie_value(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(cookie::handoff_from_header)
}

/// Whether the handoff a finished signup left in this browser can be offered.
///
/// THREE CHECKS, every failure the same [`Handoff::Unusable`], a store that
/// will not answer included: the MAC and window ([`cookie::verify_handoff`]);
/// the tenant row the claim names is still active at that label for that
/// address (one query, so a label purged and signed up again is a different
/// row and never matches); and the nonce is not spent yet. The handoff is a
/// shortcut, never a new way to be refused.
///
/// PRIVACY: the label and an outcome. Never the nonce, the address, or the
/// cookie value.
async fn usable_handoff(state: &ControlState, headers: &HeaderMap) -> Handoff {
    let Some(value) = handoff_cookie_value(headers) else {
        return Handoff::Absent;
    };
    let Some(claim) = cookie::verify_handoff(
        &state.config().cookie_key,
        value,
        chrono::Utc::now().timestamp(),
    ) else {
        tracing::info!("app login handoff did not verify; on to Google");
        return Handoff::Unusable;
    };
    let label = &claim.label;

    match state
        .store()
        .handoff_tenant_is_live(claim.tid, label, &claim.email)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            tracing::info!(label = %label, "app login handoff names no live tenant; on to Google");
            return Handoff::Unusable;
        }
        Err(e) => {
            tracing::error!(error = %e, label = %label, "app login handoff tenant lookup failed; on to Google");
            return Handoff::Unusable;
        }
    }

    match state.store().handoff_spent(&claim.nonce).await {
        Ok(false) => Handoff::Usable(claim),
        Ok(true) => {
            tracing::info!(label = %label, "app login handoff already spent; on to Google");
            Handoff::Unusable
        }
        Err(e) => {
            tracing::error!(error = %e, label = %label, "app login handoff spend check failed; on to Google");
            Handoff::Unusable
        }
    }
}

/// The page that offers the handoff: the mailbox by name, a Continue button
/// that POSTs to [`app_handoff`] with a token only this page carries, and the
/// ordinary Google sign-in as the other choice. Mints nothing and spends
/// nothing, so a page elsewhere that sends somebody here has caused one page
/// view.
fn app_handoff_offer(
    state: &ControlState,
    claim: &cookie::HandoffClaim,
    query: Option<&str>,
) -> Response {
    let csrf = cookie::handoff_csrf(&state.config().cookie_key, &claim.nonce);
    tracing::info!(label = %claim.label, "app login handoff offered");
    no_store(pages::app_handoff_confirm(
        &claim.email,
        &csrf,
        &other_account_href(query),
    ))
}

/// The "use a different account" link: this route, told to ignore the
/// handoff, keeping the two parameters it honours. Built from fixed strings
/// only; nothing the caller sent is echoed into it.
fn other_account_href(query: Option<&str>) -> String {
    let mut href = String::from("/app/auth?skip_handoff=1");
    if param(query, "provider").as_deref() == Some("microsoft") {
        href.push_str("&provider=microsoft");
    }
    match param(query, "theme").as_deref() {
        Some("light") => href.push_str("&theme=light"),
        Some("dark") => href.push_str("&theme=dark"),
        _ => {}
    }
    href
}

/// `POST /app/handoff` — the Continue button on [`app_handoff_offer`]'s page.
///
/// THE ONLY PLACE A HANDOFF IS SPENT, and only on a request that is plainly
/// that page's own press: the origin is this deployment
/// ([`crate::admin::same_origin`]), the cookie is a usable handoff (and
/// `SameSite=Lax` keeps it off any cross-site POST to begin with), and the
/// form carries the token derived from that cookie's nonce. Then the nonce is
/// spent in the store, which is the one-shot check across every control task,
/// and only then does the warden mint.
///
/// Every refusal is a 303 back to `/app/auth`, which shows the page again or,
/// for a handoff that is gone, goes on to Google. Never an error page of its
/// own.
pub async fn app_handoff(
    State(state): State<ControlState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !crate::admin::same_origin(&state, &headers) {
        tracing::warn!(outcome = "origin_refused", "app login handoff refused");
        return back_to_app_auth();
    }
    let Handoff::Usable(claim) = usable_handoff(&state, &headers).await else {
        return back_to_app_auth();
    };
    let label = &claim.label;
    if !cookie::handoff_csrf_ok(
        &state.config().cookie_key,
        &claim.nonce,
        &field(&body, "csrf"),
    ) {
        tracing::warn!(outcome = "csrf_refused", label = %label, "app login handoff refused");
        return back_to_app_auth();
    }

    match state.store().spend_handoff(&claim.nonce, label).await {
        Ok(true) => {}
        Ok(false) => {
            tracing::info!(label = %label, "app login handoff already spent");
            return back_to_app_auth();
        }
        Err(e) => {
            tracing::error!(error = %e, label = %label, "spending the app login handoff failed");
            return back_to_app_auth();
        }
    }

    let resp = finish_app_login(&state, label, &claim.email, "app login via handoff").await;
    with_cleared_handoff(resp, !state.config().is_insecure())
}

/// Where every refused handoff press goes: back to the app login, which
/// decides afresh between the offer and Google.
fn back_to_app_auth() -> Response {
    (StatusCode::SEE_OTHER, [(header::LOCATION, "/app/auth")]).into_response()
}

/// Attach the handoff-clearing header to a response.
fn with_cleared_handoff(mut resp: Response, secure: bool) -> Response {
    if let Ok(value) = header::HeaderValue::from_str(&cookie::clear_handoff_cookie(secure)) {
        resp.headers_mut().append(header::SET_COOKIE, value);
    }
    resp
}

/// The app login's trip to Google: the whole of `/app/auth` before the handoff
/// existed, and still what every request without a usable one gets.
fn app_auth_at_google(state: &ControlState, query: Option<&str>) -> Response {
    let config = state.config();
    let Some(provider) = provider_choice(state, param(query, "provider").as_deref()) else {
        return app_unavailable();
    };

    let (sid, csrf_state) = match (random_token(), random_token()) {
        (Ok(a), Ok(b)) => (a, b),
        _ => {
            tracing::error!("the system random source failed");
            return app_unavailable();
        }
    };

    // Flow::Console: identity alone, online, no refresh token. An app login asks
    // Google exactly what a console login asks, because it is the same question.
    let consent = match endpoints_for(state, provider)
        .ok_or(oauth::OAuthError::Config("no microsoft app".into()))
        .and_then(|e| oauth::consent_url(&e, csrf_state, Flow::Console))
    {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "building the app consent url failed");
            return app_unavailable();
        }
    };

    let inserted = state.sessions().insert_full(
        sid.clone(),
        SessionKind::App,
        consent.state,
        consent.pkce_verifier,
        // EMPTY, and it stays empty: this flow does not know which tenant it is
        // for until Google answers. The callback holds the cookie's copy of this
        // against the session's, so an empty label is a fact both sides agree on
        // rather than a value one of them made up.
        String::new(),
        None,
        provider,
        Instant::now(),
    );
    if let Err(InsertError::Full) = inserted {
        tracing::warn!(sessions = state.live_sessions(), "session table full");
        return app_unavailable();
    }

    let claim = SessionClaim {
        sid,
        label: String::new(),
        // An app login spends nothing, like a console login.
        invite: None,
        // The one thing that tells the two apart from the cookie alone, and it
        // decides nothing but the wording of a refusal. See `SessionClaim::app`.
        app: true,
        reconnect: false,
        agent: false,
        iat: chrono::Utc::now().timestamp(),
    };
    let cookie_value = cookie::sign(&config.cookie_key, &claim);

    // PRIVACY: a count and nothing else. There is not even a label on this path,
    // and the mailbox is not known yet.
    tracing::info!(sessions = state.live_sessions(), "app login started");

    (
        StatusCode::FOUND,
        [
            (header::LOCATION, consent.url),
            (
                header::SET_COOKIE,
                cookie::set_cookie(&cookie_value, !config.is_insecure()),
            ),
        ],
    )
        .into_response()
}

/// `GET /reconnect` — start a fresh Gmail grant for a mailbox that already has
/// a tenant.
///
/// NAMES NO TENANT, exactly like [`app_auth`], and for a stronger reason. An app
/// login that let you name a tenant would be an oracle; a reconnect that let you
/// name one would be an oracle AND a way to aim a credential you legitimately
/// own at a mailbox you do not. The only mailbox this flow will ever install to
/// is the one Google names on the way back.
///
/// TWO OPTIONAL PARAMETERS, neither of which can pick a tenant:
/// - `calendar=1` asks for Google Calendar too ([`Flow::Calendar`]). Any other
///   value is a plain reconnect.
/// - `hint=<address>` is the account the daemon's link was made for. It
///   becomes Google's `login_hint` and is held in the server-side session as a
///   GUARD: a consent from a different account installs nothing. It is
///   attacker-controlled input like everything in a URL, which is why it is
///   shape-checked here, never written into a page, never logged, and never
///   used to look anything up. A hint that is not one bare address is ignored.
///
/// Both are kept SERVER SIDE in the session, so a session started as calendar
/// can only finish as calendar and the browser cannot swap the hint.
///
/// WHY THIS EXISTS: a refresh token can stop working while everything else is
/// healthy — revoked by the user, or expired because the consent screen is still
/// in Testing, where Google expires them after seven days. The daemon cannot ask
/// for a new one: it holds a sealed credential and has no way to run a consent
/// flow. Before this route the only repair was an operator running `squelchd
/// auth` inside the tenant's pod, which does not scale past the people who have
/// a shell on the cluster.
pub async fn reconnect_start(
    State(state): State<ControlState>,
    RawQuery(query): RawQuery,
) -> Response {
    let config = state.config();
    let query = query.as_deref();
    let purpose = match param(query, "calendar").as_deref() {
        Some("1") => Purpose::Calendar,
        _ => Purpose::Reconnect,
    };
    let hint = param(query, "hint").and_then(|h| login_hint(&h));
    let Some(provider) = provider_choice(&state, param(query, "provider").as_deref()) else {
        return reconnect_unavailable();
    };
    // An Outlook consent already carries calendar, so there is no separate
    // calendar grant to start, and a hint (a Google address) means nothing
    // to Microsoft.
    if provider == Provider::Microsoft && purpose == Purpose::Calendar {
        return pages::console_problem(
            StatusCode::OK,
            "Calendar is not available",
            "Outlook calendar is not available in Passband yet.",
        );
    }
    let hint = hint.filter(|_| provider == Provider::Google);

    let (sid, csrf_state) = match (random_token(), random_token()) {
        (Ok(a), Ok(b)) => (a, b),
        _ => {
            tracing::error!("the system random source failed");
            return reconnect_unavailable();
        }
    };

    // Flow::Reconnect: signup's scopes, offline, and prompt=consent. The last of
    // those is what makes this worth doing at all — without it Google recognises
    // a returning user and can answer with no refresh token, which is the exact
    // thing being replaced.
    let flow = match purpose {
        Purpose::Reconnect => Flow::Reconnect,
        Purpose::Calendar => Flow::Calendar,
    };
    let consent = match endpoints_for(&state, provider)
        .ok_or(oauth::OAuthError::Config("no microsoft app".into()))
        .and_then(|e| oauth::consent_url_with_hint(&e, csrf_state, flow, hint.as_deref()))
    {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "building the reconnect consent url failed");
            return reconnect_unavailable();
        }
    };

    let inserted = state.sessions().insert_full(
        sid.clone(),
        SessionKind::Reconnect { purpose },
        consent.state,
        consent.pkce_verifier,
        // EMPTY and it stays empty, as on an app login: this flow does not know
        // which tenant it is for until Google answers, so an empty label is a
        // fact both sides agree on rather than a value one of them made up.
        String::new(),
        hint.clone(),
        provider,
        Instant::now(),
    );
    if let Err(InsertError::Full) = inserted {
        tracing::warn!(sessions = state.live_sessions(), "session table full");
        return reconnect_unavailable();
    }

    let claim = SessionClaim {
        sid,
        label: String::new(),
        // A reconnect spends no invite: the tenant was paid for once already.
        invite: None,
        app: false,
        // Refusal copy only. See `SessionClaim::reconnect`.
        reconnect: true,
        agent: false,
        iat: chrono::Utc::now().timestamp(),
    };
    let cookie_value = cookie::sign(&config.cookie_key, &claim);

    // PRIVACY: a count, the purpose, and WHETHER a hint came: never the hint.
    // No label exists on this path and the mailbox is not known yet.
    tracing::info!(
        sessions = state.live_sessions(),
        purpose = purpose.as_db(),
        hinted = hint.is_some(),
        "reconnect started"
    );

    (
        StatusCode::FOUND,
        [
            (header::LOCATION, consent.url),
            (
                header::SET_COOKIE,
                cookie::set_cookie(&cookie_value, !config.is_insecure()),
            ),
        ],
    )
        .into_response()
}

/// What a reconnect gets when THIS service could not do its job. Says "try
/// again", which is true, rather than "check who you are", which would not be.
fn reconnect_unavailable() -> Response {
    pages::console_problem(
        StatusCode::BAD_GATEWAY,
        "Reconnecting is unavailable right now",
        "Nothing changed. Please try again in a few minutes.",
    )
}

/// What a reconnect gets when GOOGLE would not complete the grant.
fn reconnect_refused() -> Response {
    pages::console_problem(
        StatusCode::BAD_REQUEST,
        "That reconnection could not be completed",
        "Nothing changed. Start again, and approve access with the Google account your mailbox reads.",
    )
}

/// `GET /agent/auth?external_auth_id=<id>` — the agent login hop, and the
/// Login URI configured in the WorkOS dashboard.
///
/// THE APP HOP WITH ONE OPAQUE INPUT. AuthKit sends the browser here holding an
/// `external_auth_id`, and that is the only thing this route reads (the
/// crate-wide appearance layer still honours `?theme=`, which colours a page
/// and does nothing else). No return URL, no tenant, no address: where the
/// browser goes at the end is whatever WorkOS answers the completion call with,
/// checked, and never anything a caller put in this URL.
///
/// THE ID IS OPAQUE TO US. It is shape-checked so that it can be carried and
/// sent safely, parked server-side in the session (see
/// [`SessionKind::Agent`]), and sent to WorkOS and nowhere else. It is never
/// logged, never rendered, and never put in the cookie.
///
/// NOT AN ORACLE, BY CONSTRUCTION. Every well-formed id gets the same 302 to
/// Google; nothing is looked up before Google has authenticated somebody, so
/// "does this mailbox exist" is a question only its owner can ask (I8 in the
/// contract this was built to).
///
/// Mounted only when WorkOS is configured; the check below is belt and braces.
pub async fn agent_auth(State(state): State<ControlState>, RawQuery(query): RawQuery) -> Response {
    let config = state.config();
    if state.workos().is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }

    // SHAPE BEFORE ANYTHING ELSE, and one page for every way it can be wrong:
    // missing, empty, too long, or carrying anything but ASCII letters, digits,
    // `-` and `_`. It is about to sit in the session table and go into a JSON
    // body at WorkOS, so it is held to a shape that cannot do anything in
    // either. The `take` bounds the work done on a megabyte of query before the
    // length check refuses it.
    let external_auth_id: String = param(query.as_deref(), "external_auth_id")
        .unwrap_or_default()
        .chars()
        .take(MAX_EXTERNAL_AUTH_ID + 1)
        .collect();
    if !is_external_auth_id(&external_auth_id) {
        // PRIVACY: that it was refused, never what was presented.
        tracing::info!("agent login refused: malformed external_auth_id");
        return agent_refused();
    }
    let Some(provider) = provider_choice(&state, param(query.as_deref(), "provider").as_deref())
    else {
        return agent_refused();
    };

    let (sid, csrf_state) = match (random_token(), random_token()) {
        (Ok(a), Ok(b)) => (a, b),
        _ => {
            tracing::error!("the system random source failed");
            return agent_unavailable();
        }
    };

    // Flow::Console: identity alone, online, no refresh token. Connecting an
    // agent asks Google exactly what an app login asks, because it is the same
    // question: who is this. What the agent may then read is decided by the
    // token AuthKit issues, never by a Google grant.
    let consent = match endpoints_for(&state, provider)
        .ok_or(oauth::OAuthError::Config("no microsoft app".into()))
        .and_then(|e| oauth::consent_url(&e, csrf_state, Flow::Console))
    {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "building the agent consent url failed");
            return agent_unavailable();
        }
    };

    let inserted = state.sessions().insert_full(
        sid.clone(),
        SessionKind::Agent { external_auth_id },
        consent.state,
        consent.pkce_verifier,
        // EMPTY, as on an app login: the tenant is found from the mailbox
        // Google names on the way back.
        String::new(),
        None,
        provider,
        Instant::now(),
    );
    if let Err(InsertError::Full) = inserted {
        tracing::warn!(sessions = state.live_sessions(), "session table full");
        return agent_unavailable();
    }

    let claim = SessionClaim {
        sid,
        label: String::new(),
        invite: None,
        app: false,
        reconnect: false,
        // A marker for refusal copy, and NOT the id. See `SessionClaim::agent`.
        agent: true,
        iat: chrono::Utc::now().timestamp(),
    };
    let cookie_value = cookie::sign(&config.cookie_key, &claim);

    // PRIVACY: a count and nothing else. Never the external_auth_id.
    tracing::info!(sessions = state.live_sessions(), "agent login started");

    (
        StatusCode::FOUND,
        [
            (header::LOCATION, consent.url),
            (
                header::SET_COOKIE,
                cookie::set_cookie(&cookie_value, !config.is_insecure()),
            ),
        ],
    )
        .into_response()
}

/// The shape of an `external_auth_id`: 1 to [`MAX_EXTERNAL_AUTH_ID`] ASCII
/// letters, digits, `-` or `_`. AuthKit's are ULIDs; this admits those and any
/// URL-safe token format it might move to, and nothing that could restructure
/// a JSON body, a header, or a log line.
fn is_external_auth_id(id: &str) -> bool {
    (1..=MAX_EXTERNAL_AUTH_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What an agent login gets when the request could not be one, or Google would
/// not say who it was: the door's shape refusal and the callback's identity
/// refusal are one page, because neither is anything to explain.
fn agent_refused() -> Response {
    pages::console_problem(
        StatusCode::BAD_REQUEST,
        "That sign in could not be completed",
        "Nothing was connected. Go back to your agent and connect again, using the Google \
         account your Passband mailbox belongs to.",
    )
}

/// What an agent login gets when THIS service, or WorkOS behind it, could not
/// do its job. Says "try again", which is true, rather than "check who you
/// are", which would not be. ONE page for every WorkOS failure (unreachable,
/// slow, refused, unreadable, or answering with a URL we will not follow), and
/// nothing WorkOS said is on it.
fn agent_unavailable() -> Response {
    pages::console_problem(
        StatusCode::BAD_GATEWAY,
        "Connecting is unavailable right now",
        "Nothing was connected. Please try again in a few minutes.",
    )
}

/// `GET /oauth/callback` — Google's redirect target.
pub async fn oauth_callback(
    State(state): State<ControlState>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let config = state.config();
    let secure = !config.is_insecure();
    // Every terminal answer from here clears the cookie: a finished or refused
    // signup must not leave a session riding on the browser.
    let done = |resp: Response| with_cleared_cookie(resp, secure);

    let query = query.as_deref();
    let returned_state = param(query, "state").unwrap_or_default();
    let code = param(query, "code");

    // A refusal at Google is an outcome, not a failure. It is reported before
    // the session is touched so that "I changed my mind" does not also read as
    // a broken signup.
    if let Some(error) = param(query, "error") {
        tracing::info!(oauth_error = %sanitize_error(&error), "consent not granted");
        // Their code is handed back now, because the cookie that could do it
        // on a retry is cleared below. Only for the attempt this answer is for:
        // `state` has to match, so a crafted link releases nothing.
        if let Some(claim) = flow_claim(&state, &headers) {
            abandon_signup(&state, &claim.sid, Some(&returned_state)).await;
        }
        return done(pages::problem(
            StatusCode::OK,
            "Google access was not granted",
            "Nothing was set up.",
        ));
    }

    let claim = flow_claim(&state, &headers);

    // Cookie missing, cookie forged, session expired, session already spent,
    // and `state` mismatched all end here with one message. Nothing about which
    // it was reaches the page or the log.
    let Some(claim) = claim else {
        // No cookie, so no way to know which flow this was. The signup wording
        // is the fallback because a callback with no cookie at all is very
        // nearly always a stale bookmark of the flow that has one.
        return done(refused_session());
    };
    // WHICH FLOW THIS IS, for the refusals below. Taken from the cookie only
    // while the cookie is all there is; once the session is in hand it is the
    // authority, here as everywhere else.
    let claimed_voice = Voice::from_cookie(&claim);

    // THE ONE LOOK BEFORE THE TAKE, and it only ever DECLINES to take.
    //
    // Every session this callback can finish is taken first and checked after,
    // and that order is unchanged: one-shot is what makes a replayed code
    // inert. But the agent flow's two post-Google kinds are never finished
    // here, and the browser holding their cookie can land here innocently: the
    // confirmation is reached through a 303 FROM this URL, so a refresh, or Back
    // then Forward, re-asks for `/oauth/callback?code=...&state=...` with the
    // NEW cookie. Taking first would destroy a verified, parked identity for
    // nothing. So those two kinds are recognised by a non-consuming peek and
    // answered without touching the table: a parked confirmation is sent back
    // to its own page (Google's stale code is ignored, never exchanged), and
    // one being completed, or already completed or failed, gets the refusal.
    //
    // Not a weakening for anything else: a session of any other kind gets
    // `None` here and goes on to the take exactly as before, and nothing this
    // branch does reaches Google, the warden, or WorkOS.
    let parked = state
        .sessions()
        .peek(&claim.sid, Instant::now())
        .and_then(|s| match s.kind {
            SessionKind::AgentConfirm { .. } => Some(true),
            SessionKind::AgentDone { .. }
            | SessionKind::AgentInFlight
            | SessionKind::AgentFailed { .. } => Some(false),
            _ => None,
        });
    match parked {
        Some(true) => {
            tracing::info!(
                outcome = "stale_callback",
                "agent callback re-requested; back to the confirmation"
            );
            return to_agent_confirm();
        }
        Some(false) => {
            tracing::info!(
                outcome = "stale_callback",
                "agent callback re-requested after completion"
            );
            return agent_session_refused();
        }
        None => {}
    }

    // Bound in its own statement so the session lock is released before
    // anything below can want it again.
    let session = state.sessions().take(&claim.sid, Instant::now());
    let Some(session) = session else {
        // Nothing to hand back: an expired session's hold expired with it, and a
        // replay is finding a session that already spent or released its code.
        return done(refused_session_for(&state, claimed_voice));
    };
    let voice = Voice::from_session(&session.kind, &session.label);

    // From here the session is gone but a signup's invite is still held, so
    // every exit hands the code back. The holder is recomputed from the session
    // id the cookie carried, which `take` has just proved names a live session.
    // Neither login holds anything, so `release` is a no-op on those branches
    // and the exits below do not have to know which flow they are on.
    let holder = sessions::fingerprint(&claim.sid);
    let held_invite = session.kind.invite_id();
    // AN ASYNC CLOSURE, because the store is async and a dozen exits below
    // would otherwise each spell the same `if let` out. Every call site AWAITS
    // it: a `release()` whose future is dropped hands nothing back, and the
    // code sits held until the session window lapses.
    let release = async || {
        if let Some(id) = held_invite {
            release_invite(&state, id, &holder).await;
        }
    };

    if !squelch_httpauth::ct_eq(returned_state.as_bytes(), session.state.as_bytes()) {
        tracing::warn!("callback state mismatch");
        release().await;
        return done(refused_session_for(&state, voice));
    }
    // The cookie and the server-side session must agree, on the label AND on
    // which flow this is. The session is the authority; this catches a cookie
    // signed by this key for a DIFFERENT session, which is the one forgery a
    // valid MAC cannot rule out on its own. An app session's label is empty on
    // both sides, so this holds it to being empty rather than exempting it.
    if claim.label != session.label || claim.invite != held_invite || claimed_voice != voice {
        tracing::warn!("callback cookie does not match its session");
        release().await;
        return done(refused_session_for(&state, voice));
    }
    let Some(code) = code.filter(|c| is_code(c)) else {
        // The LENGTH only: the code itself is a credential until it is spent.
        tracing::warn!(
            code_len = param(query, "code").map(|c| c.len()),
            "callback code missing or not code-shaped"
        );
        release().await;
        return done(refused_session_for(&state, voice));
    };

    let label = session.label;
    let provider = session.provider;

    // THE FORK. Both logins share everything above (state, cookie, one-shot
    // session, code shape) and nothing below: they provision nothing, seal
    // nothing, and spend no invite. Matched rather than tested, so the signup
    // half below holds an invite id the type system produced instead of one it
    // was told to assume, and so a fourth kind cannot be added without landing
    // here.
    let invite_id = match session.kind {
        SessionKind::Signup { invite_id } => invite_id,
        SessionKind::Console => {
            return done(
                console_login(&state, &label, code, session.pkce_verifier, provider).await,
            );
        }
        SessionKind::App => {
            return done(app_login(&state, code, session.pkce_verifier, provider).await);
        }
        // RECONNECT forks here with the two logins rather than continuing into
        // the signup half, even though it is a GRANT like signup is. What it
        // shares with signup is the exchange; what it must not share is
        // everything after — no label was chosen, no invite is held, no tenant
        // is created, and the mailbox it acts on is not known until Google
        // answers.
        SessionKind::Reconnect { purpose } => {
            return done(
                reconnect_install(
                    &state,
                    code,
                    session.pkce_verifier,
                    purpose,
                    session.login_hint.as_deref(),
                    provider,
                )
                .await,
            );
        }
        // The AGENT login forks with the app login it is built on: identity
        // only, nothing provisioned, no invite. The `external_auth_id` it
        // hands on comes out of the SESSION, which is the only place it lives.
        // THE CONFIRMATION PAGE is the one answer from this callback that
        // SETS a cookie rather than clearing it: it hands the browser a fresh
        // flow cookie for the session it just parked.
        SessionKind::Agent { external_auth_id } => {
            return match agent_login(
                &state,
                code,
                session.pkce_verifier,
                external_auth_id,
                provider,
            )
            .await
            {
                Ok(page) => page,
                Err(refusal) => done(refusal),
            };
        }
        // A CONFIRMATION (or a completed one) is answered by
        // `/agent/confirm` and never by a Google callback. The peek above
        // turns both away before the take, so reaching here means one was
        // written between the peek and the take under a sid this cookie
        // names, which a 256-bit random id makes a non-event; refused all the
        // same.
        SessionKind::AgentConfirm { .. }
        | SessionKind::AgentDone { .. }
        | SessionKind::AgentInFlight
        | SessionKind::AgentFailed { .. } => {
            tracing::warn!(
                outcome = "kind_refused",
                "a confirmation came back as a callback"
            );
            return done(refused_session_for(&state, voice));
        }
    };

    if provider == Provider::Google {
        log_gmail_count(
            state
                .store()
                .record_gmail_step(invite_id, GmailStep::Approved)
                .await,
        );
    }

    // ---- from here on, the irreversible half ----

    let Some(signup_endpoints) = endpoints_for(&state, provider) else {
        release().await;
        return done(internal_problem());
    };
    let grant =
        match oauth::exchange_code(&signup_endpoints, code, session.pkce_verifier, Flow::Signup)
            .await
        {
            Ok(g) => g,
            // A PARTIAL CONSENT is its own answer, and the only exchange failure a
            // user can act on: Google's screen lets the boxes be unchecked one by
            // one, and the person who unchecked one is the person reading this page.
            // ONE page for whichever box it was: naming the missing scope would say
            // nothing they cannot see on Google's screen and would put a third
            // wording of the same instruction in front of them.
            //
            // Nothing has been provisioned at this point, so the retry is clean.
            Err(oauth::OAuthError::Scope) => {
                tracing::info!("consent granted only part of the scope set");
                release().await;
                return done(partial_consent_problem());
            }
            Err(e) => {
                // The error type only. Its `Display` is written to carry no code,
                // no secret, and no provider body.
                tracing::warn!(error = %e, "token exchange failed");
                release().await;
                return done(pages::problem(
                    StatusCode::BAD_GATEWAY,
                    &format!("{} did not complete the sign in", provider.account_name()),
                    &format!(
                        "Nothing was set up. Start again and approve the {} permission.",
                        provider.mailbox_name()
                    ),
                ));
            }
        };

    // One mailbox, one daemon. Checked before anything is provisioned, and
    // enforced again by a unique index when the tenant row is written.
    //
    // ACROSS COMPANIES: the address is the mailbox's, so an Outlook signup for
    // an address a Gmail tenant already has is the same mailbox twice. For
    // Outlook the address is the one mail ARRIVES at (see
    // `oauth::outlook_mailbox`), never Microsoft's sign-in label, which can
    // be anybody's Gmail address.
    match state
        .store()
        .active_tenant_and_provider_for_email(&grant.account_email)
        .await
    {
        Ok(Some((existing, existing_provider))) => {
            tracing::info!(label = %existing, "signup refused: mailbox already has a tenant");
            release().await;
            let existing_provider = Provider::from_tenant_value(&existing_provider);
            let (heading, body) =
                if provider == Provider::Google && existing_provider == Provider::Google {
                    (
                        "That Google account already has a mailbox".to_string(),
                        "Open Passband and sign in with this account instead.".to_string(),
                    )
                } else {
                    (
                        "That mailbox is already set up".to_string(),
                        format!(
                            "A Passband mailbox is already set up for {} ({}). Open Passband and \
                         sign in with {} instead.",
                            grant.account_email,
                            existing_provider.mailbox_name(),
                            existing_provider.mailbox_name(),
                        ),
                    )
                };
            return done(pages::problem(StatusCode::CONFLICT, &heading, &body));
        }
        Ok(None) => {}
        Err(e) => {
            tracing::error!(error = %e, "tenant lookup failed");
            release().await;
            return done(internal_problem());
        }
    }
    // One Microsoft account, one Outlook mailbox, whatever address it is
    // reached at today.
    if let Some(ms_id) = grant.microsoft_id.as_deref() {
        match state.store().active_outlook_tenant_for_ms_id(ms_id).await {
            Ok(Some(existing)) => {
                tracing::info!(label = %existing, "signup refused: microsoft account already has a tenant");
                release().await;
                return done(pages::problem(
                    StatusCode::CONFLICT,
                    "That Microsoft account already has a mailbox",
                    "Open Passband and sign in with Outlook instead.",
                ));
            }
            Ok(None) => {}
            Err(e) => {
                tracing::error!(error = %e, "tenant lookup failed");
                release().await;
                return done(internal_problem());
            }
        }
    }

    // CALL 1. The warden mints this tenant's age identity, keeps it, and hands
    // back only the public half. Nothing is encrypted yet and no credential
    // exists on the far side: what this creates is a reservation, tied to this
    // mailbox, that only this mailbox can complete.
    //
    // THE LABEL IS SETTLED HERE, not on the form. With nothing typed, each of
    // `labels::candidates` for this mailbox is tried in turn until the warden
    // takes one: it is the authority on what is free, and it hands a PENDING
    // label back to the mailbox that reserved it, so a retried half-finished
    // signup lands where it left off. Only when every candidate is taken does
    // the person see a username field, on the form re-rendered for it.
    let typed = !label.is_empty();
    let candidates = if typed {
        vec![label]
    } else {
        labels::candidates(&grant.account_email, &config.cookie_key)
    };
    let mut picked = None;
    for candidate in candidates {
        if !typed {
            match state.store().label_exists(&candidate).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(e) => {
                    tracing::error!(error = %e, "label lookup failed");
                    release().await;
                    return done(internal_problem());
                }
            }
        }
        match state
            .warden()
            .create_tenant(&candidate, &grant.account_email, provider.tenant_value())
            .await
        {
            Ok(c) => {
                picked = Some((candidate, c));
                break;
            }
            Err(WardenError::LabelTaken) if !typed => continue,
            Err(WardenError::LabelTaken) => {
                release().await;
                return done(pages::problem(
                    StatusCode::CONFLICT,
                    "That username was just taken",
                    "Someone claimed it while you were signing in. Pick another one. Your invite code has not been used.",
                ));
            }
            Err(e) => {
                // PRIVACY: the error type and the label. Never the recipient, the
                // bearer, or anything the warden said verbatim.
                tracing::error!(error = %e, label = %candidate, "creating the tenant failed");
                release().await;
                return done(pages::problem(
                    StatusCode::BAD_GATEWAY,
                    "Your mailbox could not be set up",
                    "Nothing was set up and your invite code has not been used. Try again in a few minutes.",
                ));
            }
        }
    }
    let Some((label, created)) = picked else {
        // The conflict: every name this address suggests is somebody else's.
        tracing::info!("signup needs a typed username: every candidate is taken");
        release().await;
        return done(pages::signup_form_with(
            &config.base_domain,
            waitlist_url(&state).as_deref(),
            Some(""),
            "",
            Some(
                "Every username we tried for your mailbox is taken. Your invite code has not been used.",
            ),
            config.microsoft.is_some(),
        ));
    };

    // The ONE moment a plaintext refresh token exists on this machine ends
    // here. From this line on there is only ciphertext, and it is readable by
    // exactly one identity: the one the warden just minted for THIS tenant.
    let ciphertext = match seal::seal_credentials(
        &created.recipient,
        &grant.account_email,
        &grant.token,
    ) {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, label = %label, "sealing the credential failed");
            release().await;
            // NOT `internal_problem`: call 1 has reserved the address, so
            // "nothing was set up" would be false. It is not the retriable page
            // either, because a warden that answered with an unusable key will
            // answer with the same one on the retry (the recipient for a pending
            // label is stable by contract), and promising "we will finish the
            // job" would send someone round a loop.
            return done(pages::problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Something went wrong on our side",
                "Nothing was set up and your invite code has not been used. Start again, and get in touch if it happens twice.",
            ));
        }
    };
    drop(grant.token);

    // THE LLM KEYS — triage and assistant — when this deployment fronts a
    // Bifrost gateway: minted here, between call 1 and call 2, so the keys are
    // installed before the workload is applied and the pod is born with them
    // instead of being rolled onto them.
    //
    // FAIL-SOFT, deliberately, and unlike everything around it: triage is not
    // mail custody. A Bifrost outage must cost a tenant its LLM keys — which
    // `squelch-control llm mint` backfills — and never the signup itself, so
    // every failure in this block is one loud line and a shrug. The two mints
    // fail independently: a gateway that refuses one key still gets the other
    // minted and installed, and the single warden PUT carries whichever
    // succeeded. The key VALUES exist only inside this block; the ids are
    // recorded once the tenant row exists below, and until then they ride in
    // `vk_id` / `assistant_vk_id`.
    let mut vk_id: Option<String> = None;
    let mut assistant_vk_id: Option<String> = None;
    if let Some((bifrost, llm)) = state.bifrost() {
        // The ids are kept EVEN IF the install below fails, so the record can
        // name the keys a revoke or a re-mint must find.
        let triage_value = match bifrost.mint_virtual_key(&label, llm.budget_usd).await {
            Ok(vk) => {
                // THE SIGNUP ALLOWANCE: one more month's limit on the first
                // window only. The first-run backfill triages up to a month of
                // mail in a new mailbox's first days, and at ~3 cents a message
                // a busy inbox spends the whole monthly
                // budget on it and then sits with triage dark until the window
                // resets. That bill is onboarding, not the person's usage. It
                // rides the gateway's one-cycle override, so it ends by itself
                // at the first reset. Signup only: `llm mint` is a reset and
                // `llm topup` is the operator's own call. The budget poller
                // (`crate::budget_topup`) keeps this allowance and adds its
                // one top-up on top of it if the first window still runs out.
                //
                // Fail-soft like the mint: a key without the allowance is a
                // tenant on the ordinary limit, which `llm topup --usd` fixes
                // later. An error can also mean the write landed and only the
                // read-back failed; a second top-up replaces, never stacks, so
                // the operator's fix is safe either way.
                if let Err(e) = bifrost.top_up_key(&vk.id, llm.budget_usd).await {
                    tracing::error!(
                        error = %e,
                        label = %label,
                        vk_id = %vk.id,
                        usd = llm.budget_usd,
                        "SIGNUP ALLOWANCE NOT CONFIRMED: this tenant's first month may be on the ordinary limit; `squelch-control llm topup <label> --usd <usd>` grants it by hand"
                    );
                }
                vk_id = Some(vk.id);
                Some(vk.value)
            }
            Err(e) => {
                tracing::error!(
                    error = %e,
                    label = %label,
                    "LLM KEY NOT MINTED: this tenant will run without a triage key until `squelch-control llm mint` backfills it"
                );
                None
            }
        };
        let assistant_value = match bifrost
            .mint_assistant_key(&label, &llm.assistant_models, llm.assistant_budget_usd)
            .await
        {
            Ok(vk) => {
                assistant_vk_id = Some(vk.id);
                Some(vk.value)
            }
            Err(e) => {
                tracing::error!(
                    error = %e,
                    label = %label,
                    "ASSISTANT KEY NOT MINTED: this tenant will run without an assistant key until `squelch-control llm mint` backfills it"
                );
                None
            }
        };
        if (triage_value.is_some() || assistant_value.is_some())
            && let Err(e) = state
                .warden()
                .put_llm_key(&label, triage_value.as_deref(), assistant_value.as_deref())
                .await
        {
            tracing::error!(
                error = %e,
                label = %label,
                vk_id = vk_id.as_deref().unwrap_or_default(),
                assistant_vk_id = assistant_vk_id.as_deref().unwrap_or_default(),
                "LLM KEYS NOT INSTALLED: minted but the warden did not take them; run `squelch-control llm mint` to replace them (which prints the old ids to revoke)"
            );
        }
    }

    // THE SHARE TOKEN, in the same window and for the same reason the LLM keys
    // are here: installed BEFORE call 2, so the workload's first render carries
    // its hash and the tenant is never rolled a second time to pick it up. A
    // tenant that had to wait for an operator before it could share is a tenant
    // that never shares, and the person who just arrived through an invite is
    // exactly the one most likely to send another.
    //
    // FAIL-SOFT, like the block above: every way this can go wrong leaves a
    // mailbox that works and cannot share, which is precisely the state every
    // tenant provisioned before this line was written is in, and
    // `squelch-control share mint` is the answer to all of them.
    //
    // Gated on the invite feature being configured at all, because that is what
    // `POST /tenant/invite` itself is gated on: a deployment with no invite
    // policy would be installing a credential for a door that answers 503.
    let mut share_token_hash: Option<String> = None;
    if state.config().waitlist.is_some() {
        match share::mint() {
            Ok(minted) => {
                match state
                    .warden()
                    .put_share_token(&label, Some(&minted.token))
                    .await
                {
                    // THE HASH IS KEPT ONLY IF THE POD TOOK THE TOKEN. Recorded
                    // without that, the store would believe in a credential no
                    // daemon holds; the tenant would still not share, and the
                    // row would say it could.
                    Ok(()) => share_token_hash = Some(minted.token_hash),
                    Err(e) => tracing::error!(
                        error = %e,
                        label = %label,
                        "SHARE TOKEN NOT INSTALLED: this tenant cannot invite anybody until `squelch-control share mint` backfills it"
                    ),
                }
            }
            // Never the token, and never a prefix of it.
            Err(_) => tracing::error!(
                label = %label,
                "SHARE TOKEN NOT MINTED: the system random source failed; `squelch-control share mint` backfills it"
            ),
        }
    }

    // CALL 2. The credential is installed and the workload applied. A failure
    // here leaves the pending tenant standing, which is the retriable state the
    // page below describes: no credential was written, no invite was spent, and
    // the same address is still reserved for this mailbox.
    //
    // The warden answers with a pairing code, and the success page no longer
    // shows it: the app pairs through /app/auth, on the handoff this signup
    // leaves behind. The code is
    // one-shot and lapses after the daemon's pairing TTL. A route that installs
    // the credential WITHOUT minting one, like reconnect_credentials, is the
    // real fix and is a warden API change (tracked separately).
    match state.warden().put_credentials(&label, &ciphertext).await {
        Ok(_) => {}
        Err(WardenError::AlreadyProvisioned) => {
            release().await;
            log_orphaned_vks(&label, vk_id.as_deref(), assistant_vk_id.as_deref());
            state.alert(alert::signup_already_provisioned(
                &label,
                vk_id.as_deref(),
                assistant_vk_id.as_deref(),
            ));
            return done(pages::problem(
                StatusCode::CONFLICT,
                "That mailbox is already set up",
                "Nothing was changed and your invite code has not been used. Try signing in from Passband, and if it does not find your mailbox, get in touch.",
            ));
        }
        Err(e) => {
            tracing::warn!(error = %e, label = %label, "tenant created but the credential was not installed; the signup is retriable");
            // The page tells this user to start again with the SAME code, so the
            // hold has to go back now rather than in ten minutes.
            release().await;
            log_orphaned_vks(&label, vk_id.as_deref(), assistant_vk_id.as_deref());
            state.alert(alert::signup_incomplete(
                &label,
                &e.to_string(),
                vk_id.as_deref(),
                assistant_vk_id.as_deref(),
            ));
            return done(incomplete_problem());
        }
    };

    // The record, and the last enforcement of both unique constraints. NO
    // RELEASE on this path: the mailbox is running in the cluster, so the code
    // must not go back on the shelf for somebody to spend on a second one. It
    // stays held, unspent, until an operator sorts the row out.
    if let Err(e) = state
        .store()
        .insert_tenant_for(
            &label,
            &grant.account_email,
            provider.tenant_value(),
            grant.microsoft_id.as_deref(),
        )
        .await
    {
        // The daemon is running in the cluster but this control plane could not
        // record it, so it will not be visible to `tenants list` and the label
        // will look free here. Loud, with the label, because a human has to go
        // clean it up.
        tracing::error!(
            error = %e,
            label = %label,
            "PROVISIONED BUT NOT RECORDED: the tenant is running in the cluster and has no control-plane row"
        );
        log_orphaned_vks(&label, vk_id.as_deref(), assistant_vk_id.as_deref());
        state.alert(alert::signup_not_recorded(
            &label,
            vk_id.as_deref(),
            assistant_vk_id.as_deref(),
        ));
        let detail = match e {
            StoreError::LabelTaken | StoreError::AccountTaken => {
                "That username or account was claimed while you were signing in. Get in touch and we will sort it out."
            }
            _ => {
                "Your mailbox was set up but we could not finish recording it. Get in touch and we will sort it out."
            }
        };
        return done(pages::problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Something went wrong at the last step",
            detail,
        ));
    }

    // The vk ids join the row they were minted for, now that the row exists.
    // Fail-soft like the rest of the LLM block: a record that did not land
    // costs `llm revoke` its pointer, not the user their mailbox.
    if let Some(id) = &vk_id {
        match state.store().set_tenant_vk(&label, id).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::error!(label = %label, vk_id = %id, "VK NOT RECORDED: the tenant row vanished under it")
            }
            Err(e) => {
                tracing::error!(error = %e, label = %label, vk_id = %id, "VK NOT RECORDED: revoke or re-mint by this id by hand")
            }
        }
    }
    if let Some(id) = &assistant_vk_id {
        match state.store().set_tenant_assistant_vk(&label, id).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::error!(label = %label, assistant_vk_id = %id, "ASSISTANT VK NOT RECORDED: the tenant row vanished under it")
            }
            Err(e) => {
                tracing::error!(error = %e, label = %label, assistant_vk_id = %id, "ASSISTANT VK NOT RECORDED: revoke or re-mint by this id by hand")
            }
        }
    }

    // And the share token's hash joins the row, on the same terms: a record that
    // did not land costs this tenant the button until an operator backfills it,
    // never the user their mailbox.
    if let Some(hash) = &share_token_hash {
        match state.store().set_tenant_share_token(&label, hash).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::error!(label = %label, "SHARE TOKEN NOT RECORDED: the tenant row vanished under it")
            }
            Err(e) => {
                tracing::error!(error = %e, label = %label, "SHARE TOKEN NOT RECORDED: run `squelch-control share mint` to replace it")
            }
        }
    }

    // LAST: spend the invite, which this session has held since the form was
    // posted. That hold is what makes this consume unfailable: the code cannot
    // have been spent by anyone else, and only a hold that lapsed AND was taken
    // by another session could refuse it. A failure is therefore a broken
    // invariant, logged at error and never shown: the tenant exists, and telling
    // the user their mailbox did not get made would be a lie.
    if let Err(e) = state
        .store()
        .consume_invite(invite_id, &label, &holder)
        .await
    {
        tracing::error!(error = %e, label = %label, "tenant provisioned but the invite was not consumed");
    }

    // THE FUNNEL ROW, and the last thing on this path that is allowed to fail.
    // A mailbox exists, the code is spent, and the person is looking at the
    // download; a database that will not take a row about it is a reporting
    // problem, not their problem, so this logs loudly and costs them nothing.
    //
    // AFTER THE CONSUME, and that ordering is free rather than load-bearing:
    // consuming moves neither `users.invite_id` (which keeps naming the code,
    // spent or not) nor the invite row itself (spending updates it, and only a
    // CLI revoke deletes it), so the pointer this resolves on is the same
    // pointer either way. The other direction matters more: if a lapsed hold
    // ever made the consume fail, the pointer would miss here and the CLI-door
    // arm would still record this person by the Google account they signed up
    // with, which is the outcome worth having.
    //
    match state
        .store()
        .record_signup(invite_id, &grant.account_email, &label, chrono::Utc::now())
        .await
    {
        Ok(record) => {
            // PRIVACY: the row id and the label, which are handles. The address
            // is in scope on this line and does not go in it, and neither does
            // the analytics id, which must never be logged beside one.
            tracing::info!(user_id = record.user_id, label = %label, "signup recorded on the funnel");
            // Name this person in PostHog, under the id the app adopts when it
            // pairs. Detached: analytics never makes a signup wait.
            if let Some(posthog) = state.posthog() {
                posthog.identify_detached(
                    record.user_id,
                    HostedIdentity {
                        analytics_id: record.analytics_id,
                        email: record.account_email,
                        name: record.name,
                    },
                );
            }
        }
        Err(e) => {
            tracing::error!(
                error = %e,
                label = %label,
                "PROVISIONED BUT NOT ON THE FUNNEL: the mailbox exists and no users row records it"
            );
        }
    }

    log_gmail_count(match provider {
        Provider::Google => {
            state
                .store()
                .record_gmail_step(invite_id, GmailStep::SignedUp)
                .await
        }
        Provider::Microsoft => state.store().record_gmail_to_outlook(invite_id).await,
    });

    tracing::info!(label = %label, "tenant provisioned");
    state.alert(alert::signup_provisioned(&label));

    // No pairing code on this page: the app pairs through /app/auth, which is
    // also where the analytics id joins the app. What this page leaves behind
    // is the HANDOFF, so that the first /app/auth from this browser can offer
    // to continue as this mailbox instead of sending the person back to Google
    // minutes after they were there. See `cookie::HandoffClaim` for the model.
    //
    // Bound to the tenant ROW as recorded, re-read here rather than assumed:
    // without a row id there is nothing to bind to, and no handoff is simply
    // an app login through Google, which is what every signup before this got.
    let mut resp = done(pages::success(&config.tenant_url(&label)));
    let handle = match state.store().active_tenant_handle(&label).await {
        Ok(handle) => handle,
        Err(e) => {
            tracing::error!(error = %e, label = %label, "tenant lookup for the app login handoff failed; no handoff");
            None
        }
    };
    match (handle, random_token()) {
        (Some((tid, email)), Ok(nonce)) => {
            let claim = cookie::HandoffClaim::new(
                tid,
                &label,
                &email,
                nonce,
                chrono::Utc::now().timestamp(),
            );
            let value = cookie::set_handoff_cookie(
                &cookie::sign_handoff(&config.cookie_key, &claim),
                !config.is_insecure(),
            );
            if let Ok(value) = header::HeaderValue::from_str(&value) {
                resp.headers_mut().append(header::SET_COOKIE, value);
            }
        }
        (None, _) => {}
        (_, Err(_)) => {
            tracing::error!(label = %label, "the system random source failed; no app login handoff")
        }
    }
    resp
}

/// The console login's half of the callback: prove who is signed in, hold it
/// against who owns the mailbox, and hand the browser a pairing code for that
/// tenant's own console.
///
/// THE ORDER MATTERS. The mailbox is DISCOVERED from Google (never taken from
/// anything the browser sent) and then compared, constant time, against what
/// this control plane's store says owns the label. Only after that does anything
/// reach the warden, so a stranger who guesses a real label cannot make a
/// pairing code exist, let alone see one.
///
/// The tenant is looked up again HERE rather than carried in the session: a
/// tenant torn down while somebody was at Google must not be signed in to on the
/// strength of a ten-minute-old row.
async fn console_login(
    state: &ControlState,
    label: &str,
    code: String,
    pkce_verifier: String,
    provider: Provider,
) -> Response {
    let Some(login_endpoints) = endpoints_for(state, provider) else {
        return console_refused();
    };
    // Identity only, and the function that does it hands back a mailbox rather
    // than a token: there is no credential on this path for anything downstream
    // to hold.
    let identity = match oauth::verify_login(&login_endpoints, code, pkce_verifier).await {
        Ok(identity) => identity,
        Err(e) => {
            // PRIVACY: the error type, which is written to carry no code, no
            // token, and no provider body.
            tracing::info!(error = %e, label = %label, "console login did not complete at Google");
            return console_refused();
        }
    };

    let owner = match state.store().active_tenant_owner(label).await {
        Ok(Some(owner)) => owner,
        // Provisioned and then torn down while the user was at Google, or a
        // label that never existed and only reached here because nothing before
        // this point could tell the difference either.
        Ok(None) => return console_refused(),
        Err(e) => {
            tracing::error!(error = %e, "console tenant lookup failed");
            return console_unavailable();
        }
    };

    // BOTH SIDES normalized the way the store normalizes on insert, so a
    // capitalized Google answer is the same mailbox rather than a stranger. The
    // stored side is folded too even though every row is written folded: this is
    // the comparison that decides whether somebody gets into a mailbox, and it
    // must not turn on a column's history. `ct_eq` for the compare itself.
    //
    // WITHIN ONE COMPANY ONLY, and a Microsoft login by account id alone: see
    // `tenant_for_login`, which this is the label-first twin of.
    let owns = match &identity.microsoft_id {
        Some(id) => {
            owner.provider == "outlook"
                && owner
                    .ms_account_id
                    .as_deref()
                    .is_some_and(|stored| squelch_httpauth::ct_eq(stored.as_bytes(), id.as_bytes()))
        }
        None => {
            let presented = identity.email.trim().to_lowercase();
            let stored = owner.account_email.trim().to_lowercase();
            owner.provider == "gmail"
                && squelch_httpauth::ct_eq(presented.as_bytes(), stored.as_bytes())
        }
    };
    if !owns {
        // PRIVACY: the label, never either address. That somebody signed in with
        // the wrong Google account is not a reason to write a list of mailboxes
        // into a log.
        tracing::info!(label = %label, "console login refused: not the mailbox owner");
        return console_refused();
    }

    // THE TICKET. An ordinary pairing code for an ordinary device, one-shot and
    // ten minutes, which the tenant's own daemon will claim into a device token.
    let pairing = match state.warden().pair(label).await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(error = %e, label = %label, "minting the console pairing code failed");
            return console_unavailable();
        }
    };

    // PRIVACY: never the code, which is live for ten minutes and is the whole
    // credential.
    tracing::info!(label = %label, "console login complete");

    // CONSTRUCTED, not echoed: this deployment's base domain, the validated
    // label, and the validated code, percent-encoded.
    let destination =
        pages::console_callback_url(&state.config().tenant_url(label), &pairing.pair_code);
    let Ok(location) = header::HeaderValue::from_str(&destination) else {
        // Unreachable with a validated label and an encoded code; a refusal
        // rather than a panic, because the alternative is a 500 on the one route
        // whose failure locks somebody out of their own console.
        tracing::error!(label = %label, "the console redirect would not fit in a header");
        return console_unavailable();
    };

    (
        StatusCode::FOUND,
        [
            (header::LOCATION, location),
            // The URL in that header carries a live pairing code. Nothing may
            // cache it, and it must not ride out as a referer.
            (
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-store, no-cache"),
            ),
            (
                header::REFERRER_POLICY,
                header::HeaderValue::from_static("no-referrer"),
            ),
        ],
    )
        .into_response()
}

/// The app login's half of the callback: prove who is signed in, find the tenant
/// THAT MAILBOX owns, and hand the browser a deep link the app can take.
///
/// THE LOOKUP RUNS THE OTHER WAY from the console login's, and that is the whole
/// difference between the two. A console login is told a label and asks whether
/// the Google account owns it; an app login is told nothing and asks which label
/// the Google account owns. Same table, same `active` requirement, same
/// one-mailbox-one-daemon rule that [`crate::store::Store::insert_tenant`]
/// enforces on the way in, so the answer is at most one label.
///
/// Reversing it removes the oracle rather than adding one. The key is an address
/// Google vouched for on this request, so nobody can ask this question about a
/// mailbox they do not hold, and there is no label space to walk: `/app/auth`
/// takes no input at all.
///
/// Nothing is looked up before Google here for the same reason nothing is on the
/// console hop: there is no input to look anything up BY.
/// Complete a reconnect: exchange the grant, find the mailbox's existing
/// tenant, and install a fresh sealed credential over the dead one.
///
/// THE ORDER IS THE SAFETY PROPERTY, and it is the reverse of signup's. Signup
/// creates a tenant and then seals to it; this must find a tenant that already
/// exists and refuse if there is not one, because "reconnect" that provisioned
/// something would let any Google account conjure a mailbox without an invite.
///
/// THE RECIPIENT COMES FROM ITS OWN ROUTE, not from the create call. Create is
/// idempotent only while a tenant is PENDING and answers 409 for anything
/// serving, which is correct for signup — a second POST for a live tenant is
/// somebody claiming a taken subdomain — and useless here, where every tenant
/// worth reconnecting is serving. `recipient_for` is the re-consent's own door,
/// and it still presents the mailbox: a 409 from it is the warden independently
/// refusing to hand this process a recipient for a mailbox the grant does not
/// belong to. So custody is checked twice, by two services, from two records.
///
/// THE CALENDAR GRANT IS THIS SAME PIPELINE, with two gates in front of it and
/// nothing changed behind them. `purpose` came from the server-side session,
/// never from the browser:
/// - `login_hint`, when the link named an account, must be the account that
///   consented, or nothing is installed. A guard and not an authority: passing
///   it only lets the request reach the tenant DISCOVERY below, which is the
///   same lookup a hintless reconnect makes.
/// - A calendar consent that came back WITHOUT calendar installs nothing. The
///   person unticked it; their working credential stays exactly as it was.
async fn reconnect_install(
    state: &ControlState,
    code: String,
    pkce_verifier: String,
    purpose: Purpose,
    login_hint: Option<&str>,
    provider: Provider,
) -> Response {
    let flow = match purpose {
        Purpose::Reconnect => Flow::Reconnect,
        Purpose::Calendar => Flow::Calendar,
    };
    // A FULL GMAIL GRANT, not an identity hop: this is the credential the daemon
    // will hold, so it is exchanged and scope-checked exactly as signup's is.
    // The floor is the Gmail scope (`gmail.modify`) for both purposes.
    let Some(grant_endpoints) = endpoints_for(state, provider) else {
        return reconnect_unavailable();
    };
    if provider == Provider::Microsoft && purpose == Purpose::Calendar {
        return reconnect_unavailable();
    }
    let grant = match oauth::exchange_code(&grant_endpoints, code, pkce_verifier, flow).await {
        Ok(g) => g,
        Err(oauth::OAuthError::Scope) if purpose == Purpose::Calendar => {
            tracing::info!("calendar consent granted only part of the Gmail scope set");
            return pages::console_problem(
                StatusCode::OK,
                "Passband needs its Gmail permission",
                "Nothing changed. Connecting your calendar also asks again for the Gmail \
                 permission Passband already uses, so leave that box checked on Google's \
                 screen and start again from Passband.",
            );
        }
        Err(oauth::OAuthError::Scope) => {
            // NOT `partial_consent_problem`: that page says "your invite code
            // has not been used", which is true of a signup and meaningless to
            // somebody reconnecting a mailbox they have had for weeks.
            tracing::info!("reconnect consent granted only part of the scope set");
            return pages::console_problem(
                StatusCode::OK,
                "Passband needs its Gmail permission",
                "Nothing changed and your mailbox is still disconnected. Passband needs \
                 Gmail access to read your mail and triage it, archive and label it, and send \
                 your replies. Start again and leave the Gmail box checked on Google's screen.",
            );
        }
        Err(e) => {
            // PRIVACY: the error type only. Never the code, the token, or
            // anything Google said verbatim.
            tracing::info!(error = %e, "reconnect did not complete at Google");
            return reconnect_refused();
        }
    };

    // THE HINT GUARD. Case-insensitive like every account comparison in this
    // codebase; the hint was shape-checked at `/reconnect` and is ASCII. The
    // token is dropped unsealed: nothing of this grant survives the request.
    if let Some(hint) = login_hint.filter(|_| provider == Provider::Google)
        && !hint.eq_ignore_ascii_case(grant.account_email.trim())
    {
        tracing::info!(
            purpose = purpose.as_db(),
            "reconnect consent came from a different account than its link named"
        );
        drop(grant.token);
        return pages::console_problem(StatusCode::OK, WRONG_ACCOUNT_HEADING, WRONG_ACCOUNT);
    }

    // CALENDAR UNTICKED. Checked before the tenant is even looked up, so the
    // whole of a declined calendar grant is one exchange and one page.
    if purpose == Purpose::Calendar && !grant.grants_calendar() {
        tracing::info!("calendar consent came back without calendar; nothing installed");
        drop(grant.token);
        return pages::console_problem(
            StatusCode::OK,
            CALENDAR_NOT_GRANTED_HEADING,
            CALENDAR_NOT_GRANTED,
        );
    }

    // Normalized the way the store normalizes on insert, so a capitalized Google
    // answer finds the same row rather than none.
    //
    // THE LOGIN RULE, applied to a grant: a Google grant reconnects the GMAIL
    // tenant at its address, a Microsoft grant the OUTLOOK tenant with its
    // account id. Never across companies.
    let found = match &grant.microsoft_id {
        Some(id) => state.store().active_outlook_tenant_for_ms_id(id).await,
        None => {
            state
                .store()
                .active_gmail_tenant_for_email(&grant.account_email)
                .await
        }
    };
    let label = match found {
        Ok(Some(label)) => label,
        // A real Google account with no mailbox here. Said plainly, and not an
        // oracle: see [`RECONNECT_NO_TENANT`].
        Ok(None) => {
            tracing::info!("reconnect found no active tenant for that mailbox");
            return pages::console_problem(
                StatusCode::NOT_FOUND,
                RECONNECT_NO_TENANT_HEADING,
                RECONNECT_NO_TENANT,
            );
        }
        Err(e) => {
            tracing::error!(error = %e, "reconnect tenant lookup failed");
            return reconnect_unavailable();
        }
    };

    // THE CALENDAR HIDDEN FEATURE. Calendar is behind the `calendar` flag
    // (`squelch_core::features::CALENDAR`): the explicit calendar connect
    // (`?calendar=1`) is refused for a tenant without it (its own row or the
    // Everyone default), because its daemon would hide everything the grant
    // is for and the page that asked for it should not exist. Signup and the
    // Gmail reconnect still ask for calendar optionally whatever the flag
    // (see `requested_scopes_for`): that grant is held unused until the flag
    // turns on, and is not what this check is about.
    //
    // CHECKED HERE, AFTER GOOGLE, NOT AT `/reconnect`. The start of this flow
    // names no tenant on purpose (see `reconnect_start`): the only input that
    // could pick one is the `hint`, which is attacker-controlled and is never
    // used to look anything up, so refusing at the start would turn the link
    // into an oracle for "which mailboxes have calendar". Here the tenant is
    // the one Google just authenticated this browser as, so the answer is
    // only ever about the reader's own mailbox. The token is dropped unsealed
    // and nothing is installed or queued: their working credential stays as
    // it was.
    if purpose == Purpose::Calendar {
        match state
            .store()
            .tenant_has_feature(&label, squelch_core::features::CALENDAR)
            .await
        {
            Ok(true) => {}
            Ok(false) => {
                tracing::info!(label = %label, "calendar consent for a tenant without the calendar feature; nothing installed");
                drop(grant.token);
                return pages::console_problem(
                    StatusCode::OK,
                    CALENDAR_NOT_AVAILABLE_HEADING,
                    CALENDAR_NOT_AVAILABLE,
                );
            }
            Err(e) => {
                tracing::error!(error = %e, label = %label, "reading the calendar feature failed");
                drop(grant.token);
                return reconnect_unavailable();
            }
        }
    }

    // Re-learn the recipient. Creates nothing and mutates nothing; what it does
    // is refuse if this mailbox is not the account the CLUSTER says owns the
    // label.
    // THE TENANT'S OWN ADDRESS is what custody is checked against and what the
    // credential is sealed under: an Outlook mailbox's address can change
    // (a new primary alias) while its account id does not, and the daemon
    // reads its credential under the address it was created with.
    let custody_email = if provider == Provider::Microsoft {
        match state.store().active_tenant_email(&label).await {
            Ok(Some(email)) => email,
            Ok(None) => return reconnect_unavailable(),
            Err(e) => {
                tracing::error!(error = %e, label = %label, "reconnect: reading the tenant failed");
                return reconnect_unavailable();
            }
        }
    } else {
        grant.account_email.clone()
    };
    let created = match state.warden().recipient_for(&label, &custody_email).await {
        Ok(c) => c,
        Err(WardenError::LabelTaken | WardenError::NotFound) => {
            // The store said this email owns this label and the cluster says
            // otherwise (a different account, or no tenant at all). Two records
            // disagreeing about custody is not something to paper over with a
            // retry, and it is not something to explain to the browser either:
            // which of the two it was is exactly what an attacker would want.
            tracing::error!(label = %label, "reconnect: warden and store disagree about the owner");
            return reconnect_unavailable();
        }
        Err(e) => {
            // PRIVACY: the error type and the label. Never the recipient.
            tracing::error!(error = %e, label = %label, "reconnect: reading the recipient failed");
            return reconnect_unavailable();
        }
    };

    // The ONE moment a plaintext refresh token exists on this machine ends
    // here, exactly as at signup.
    let ciphertext = match seal::seal_credentials(&created.recipient, &custody_email, &grant.token)
    {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, label = %label, "reconnect: sealing the credential failed");
            return reconnect_unavailable();
        }
    };
    drop(grant.token);

    let token = match random_token() {
        Ok(token) => token,
        Err(_) => return reconnect_unavailable(),
    };
    // Save before starting work. A browser disconnect cannot cancel the job,
    // and a service restart resumes the same tenant-sealed ciphertext.
    if let Err(e) =
        crate::reconnect::enqueue_for(state, &token, &label, &custody_email, &ciphertext, purpose)
            .await
    {
        tracing::error!(error = %e, label = %label, "saving reconnect work failed");
        return reconnect_unavailable();
    }
    // Start the pass now rather than waiting for the ticker, and let its jobs
    // run detached: this request is answered before any rollout begins.
    let worker = state.clone();
    tokio::spawn(async move {
        drop(crate::reconnect::run_pending(&worker).await);
    });
    crate::reconnect::started(&token, !state.config().is_insecure())
}

async fn app_login(
    state: &ControlState,
    code: String,
    pkce_verifier: String,
    provider: Provider,
) -> Response {
    let Some(login_endpoints) = endpoints_for(state, provider) else {
        return app_unavailable();
    };
    // Identity only, and the function that does it hands back a mailbox rather
    // than a token: there is no credential on this path for anything downstream
    // to hold.
    let identity = match oauth::verify_login(&login_endpoints, code, pkce_verifier).await {
        Ok(identity) => identity,
        Err(e) => {
            // PRIVACY: the error type, which is written to carry no code, no
            // token, and no provider body.
            tracing::info!(error = %e, "app login did not complete at Google");
            return app_refused();
        }
    };

    // Normalized the way the store normalizes on insert, so a capitalized Google
    // answer finds the same row rather than none.
    let label = match tenant_for_login(state, &identity).await {
        Ok(Some(label)) => label,
        // A real Google account with no mailbox here. Said plainly: see
        // [`APP_NO_TENANT`] for why that is not an oracle.
        Ok(None) => {
            tracing::info!("app login found no active tenant for that mailbox");
            return pages::app_no_tenant(APP_NO_TENANT_HEADING, APP_NO_TENANT);
        }
        Err(e) => {
            tracing::error!(error = %e, "app tenant lookup failed");
            return app_unavailable();
        }
    };

    // What the page names: Google's verified address, or, for Microsoft
    // (whose address is only a label), the mailbox the tenant was set up as.
    let account_email = match identity.microsoft_id {
        None => identity.email.clone(),
        Some(_) => match state.store().active_tenant_email(&label).await {
            Ok(Some(email)) => email,
            _ => identity.email.clone(),
        },
    };

    finish_app_login(state, &label, &account_email, "app login complete").await
}

/// The end both app logins share, once the tenant is known: mint the pairing
/// code, find the analytics id, and render the page that opens the app.
/// Reached from [`app_login`] after Google, and from [`app_handoff`]
/// after a finished signup's handoff was spent. `done` is the line logged once
/// the code exists, which is how the two are told apart in the logs.
async fn finish_app_login(
    state: &ControlState,
    label: &str,
    account_email: &str,
    done: &'static str,
) -> Response {
    // THE TICKET, exactly as next door: an ordinary pairing code for an ordinary
    // device, one-shot and ten minutes, which the tenant's own daemon claims into
    // a device token. No new credential type and no new revocation story.
    let pairing = match state.warden().pair(label).await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(error = %e, label = %label, "minting the app pairing code failed");
            return app_unavailable();
        }
    };

    // PRIVACY: the label and never the code, which is live for ten minutes and is
    // the whole credential. The mailbox is not logged either, here as everywhere.
    tracing::info!(label = %label, "{done}");

    // The person's analytics id, re-issued IDENTICALLY on every sign-in: that
    // stability is what lets a reinstall (or a second device) re-adopt the
    // same PostHog identity. Fail-soft — a lookup error is an aid-less link,
    // never a refused login — and `Ok(None)` is simply a tenant that predates
    // the funnel.
    let analytics_id = match state.store().analytics_id_for_label(label).await {
        Ok(id) => id,
        Err(e) => {
            tracing::error!(error = %e, label = %label, "analytics id lookup failed");
            None
        }
    };

    // The page builds the `passband://` link itself, from this deployment's own
    // tenant URL and the warden's code. Nothing a caller sent is in it, because
    // this route accepted nothing a caller sent.
    let page = pages::app_signed_in(
        account_email,
        &state.config().tenant_url(label),
        &pairing.pair_code,
        PAIRING_MINUTES,
        analytics_id.as_deref(),
    );
    // A live pairing code is on this page. Nothing may cache it, and it must not
    // ride out as a referer when the deep link is pressed.
    no_store(page)
}

/// The agent login's half of the callback: prove who is signed in, find the
/// tenant THAT MAILBOX owns, and ASK THE PERSON before anything is sent to
/// WorkOS.
///
/// `Ok` is a 303 to the confirmation page (`GET /agent/confirm`), which
/// carries a FRESH flow cookie and must not have it cleared; `Err` is a
/// terminal answer, which the callback clears the cookie on like every other.
///
/// A REDIRECT, NOT THE PAGE ITSELF. Rendered at the callback URL, the page sat
/// under `?code=...&state=...`: Google's code stayed in the address bar, and a
/// refresh re-ran the callback. The page now lives at a stable address with no
/// query string that renders from the parked session without consuming it.
///
/// WORKOS IS NOT CALLED HERE ANY MORE, and that is the fix for a confirmed
/// consent-phishing path: the `/agent/auth?external_auth_id=` link can be
/// mailed to somebody by whoever started the authorization, Google's chooser
/// asks a returning user nothing, and AuthKit's own screen names the agent with
/// whatever name its builder registered. So the verified result is parked
/// server-side under a new session (see [`SessionKind::AgentConfirm`]) and a
/// page of OURS says, in plain words, what is about to happen and when not to
/// let it. Only `POST /agent/confirm` ([`agent_confirm`]) spends it.
///
/// THE ORDER IS STILL THE SAFETY PROPERTY. A Google account with no active
/// tenant here gets the no-mailbox page and nothing is parked, so WorkOS can
/// never hear about it.
///
/// WHAT WILL BE SENT is decided here, once. `user.id` is the verified address,
/// trimmed and lowercased, so one mailbox is one AuthKit user whatever case
/// Google answers in. `user.email` is the address AS THE TENANT RECORD STORES
/// IT, re-read by label rather than carried from the lookup, so the claim a
/// daemon compares is exactly the account this control plane provisioned.
async fn agent_login(
    state: &ControlState,
    code: String,
    pkce_verifier: String,
    external_auth_id: String,
    provider: Provider,
) -> Result<Response, Response> {
    if state.workos().is_none() {
        // The route that opens these sessions is unmounted without WorkOS, so
        // only a config that changed under a live session lands here.
        tracing::error!("agent login callback with WorkOS not configured");
        return Err(agent_unavailable());
    }

    let Some(login_endpoints) = endpoints_for(state, provider) else {
        return Err(agent_unavailable());
    };
    let identity = match oauth::verify_login(&login_endpoints, code, pkce_verifier).await {
        Ok(identity) => identity,
        Err(e) => {
            // PRIVACY: the error type, which is written to carry no code, no
            // token, and no provider body.
            tracing::info!(error = %e, "agent login did not complete at Google");
            return Err(agent_refused());
        }
    };

    // Normalized the way the store normalizes on insert, so a capitalized Google
    // answer finds the same row rather than none.
    let label = match tenant_for_login(state, &identity).await {
        Ok(Some(label)) => label,
        // A real Google account with no mailbox here. Said plainly, AFTER
        // Google, and WorkOS is never called: see [`AGENT_NO_TENANT`].
        Ok(None) => {
            tracing::info!(outcome = "no_tenant", "agent login refused");
            return Err(agent_no_tenant());
        }
        Err(e) => {
            tracing::error!(error = %e, "agent tenant lookup failed");
            return Err(agent_unavailable());
        }
    };
    let stored_email = match state.store().active_tenant_email(&label).await {
        Ok(Some(email)) => email,
        // Torn down between the two reads: the same answer as never existing.
        Ok(None) => {
            tracing::info!(outcome = "no_tenant", label = %label, "agent login refused");
            return Err(agent_no_tenant());
        }
        Err(e) => {
            tracing::error!(error = %e, label = %label, "agent tenant lookup failed");
            return Err(agent_unavailable());
        }
    };
    // The AuthKit user id is the tenant's own address, which its daemon holds
    // the token against: Google's verified address (the same thing), or for a
    // Microsoft login (matched by account id) the address the tenant has.
    let user_id = match identity.microsoft_id {
        None => identity.email.trim().to_lowercase(),
        Some(_) => stored_email.trim().to_lowercase(),
    };

    // A FRESH session id and a fresh CSRF token. The id the browser carried to
    // Google was handed out before anybody had authenticated; the one that
    // holds a verified identity is minted after.
    let (sid, csrf) = match (random_token(), random_token()) {
        (Ok(a), Ok(b)) => (a, b),
        _ => {
            tracing::error!("the system random source failed");
            return Err(agent_unavailable());
        }
    };
    let inserted = state.sessions().insert(
        sid.clone(),
        SessionKind::AgentConfirm {
            external_auth_id,
            stored_email: stored_email.clone(),
            user_id,
        },
        // The `state` slot holds the form's CSRF token: the same role it plays
        // for Google, one hop later.
        csrf.clone(),
        // No verifier: the authorization code it protected has been spent.
        String::new(),
        label.clone(),
        Instant::now(),
    );
    if let Err(InsertError::Full) = inserted {
        tracing::warn!(sessions = state.live_sessions(), "session table full");
        return Err(agent_unavailable());
    }

    let claim = SessionClaim {
        sid,
        label: String::new(),
        invite: None,
        app: false,
        reconnect: false,
        // A marker for refusal copy, as before. Nothing the POST does is
        // decided by the cookie beyond WHICH session it names.
        agent: true,
        iat: chrono::Utc::now().timestamp(),
    };
    let cookie_value = cookie::sign(&state.config().cookie_key, &claim);

    // PRIVACY: an outcome and the label. Never the mailbox, the id, or the
    // token.
    tracing::info!(outcome = "confirm_parked", label = %label, "agent login awaiting confirmation");

    let mut answer = to_agent_confirm();
    if let Ok(value) = header::HeaderValue::from_str(&cookie::set_cookie(
        &cookie_value,
        !state.config().is_insecure(),
    )) {
        // REPLACES the pre-Google cookie: same name, same path.
        answer.headers_mut().append(header::SET_COOKIE, value);
    }
    Ok(answer)
}

/// A 303 to the confirmation page. A fixed same-origin path: nothing a caller
/// sent is in it.
fn to_agent_confirm() -> Response {
    no_store(
        (
            StatusCode::SEE_OTHER,
            [(
                header::LOCATION,
                header::HeaderValue::from_static("/agent/confirm"),
            )],
        )
            .into_response(),
    )
}

/// `GET /agent/confirm` — the confirmation page, rendered from the parked
/// session.
///
/// A READ AND NOTHING ELSE. It peeks, never takes, and sets and clears no
/// cookie, so a refresh, Back and Forward, or a second tab all show the same
/// page with the same one CSRF token, and only the POST spends the session.
/// It answers only to the flow cookie naming a live
/// [`SessionKind::AgentConfirm`]; anything else (no cookie, another flow's,
/// expired) is the flow's refusal page.
///
/// WHAT A CROSS-SITE GET CAN LEARN: nothing. A page elsewhere can navigate
/// the victim here (the Lax cookie rides a top-level GET), and the victim then
/// sees their own confirmation, which is the page's purpose. It cannot READ
/// the answer: there is no CORS header, so a `fetch` is opaque, and
/// `frame-ancestors 'none'` with `X-Frame-Options: DENY` keeps it out of a
/// frame, which is also what stops the Continue button being clickjacked. The
/// page is `no-store` and `no-referrer` because it names a mailbox and carries
/// a live token.
pub async fn agent_confirm_page(State(state): State<ControlState>, headers: HeaderMap) -> Response {
    if state.workos().is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(claim) = flow_claim(&state, &headers) else {
        return agent_session_refused();
    };
    // Copied out under the lock and released at once.
    let view = state
        .sessions()
        .peek(&claim.sid, Instant::now())
        .and_then(|s| match &s.kind {
            SessionKind::AgentConfirm { stored_email, .. } => {
                Some((stored_email.clone(), s.state.clone(), s.label.clone()))
            }
            _ => None,
        });
    let Some((stored_email, csrf, label)) = view else {
        tracing::info!(outcome = "expired", "agent confirmation page refused");
        return agent_session_refused();
    };
    // PRIVACY: an outcome and the label. Never the mailbox, the id, or the
    // token.
    tracing::info!(outcome = "confirm_shown", label = %label, "agent login awaiting confirmation");
    no_store(pages::agent_confirm(
        &stored_email,
        &csrf,
        state.config().is_insecure(),
    ))
}

/// `POST /agent/confirm` — the person's answer on the confirmation page.
///
/// FIVE GATES, IN THIS ORDER, and every refusal is the agent flow's
/// unverifiable-session page with no WorkOS call:
///
/// 1. SAME ORIGIN, by exactly the discipline the admin POSTs use
///    ([`crate::admin::same_origin`]: `Origin` when it names something,
///    `Sec-Fetch-Site` when it does not). The flow cookie is `SameSite=Lax`, so
///    a cross-site POST already arrives without it; this is the second lock,
///    and the one that also covers the sibling `passband.app` names Lax
///    considers same-site.
/// 2. A flow cookie with a valid MAC. It decides nothing but WHICH session.
/// 3. ONE-SHOT: the session is TAKEN, atomically, and in the same step
///    replaced by the in-flight placeholder when this press will complete it
///    (see [`sessions::SessionStore::take_into`]), so a replay or a second tab
///    finds nothing to complete.
///    A take that finds nothing is "expired" (absent and expired are one
///    answer, as everywhere in the table).
/// 4. The KIND is held to [`SessionKind::AgentConfirm`]: a console, app,
///    reconnect, or pre-Google agent session is refused, so no other flow can
///    reach WorkOS through here.
/// 5. The form's CSRF token, compared constant time against the one this
///    session was minted with.
///
/// Then the decision: `continue` completes at WorkOS, `cancel` shows the
/// nothing-was-connected page, and anything else (including no decision at
/// all) is refused. The confirmation is gone in every case.
///
/// ONE EXCEPTION BEFORE GATE 3: a press that arrives within seconds of a
/// completed one, with the same cookie and the same token, is answered from
/// the done marker with the same 303 (see [`SessionKind::AgentDone`]). It
/// never reaches WorkOS, so the completion is still exactly once.
pub async fn agent_confirm(
    State(state): State<ControlState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if state.workos().is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let secure = !state.config().is_insecure();
    let done = |resp: Response| with_cleared_cookie(resp, secure);

    if !crate::admin::same_origin(&state, &headers) {
        tracing::warn!(outcome = "cross_site_refused", "agent confirmation refused");
        return done(agent_session_refused());
    }

    let Some(claim) = flow_claim(&state, &headers) else {
        tracing::info!(outcome = "no_session", "agent confirmation refused");
        return done(agent_session_refused());
    };
    let csrf = field(&body, "csrf");
    let decision = field(&body, "decision");
    let is_token = |token: &str| {
        !csrf.is_empty() && squelch_httpauth::ct_eq(csrf.as_bytes(), token.as_bytes())
    };

    // A DOUBLE CLICK, answered from the markers the first press leaves under
    // this sid (see [`SessionKind::AgentInFlight`], [`SessionKind::AgentDone`]
    // and [`SessionKind::AgentFailed`]). Peeked, never taken, so a third press
    // gets the same answer. It needs this browser's signed cookie (the markers
    // sit under that sid), the same CSRF token the confirmation carried, and
    // `continue`; anything else is refused WITHOUT touching the marker, so a
    // wrong token or a Cancel cannot disturb the first press. None of the
    // three holds what a completion needs, so nothing on this path can reach
    // WorkOS: the completion happens once, in the press that took the
    // confirmation.
    if let Some(marker) = agent_marker(&state, &claim.sid) {
        if !(is_token(&marker.token) && decision == "continue") {
            tracing::warn!(outcome = "csrf_refused", "agent confirmation refused");
            return agent_session_refused();
        }
        tracing::info!(
            outcome = "confirmed_replay",
            "agent confirmation pressed twice"
        );
        return match marker.outcome {
            None => await_first_press(&state, &claim.sid, done).await,
            Some(outcome) => answer_from_outcome(outcome, done),
        };
    }

    // THE TAKE AND THE IN-FLIGHT PLACEHOLDER, AS ONE STEP under one guard
    // (see [`sessions::SessionStore::take_into`]): the confirmation is taken
    // and, only if this press is going to complete it (right kind, right
    // token, `continue`), the placeholder goes into its slot before the lock
    // is released. A second press can never land between the two and find
    // neither. Every other press still takes the confirmation and puts
    // nothing back, which is the one-shot rule.
    let session = state
        .sessions()
        .take_into(&claim.sid, Instant::now(), |taken| {
            (matches!(taken.kind, SessionKind::AgentConfirm { .. })
                && is_token(&taken.state)
                && decision == "continue")
                .then_some(SessionKind::AgentInFlight)
        });
    let Some(session) = session else {
        tracing::info!(outcome = "expired", "agent confirmation refused");
        return done(agent_session_refused());
    };
    let SessionKind::AgentConfirm {
        external_auth_id,
        stored_email,
        user_id,
    } = session.kind
    else {
        tracing::warn!(outcome = "kind_refused", "agent confirmation refused");
        return done(agent_session_refused());
    };
    let label = session.label;

    if !is_token(&session.state) {
        tracing::warn!(outcome = "csrf_refused", label = %label, "agent confirmation refused");
        return done(agent_session_refused());
    }
    match decision.as_str() {
        "continue" => {}
        "cancel" => {
            tracing::info!(outcome = "cancelled", label = %label, "agent confirmation");
            return done(agent_cancelled());
        }
        _ => {
            tracing::warn!(outcome = "no_decision", label = %label, "agent confirmation refused");
            return done(agent_session_refused());
        }
    }

    // THE COMPLETION RUNS DETACHED, as the reconnect job does: a browser that
    // abandons this press for a second one closes this connection, and the
    // server then drops this handler mid-await. If the WorkOS call lived in
    // this future, it would be cancelled after WorkOS may already have spent
    // AuthKit's handle, and nothing would ever settle the placeholder the
    // second press is waiting on. The spawned task owns everything it needs
    // and always settles (see [`complete_and_settle`]); this request only
    // awaits its answer. A JoinError (the task panicked) is "try again": the
    // task's settle guard has already written a failed marker.
    let job = complete_and_settle(
        state.clone(),
        claim.sid.clone(),
        external_auth_id,
        user_id,
        stored_email,
        label,
    );
    let outcome = tokio::spawn(job)
        .await
        .unwrap_or(Outcome::Failed { expired: false });
    answer_from_outcome(outcome, done)
}

/// What one completion came to. Also what a second press is answered with,
/// read back from the marker it left.
enum Outcome {
    /// WorkOS answered with this validated URL.
    Done(String),
    /// It did not; `expired` is AuthKit refusing this authorization, as
    /// opposed to WorkOS being unreachable or answering something unusable.
    Failed { expired: bool },
}

impl Outcome {
    /// The marker that stands for this outcome in the session table.
    fn marker(&self) -> SessionKind {
        match self {
            Outcome::Done(redirect) => SessionKind::AgentDone {
                redirect: redirect.clone(),
            },
            Outcome::Failed { expired } => SessionKind::AgentFailed { expired: *expired },
        }
    }
}

/// Writes a marker over the in-flight placeholder when it is DROPPED: the
/// outcome it was given, or, if it was never given one, a failed marker.
///
/// DROP IS THE ONE THING THAT ALWAYS RUNS. A normal return drops it, and so
/// does a panic unwinding through the task and a runtime cancelling the task
/// at shutdown, so the placeholder a second press waits on is settled on every
/// path out of [`complete_and_settle`], never left to time out.
struct SettleOnDrop<F: FnMut(SessionKind)> {
    settle: F,
    outcome: Option<SessionKind>,
}

impl<F: FnMut(SessionKind)> SettleOnDrop<F> {
    fn new(settle: F) -> Self {
        Self {
            settle,
            outcome: None,
        }
    }
}

impl<F: FnMut(SessionKind)> Drop for SettleOnDrop<F> {
    fn drop(&mut self) {
        let kind = self
            .outcome
            .take()
            .unwrap_or(SessionKind::AgentFailed { expired: false });
        (self.settle)(kind);
    }
}

/// The detached half of `POST /agent/confirm`: call WorkOS once, then settle
/// the placeholder with what happened. Owns everything (a `ControlState`
/// clone, the session id, the parked fields), so it outlives the request that
/// spawned it.
async fn complete_and_settle(
    state: ControlState,
    sid: String,
    external_auth_id: String,
    user_id: String,
    stored_email: String,
    label: String,
) -> Outcome {
    let settler = state.clone();
    let mut guard = SettleOnDrop::new(move |kind| {
        // `mark` rings the table's bell, so a waiting second press re-peeks.
        settler.sessions().mark(&sid, kind, Instant::now());
    });

    let Some(workos) = state.workos() else {
        // The route is unmounted without WorkOS; only a config that changed
        // under a live session lands here. The guard settles it as failed.
        return Outcome::Failed { expired: false };
    };
    let outcome = match workos
        .complete(
            &external_auth_id,
            &user_id,
            &stored_email,
            state.config().is_insecure(),
        )
        .await
    {
        // The URL is about to become a `Location`; one that would not is a
        // failure here rather than in every press that reads the marker.
        Ok(url) if header::HeaderValue::from_str(url.as_str()).is_ok() => {
            // PRIVACY: the label and the redirect's HOST. Never its path or
            // query, which carry AuthKit's own state.
            tracing::info!(
                outcome = "confirmed",
                label = %label,
                redirect_host = url.host_str().unwrap_or_default(),
                "agent login complete"
            );
            Outcome::Done(url.to_string())
        }
        Ok(_) => {
            tracing::error!(label = %label, "the agent redirect would not fit in a header");
            Outcome::Failed { expired: false }
        }
        // AuthKit no longer knows this authorization (spent or expired). Trying
        // again in this browser can never work, so the page says to start over
        // from the agent rather than "try again in a few minutes".
        Err(crate::workos::WorkosError::Refused) => {
            tracing::info!(outcome = "workos_refused", label = %label, "agent login: WorkOS completion refused");
            Outcome::Failed { expired: true }
        }
        Err(e) => {
            // PRIVACY: the error category and the label. Never the key, the
            // external_auth_id, the address, or anything WorkOS said.
            tracing::warn!(error = %e, label = %label, "agent login: WorkOS completion failed");
            Outcome::Failed { expired: false }
        }
    };
    guard.outcome = Some(outcome.marker());
    outcome
}

/// The answer an outcome stands for, to the first press or any later one.
///
/// A 303 to AuthKit's URL, `no-store` and `no-referrer`. SEE OTHER, the
/// POST-to-GET answer this crate gives after `POST /signup`: the browser must
/// GET AuthKit's URL, never re-POST the form to it. THE COOKIE IS NOT CLEARED
/// on it, unlike every refusal: a browser that abandons this answer for a
/// second press may or may not have applied its headers, and a second press
/// without the cookie could not be matched to the marker. It names a session
/// that is gone within seconds, and the next flow overwrites it.
///
/// Or the failure page, with the cookie cleared.
fn answer_from_outcome(outcome: Outcome, done: impl Fn(Response) -> Response) -> Response {
    match outcome {
        Outcome::Done(redirect) => match header::HeaderValue::from_str(&redirect) {
            Ok(location) => {
                no_store((StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response())
            }
            Err(_) => done(agent_unavailable()),
        },
        Outcome::Failed { expired: true } => done(agent_expired()),
        Outcome::Failed { expired: false } => done(agent_unavailable()),
    }
}

/// What a second press can find under its sid, copied out of the table so no
/// lock is held across an await: the confirmation's token, and the outcome
/// (`None` while the first press is still talking to WorkOS).
struct AgentMarker {
    token: String,
    outcome: Option<Outcome>,
}

/// The marker under `sid`, if there is a live one. A PEEK: it never takes.
fn agent_marker(state: &ControlState, sid: &str) -> Option<AgentMarker> {
    state.sessions().peek(sid, Instant::now()).and_then(|s| {
        let outcome = match &s.kind {
            SessionKind::AgentInFlight => None,
            SessionKind::AgentDone { redirect } => Some(Outcome::Done(redirect.clone())),
            SessionKind::AgentFailed { expired } => Some(Outcome::Failed { expired: *expired }),
            _ => return None,
        };
        Some(AgentMarker {
            token: s.state.clone(),
            outcome,
        })
    })
}

/// How long a second press waits for the first: just over the WorkOS budget,
/// and under the placeholder's own life, so a first press that is merely slow
/// is always waited out.
const IN_FLIGHT_WAIT: std::time::Duration =
    std::time::Duration::from_secs(crate::workos::COMPLETE_TIMEOUT.as_secs() + 2);

/// A second press, waiting for the first press's WorkOS answer.
///
/// NO POLLING. It registers on the table's bell ([`sessions::SessionStore::notifier`],
/// rung by every `mark`) BEFORE it looks, so a settle that lands between the
/// look and the wait still wakes it, and then sleeps until the bell or the
/// deadline. A wake is only a cue: it re-peeks, and a wake for somebody else's
/// session just goes round again.
///
/// IT ONLY READS. Every look is a peek, no lock is held across the wait, and
/// it writes nothing, so it is cancellation-safe: a waiter whose client goes
/// away is dropped mid-wait and leaves nothing behind. It never calls WorkOS:
/// it does not hold, and cannot reach, what a completion needs.
///
/// NOT A WAY TO TIE UP THE SERVER. Only a request carrying this browser's
/// signed cookie AND the confirmation's CSRF token gets here, only during the
/// few seconds one completion is in flight for that session, and each wait is
/// a parked task bounded by [`IN_FLIGHT_WAIT`] that holds no lock and no
/// connection to anybody. The callback bucket meters how many of those one
/// client can start, and somebody holding the cookie and the token can already
/// do anything this page can.
///
/// The outcome: the first press's 303 or failure page; if the placeholder
/// vanishes or the bound passes, the refusal or "try again", never a guess.
async fn await_first_press(
    state: &ControlState,
    sid: &str,
    done: impl Fn(Response) -> Response,
) -> Response {
    let bell = state.sessions().notifier();
    let deadline = tokio::time::Instant::now() + IN_FLIGHT_WAIT;
    loop {
        let rung = bell.notified();
        tokio::pin!(rung);
        // Registered BEFORE the look, so no settle can slip between them.
        rung.as_mut().enable();
        match agent_marker(state, sid) {
            Some(AgentMarker { outcome: None, .. }) => {}
            Some(AgentMarker {
                outcome: Some(outcome),
                ..
            }) => return answer_from_outcome(outcome, done),
            None => return done(agent_session_refused()),
        }
        tokio::select! {
            _ = &mut rung => {}
            _ = tokio::time::sleep_until(deadline) => return done(agent_unavailable()),
        }
    }
}

/// The flow cookie's claim, if the request carries one this deployment
/// signed and it is inside its window. Says WHICH session; decides nothing
/// else. One place for the extraction the callback and both confirmation
/// routes share.
fn flow_claim(state: &ControlState, headers: &HeaderMap) -> Option<SessionClaim> {
    headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(cookie::from_header)
        .and_then(|v| {
            cookie::verify(
                &state.config().cookie_key,
                v,
                chrono::Utc::now().timestamp(),
            )
        })
}

/// The agent flow's unverifiable-session page: every refusal on
/// `POST /agent/confirm`, in the same words the callback uses.
fn agent_session_refused() -> Response {
    pages::console_problem(
        StatusCode::BAD_REQUEST,
        CONSOLE_REFUSED_HEADING,
        AGENT_SESSION_REFUSED,
    )
}

/// What Cancel answers. `200`: the person chose this, nothing failed.
fn agent_cancelled() -> Response {
    pages::console_problem(
        StatusCode::OK,
        "Nothing was connected",
        "No agent can read your mail from this. You can close this page.",
    )
}

/// What a completion WorkOS REFUSED gets: the authorization AuthKit was holding
/// is spent or expired, so the only way forward is the agent.
fn agent_expired() -> Response {
    pages::console_problem(
        StatusCode::BAD_REQUEST,
        "This connection request has expired",
        "Nothing was connected. Go back to your agent and start connecting again.",
    )
}

/// The agent login's no-mailbox page. No link: the only way back into this
/// flow is the agent that started it, which is not a URL this service knows.
fn agent_no_tenant() -> Response {
    pages::console_problem(
        StatusCode::NOT_FOUND,
        AGENT_NO_TENANT_HEADING,
        AGENT_NO_TENANT,
    )
}

/// Stamp a response as uncacheable and referer-free. Both headers exist for the
/// same one reason on this file's pages: a live pairing code is in the body or
/// the location.
fn no_store(mut resp: Response) -> Response {
    let h = resp.headers_mut();
    h.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store, no-cache"),
    );
    h.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("no-referrer"),
    );
    resp
}

/// The app login's identity refusal: Google did not complete, or answered with
/// something this service will not treat as an identity. Uniform, like its
/// console counterpart, and for a smaller reason: there is nothing here it could
/// usefully distinguish.
fn app_refused() -> Response {
    pages::console_problem(
        StatusCode::BAD_REQUEST,
        "That sign in could not be completed",
        "Go back to Passband and sign in again, using the Google account your mailbox belongs to.",
    )
}

/// What an app login gets when THIS service could not do its job. Distinct from
/// [`app_refused`] for the reason [`console_unavailable`] is distinct from
/// [`console_refused`]: it says "try again", which is true, rather than "check
/// who you are", which would not be.
fn app_unavailable() -> Response {
    pages::console_problem(
        StatusCode::BAD_GATEWAY,
        "Sign in is unavailable right now",
        "Nothing changed. Please try again in a few minutes.",
    )
}

/// The one page every identity-shaped console refusal gets. See
/// [`CONSOLE_REFUSED`].
fn console_refused() -> Response {
    pages::console_problem(
        StatusCode::BAD_REQUEST,
        CONSOLE_REFUSED_HEADING,
        CONSOLE_REFUSED,
    )
}

/// What a console login gets when THIS service could not do its job: a store
/// that would not answer, a warden that would not mint. Distinct from
/// [`console_refused`] and not an oracle, because none of these depend on the
/// label or the mailbox: they say "try again", which is true, where the refusal
/// says "check who you are", which would not be.
fn console_unavailable() -> Response {
    pages::console_problem(
        StatusCode::BAD_GATEWAY,
        "Sign in is unavailable right now",
        "Nothing changed. Please try again in a few minutes.",
    )
}

/// The pairing window, in minutes, for the app sign-in page's copy. Derived from
/// the DAEMON's constant rather than typed here, because the warden mints that
/// code by running `squelchd pair` on the box: if the daemon's TTL ever moves,
/// this sentence moves with it instead of quietly lying to the user.
const PAIRING_MINUTES: i64 = squelch_core::store::sqlite::device_tokens::PAIRING_TTL_SECS / 60;

/// How long a signup holds its invite code: the session's own lifetime.
///
/// The two are one clock on purpose. A hold that died first would let a second
/// tab in while the first is still at Google; a hold that outlived the session
/// would strand the code for a user whose signup is already dead.
fn reservation_window() -> chrono::Duration {
    chrono::Duration::seconds(sessions::SESSION_TTL.as_secs() as i64)
}

/// Hand a held invite back, so whoever was refused can start again immediately
/// rather than waiting out their own reservation.
///
/// Best effort, always on a path that is already reporting something else: a
/// hold that will not release lapses on its own within the session window, and
/// the cost of that is one person waiting, not a lost code.
async fn release_invite(state: &ControlState, invite_id: i64, holder: &str) {
    match state.store().release_invite(invite_id, holder).await {
        Ok(true) => {}
        // The hold lapsed and somebody else took the code, or an operator
        // revoked it mid-signup. Nothing to undo, but worth a line.
        Ok(false) => tracing::warn!("the invite hold was already gone"),
        Err(e) => tracing::error!(error = %e, "releasing the invite hold failed"),
    }
}

/// The Gmail step counts are for the admin page, so a write that failed is
/// logged and never costs anybody their signup.
fn log_gmail_count(result: Result<(), StoreError>) {
    if let Err(e) = result {
        tracing::warn!(error = %e, "a gmail signup step was not counted");
    }
}

/// Drop a signup still waiting on its provider and hand its invite back.
/// Returns whether there was one. `returned_state`, when given, has to be that
/// session's own.
///
/// WINNING THE TAKE IS WHAT ALLOWS THE RELEASE. The callback takes the same
/// one-shot session before it provisions anything, so a signup already being
/// finished is not in the table, and its hold stays where it is: one code can
/// still only make one mailbox. Any other kind of session is left alone.
async fn abandon_signup(state: &ControlState, sid: &str, returned_state: Option<&str>) -> bool {
    let now = Instant::now();
    // One lock for the look and the take, dropped before the await below.
    let taken = {
        let mut sessions = state.sessions();
        let ours = sessions.peek(sid, now).is_some_and(|s| {
            matches!(s.kind, SessionKind::Signup { .. })
                && returned_state
                    .is_none_or(|r| squelch_httpauth::ct_eq(r.as_bytes(), s.state.as_bytes()))
        });
        if ours { sessions.take(sid, now) } else { None }
    };
    let Some(invite_id) = taken.and_then(|s| s.kind.invite_id()) else {
        return false;
    };
    release_invite(state, invite_id, &sessions::fingerprint(sid)).await;
    true
}

/// Shout about virtual keys minted for a signup that then failed before its
/// tenant row existed: nothing in the store points at them, so nothing will
/// ever revoke them unless a human sees these lines. The ids only — the
/// values are either installed in the cluster or already dropped. One line
/// per key, so grepping for either id finds its own verdict.
fn log_orphaned_vks(label: &str, vk_id: Option<&str>, assistant_vk_id: Option<&str>) {
    if let Some(id) = vk_id {
        tracing::error!(
            label = %label,
            vk_id = %id,
            "VK ORPHANED: minted for a signup that did not finish; revoke it in Bifrost, or a retry plus `llm mint` replaces it"
        );
    }
    if let Some(id) = assistant_vk_id {
        tracing::error!(
            label = %label,
            assistant_vk_id = %id,
            "ASSISTANT VK ORPHANED: minted for a signup that did not finish; revoke it in Bifrost, or a retry plus `llm mint` replaces it"
        );
    }
}

fn refused_session() -> Response {
    pages::problem(
        StatusCode::BAD_REQUEST,
        "That signup could not be verified",
        SESSION_REFUSED,
    )
}

/// The unverifiable-session refusal, in the words of whichever flow it was.
///
/// `console_label` is `Some` only when this service knows the request was a
/// console login, and it is that login's own label. A console refusal must not
/// render signup copy or a link to the signup form: the person on the other end
/// already has a mailbox and was trying to get into it, and "start again" on the
/// signup page is an instruction to do the one thing they must not.
fn refused_session_for(state: &ControlState, voice: Voice) -> Response {
    match voice {
        Voice::Signup => refused_session(),
        Voice::Console(label) => pages::console_problem_with_link(
            StatusCode::BAD_REQUEST,
            CONSOLE_REFUSED_HEADING,
            CONSOLE_SESSION_REFUSED,
            &state.config().tenant_url(&label),
        ),
        // NO LINK. The app is the way back and the app is not a URL this service
        // can render; the only thing it could link to is a label an app login
        // does not have.
        Voice::App => pages::console_problem(
            StatusCode::BAD_REQUEST,
            CONSOLE_REFUSED_HEADING,
            APP_SESSION_REFUSED,
        ),
        // NO LINK, for the App reason plus one of its own: a reconnect does not
        // know its label until Google answers, so there is no tenant URL to
        // offer. The way back is the same link they arrived by.
        Voice::Reconnect => pages::console_problem(
            StatusCode::BAD_REQUEST,
            CONSOLE_REFUSED_HEADING,
            RECONNECT_SESSION_REFUSED,
        ),
        // NO LINK, for the App reason: the way back is the agent.
        Voice::Agent => pages::console_problem(
            StatusCode::BAD_REQUEST,
            CONSOLE_REFUSED_HEADING,
            AGENT_SESSION_REFUSED,
        ),
    }
}

/// WHICH FLOW a refusal should be written in the words of.
///
/// Not [`SessionKind`], deliberately: this is the one question the CALLBACK has
/// to answer when the server-side session is gone, and at that point the cookie
/// is the only witness left. So it is derivable from either source, the two are
/// compared once the session is in hand, and it carries the console's label
/// because that label is the only link a refusal is ever allowed to render.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Voice {
    Signup,
    Console(String),
    App,
    Reconnect,
    Agent,
}

impl Voice {
    /// What the cookie says this is. TRUSTED FOR COPY ONLY: a forged `app`
    /// marker or a swapped label buys a differently worded refusal, which is why
    /// this is used exclusively on paths that are already refusing. Every path
    /// that acts uses [`Voice::from_session`].
    fn from_cookie(claim: &SessionClaim) -> Self {
        match (claim.invite, claim.app, claim.reconnect, claim.agent) {
            (Some(_), _, _, _) => Voice::Signup,
            (None, _, true, _) => Voice::Reconnect,
            (None, _, false, true) => Voice::Agent,
            (None, true, false, false) => Voice::App,
            (None, false, false, false) => Voice::Console(claim.label.clone()),
        }
    }

    /// What the SESSION says this is, which is the authority everywhere it
    /// exists.
    fn from_session(kind: &SessionKind, label: &str) -> Self {
        match kind {
            SessionKind::Signup { .. } => Voice::Signup,
            SessionKind::Console => Voice::Console(label.to_string()),
            SessionKind::App => Voice::App,
            // Both purposes refuse in the reconnect's words: the cookie carries
            // no purpose, so this is the only voice both sides can agree on.
            SessionKind::Reconnect { .. } => Voice::Reconnect,
            SessionKind::Agent { .. }
            | SessionKind::AgentConfirm { .. }
            | SessionKind::AgentDone { .. }
            | SessionKind::AgentInFlight
            | SessionKind::AgentFailed { .. } => Voice::Agent,
        }
    }
}

fn internal_problem() -> Response {
    pages::problem(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Something went wrong on our side",
        "Nothing was set up and your invite code has not been used. Try again.",
    )
}

/// What a consent that left the Gmail permission out gets.
///
/// Honest about why rather than vague about what happened. Passband cannot run
/// without `gmail.modify`: the daemon reads, archives, labels and sends with
/// it, and there is no way back to Google's screen from inside the app.
///
/// `200`, like the "changed my mind" page above and for the same reason: this is
/// a choice the person made at Google, not a failure of this service.
fn partial_consent_problem() -> Response {
    pages::problem(
        StatusCode::OK,
        "Passband needs its Gmail permission",
        "Nothing was set up and your invite code has not been used. Start again and leave the \
         Gmail box checked on Google's screen.",
    )
}

/// The one page that describes the gap between the two provisioning calls.
///
/// It is deliberately not the generic failure: the address was reserved for this
/// Google account, and the retry is the same three steps with the same two
/// answers. Saying "nothing was set up" here would be a small lie that sends
/// people off to pick a second address they do not need.
///
/// The wording describes WHAT HAPPENED rather than what is currently true on the
/// far side, because one of the failures that lands here is the warden having
/// lost the pending tenant altogether. The retry is right either way; only the
/// reason it works differs.
fn incomplete_problem() -> Response {
    pages::problem(
        StatusCode::BAD_GATEWAY,
        "Your mailbox is not finished yet",
        "Your mailbox is reserved and your invite code has not been used. Start again with the \
         same code and the same account to finish.",
    )
}

/// Attach the cookie-clearing header to a finished response.
fn with_cleared_cookie(mut resp: Response, secure: bool) -> Response {
    if let Ok(value) = header::HeaderValue::from_str(&cookie::clear_cookie(secure)) {
        resp.headers_mut().append(header::SET_COOKIE, value);
    }
    resp
}

/// The endpoints one flow needs, borrowed from config.
fn endpoints(state: &ControlState) -> GoogleEndpoints<'_> {
    let c = state.config();
    GoogleEndpoints {
        client_id: &c.client_id,
        client_secret: &c.client_secret,
        redirect_uri: &c.redirect_uri,
        auth_url: &c.auth_url,
        token_url: &c.token_url,
        profile_url: &c.profile_url,
        userinfo_url: &c.userinfo_url,
        timeout: OUTBOUND_TIMEOUT,
        provider: Provider::Google,
        graph_base: "",
    }
}

/// The endpoints for `provider`: Google's, or the confidential Microsoft
/// app's. `None` when this deployment has no Microsoft app, which every
/// caller answers as "not available" rather than falling back to Google.
fn endpoints_for(state: &ControlState, provider: Provider) -> Option<GoogleEndpoints<'_>> {
    match provider {
        Provider::Google => Some(endpoints(state)),
        Provider::Microsoft => {
            let c = state.config();
            let m = c.microsoft.as_ref()?;
            Some(GoogleEndpoints {
                client_id: &m.client_id,
                client_secret: &m.client_secret,
                redirect_uri: &c.redirect_uri,
                auth_url: &m.auth_url,
                token_url: &m.token_url,
                profile_url: "",
                userinfo_url: "",
                timeout: OUTBOUND_TIMEOUT,
                provider: Provider::Microsoft,
                graph_base: &m.graph_base,
            })
        }
    }
}

/// The `provider=` a link or form asked for, when this deployment can serve
/// it. `None` (refused by the caller) for an unknown value, or for Microsoft
/// on a deployment without the app.
fn provider_choice(state: &ControlState, raw: Option<&str>) -> Option<Provider> {
    let p = Provider::parse(raw)?;
    (p == Provider::Google || state.config().microsoft.is_some()).then_some(p)
}

/// THE LOGIN RULE. The active tenant a verified login may open:
/// - Google: the GMAIL tenant at the address Google verified.
/// - Microsoft: the OUTLOOK tenant with that Microsoft account id. NEVER by
///   address, because Microsoft vouches for none and an Entra admin can set
///   any address on an account (anyone's Gmail address included).
///
/// Never across companies, so the same address at Google and at Microsoft are
/// two different people as far as this is concerned.
async fn tenant_for_login(
    state: &ControlState,
    identity: &Identity,
) -> Result<Option<String>, StoreError> {
    match &identity.microsoft_id {
        Some(id) => state.store().active_outlook_tenant_for_ms_id(id).await,
        None => {
            state
                .store()
                .active_gmail_tenant_for_email(&identity.email)
                .await
        }
    }
}

/// A high-entropy opaque token: session ids and CSRF state.
fn random_token() -> Result<String, std::io::Error> {
    let mut bytes = [0u8; RANDOM_BYTES];
    getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// First value for `name` in a form body, capped at [`MAX_FIELD`].
/// `form_urlencoded` never fails, so a garbled body is missing fields rather
/// than a rejection shape the page would have to render.
pub(crate) fn field(body: &Bytes, name: &str) -> String {
    field_capped(body, name, MAX_FIELD)
}

/// The same with the caller's own ceiling, for the two fields whose legitimate
/// length is not a label's: an address and the admin token. The cap is a bound
/// on work done before validation, so it is always set ABOVE what is valid and
/// the value's own check is what refuses it.
pub(crate) fn field_capped(body: &Bytes, name: &str, cap: usize) -> String {
    url::form_urlencoded::parse(body)
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.chars().take(cap).collect())
        .unwrap_or_default()
}

/// The `hint` `/reconnect` was given, if it is ONE bare address of at most
/// [`MAX_HINT`] characters; `None` otherwise, which is the same as no hint.
///
/// Ignored rather than refused: the hint is a convenience, and a link with a
/// mangled one should still reconnect (it just gets no account pre-selected and
/// no guard). The shape is [`is_email`]'s, the same refusals included (no angle
/// brackets, separators, quotes or control characters), at the longer ceiling.
fn login_hint(raw: &str) -> Option<String> {
    is_email_within(raw, MAX_HINT).then(|| raw.to_string())
}

/// Whether a submitted string is shaped like something we could mail.
///
/// NOT an RFC 5322 validator: that grammar accepts things no mail provider will
/// take and rejecting on it would turn a typo into a lecture. The question here
/// is only whether this could be an address, and the real check is whether the
/// invite arrives. What it does refuse is anything that is not one address:
/// two `@`, a domain with no dot, a control character, and the empty halves.
///
/// THE PUNCTUATION LIST IS THE INTERESTING PART. RFC 5322 has a `name-addr`
/// shape, so `ceo<attacker@evil.tld>` is one address by every test above: one
/// `@`, dotted domain, printable throughout. On the dashboard it reads as a
/// name the operator might recognize, and a provider that parses the shape
/// mails the invite to the part after the angle bracket. Separators go with it,
/// because a comma or a semicolon is how a second recipient gets in.
pub(crate) fn is_email(email: &str) -> bool {
    is_email_within(email, MAX_EMAIL)
}

/// [`is_email`] at a stated length ceiling.
fn is_email_within(email: &str, max: usize) -> bool {
    const REFUSED: &[char] = &['<', '>', ',', ';', ':', '"', '(', ')', '[', ']', '\\', '`'];
    if !(3..=max).contains(&email.len())
        || !email.bytes().all(|b| b.is_ascii_graphic())
        || email.contains(REFUSED)
    {
        return false;
    }
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

/// Every answer `POST /waitlist` gives, with the three headers that make it
/// readable from the site and cacheable nowhere.
fn waitlist_answer(origin: &str, status: StatusCode, body: &'static str) -> Response {
    (
        status,
        [
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, origin.to_string()),
            // The header above depends on who asked, so a cache that keyed on
            // the URL alone would hand one origin's answer to another.
            (header::VARY, "origin".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::CONTENT_TYPE, "application/json".to_string()),
        ],
        body,
    )
        .into_response()
}

/// First value for `name` in a raw query string.
fn param(query: Option<&str>, name: &str) -> Option<String> {
    url::form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

/// The shape of an authorization code: printable ASCII, no spaces, bounded.
/// A code carrying a control character is not a code, it is an injection into
/// whatever reads the next log line.
fn is_code(code: &str) -> bool {
    (1..=MAX_CODE).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_graphic())
}

/// OAuth error codes are short lowercase identifiers. Anything else is reported
/// generically: this string reaches a log line, and Google is not the only
/// party who can put it in the URL.
fn sanitize_error(error: &str) -> String {
    let ok = (1..=64).contains(&error.len())
        && error
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if ok {
        error.to_string()
    } else {
        "invalid_request".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_capped_form_fields() {
        let body = Bytes::from("label=Ada&invite=ABCD-EFGH");
        assert_eq!(field(&body, "label"), "Ada");
        assert_eq!(field(&body, "invite"), "ABCD-EFGH");
        assert_eq!(field(&body, "missing"), "");

        let long = Bytes::from(format!("label={}", "a".repeat(MAX_FIELD * 4)));
        assert_eq!(field(&long, "label").len(), MAX_FIELD);
    }

    #[test]
    fn reads_query_parameters() {
        assert_eq!(
            param(Some("code=abc&state=xyz"), "code").as_deref(),
            Some("abc")
        );
        assert_eq!(param(Some("a=1"), "code"), None);
        assert_eq!(param(None, "code"), None);
    }

    #[test]
    fn holds_an_authorization_code_to_a_shape() {
        assert!(is_code("4/0Ab_5-abcDEF"));
        assert!(!is_code(""));
        assert!(!is_code("with space"));
        assert!(!is_code("with\nnewline"));
        assert!(!is_code(&"a".repeat(MAX_CODE + 1)));
        // A Microsoft-shaped code: dotted, and longer than Google's ever are.
        let microsoft = format!(
            "1.AXcA{}.AgABAwEAAAApTwJmzXqdR4BN2miheQMYAgDs_wUA9P",
            "x".repeat(1400)
        );
        assert!(
            is_code(&microsoft),
            "a 1,450-character Microsoft code is a code"
        );
    }

    /// THE SETTLE ALWAYS RUNS: a guard given an outcome writes it; one that is
    /// dropped without one (an early return, or a panic unwinding through the
    /// completion task) writes a failed marker, so a waiting second press is
    /// never left on a placeholder that nothing will settle.
    #[test]
    fn the_settle_guard_writes_on_every_way_out() {
        use std::sync::{Arc, Mutex};
        let written: Arc<Mutex<Vec<SessionKind>>> = Arc::default();
        let sink = |w: &Arc<Mutex<Vec<SessionKind>>>| {
            let w = w.clone();
            move |k| w.lock().unwrap().push(k)
        };

        let mut given = SettleOnDrop::new(sink(&written));
        given.outcome = Some(SessionKind::AgentDone {
            redirect: "https://foo.authkit.app/x".into(),
        });
        drop(given);
        drop(SettleOnDrop::new(sink(&written)));
        let w2 = sink(&written);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _guard = SettleOnDrop::new(w2);
            panic!("mid-completion");
        }));
        assert!(panicked.is_err());

        assert_eq!(
            *written.lock().unwrap(),
            vec![
                SessionKind::AgentDone {
                    redirect: "https://foo.authkit.app/x".into()
                },
                SessionKind::AgentFailed { expired: false },
                SessionKind::AgentFailed { expired: false },
            ]
        );
    }

    #[test]
    fn holds_an_external_auth_id_to_a_shape() {
        for good in [
            "01J3X4Y5Z6A7B8C9D0E1F2G3H4",
            "a",
            "abc-DEF_123",
            &"a".repeat(MAX_EXTERNAL_AUTH_ID),
        ] {
            assert!(is_external_auth_id(good), "{good:?}");
        }
        for bad in [
            "",
            &"a".repeat(MAX_EXTERNAL_AUTH_ID + 1),
            "with space",
            "with\nnewline",
            "a.b",
            "a/b",
            "a\"b",
            "https://evil.test",
            "caf\u{e9}",
        ] {
            assert!(!is_external_auth_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn sanitizes_a_provider_error_before_it_reaches_a_log() {
        assert_eq!(sanitize_error("access_denied"), "access_denied");
        assert_eq!(sanitize_error("<script>"), "invalid_request");
        assert_eq!(sanitize_error(""), "invalid_request");
        assert_eq!(sanitize_error(&"a".repeat(100)), "invalid_request");
    }

    /// An address over the limit must come out over the limit. Truncating it
    /// to 254 would produce a different, perfectly valid address, and the
    /// invite would go to whoever owns it.
    #[test]
    fn reads_an_address_one_character_past_the_limit() {
        let long = format!("{}@example.com", "a".repeat(MAX_EMAIL));
        let body = Bytes::from(format!("email={long}"));
        let read = field_capped(&body, "email", MAX_EMAIL + 1);
        assert_eq!(read.len(), MAX_EMAIL + 1);
        assert!(!is_email(&read));
    }

    #[test]
    fn holds_a_submitted_address_to_a_shape() {
        for good in [
            "ada@example.com",
            "ada+hosted@mail.example.co.uk",
            "a@b.c",
            "ADA@EXAMPLE.COM",
        ] {
            assert!(is_email(good), "{good:?}");
        }
        for bad in [
            "",
            "ada",
            "ada@",
            "@example.com",
            "ada@example",
            "ada@.com",
            "ada@example.",
            "ada@@example.com",
            "ada@one.com,bob@two.com",
            "ada @example.com",
            "ada@example.com\n",
            "adaexample.com",
        ] {
            assert!(!is_email(bad), "{bad:?}");
        }
    }

    /// A hint is one bare address or nothing. Everything a crafted link could
    /// try to smuggle in through it is ignored rather than passed to Google.
    #[test]
    fn a_hint_is_one_bare_address_or_nothing() {
        assert_eq!(
            login_hint("ada@example.com").as_deref(),
            Some("ada@example.com")
        );
        assert_eq!(
            login_hint("ADA@Example.com").as_deref(),
            Some("ADA@Example.com")
        );
        let longest = format!(
            "{}@example.com",
            "a".repeat(MAX_HINT - "@example.com".len())
        );
        assert_eq!(longest.len(), MAX_HINT);
        assert!(login_hint(&longest).is_some());
        for bad in [
            "".to_string(),
            "ada".to_string(),
            "ada@example".to_string(),
            "ada@one.com,bob@two.com".to_string(),
            "Ada <ada@example.com>".to_string(),
            "ada@example.com\r\nSet-Cookie: x=1".to_string(),
            "ada@example.com\n".to_string(),
            " ada@example.com".to_string(),
            "ada@@example.com".to_string(),
            "\"><script>@x.com".to_string(),
            "ada@exämple.com".to_string(),
            format!("{longest}a"),
            "a".repeat(10_000),
        ] {
            assert_eq!(login_hint(&bad), None, "{bad:?}");
        }
    }

    #[test]
    fn random_tokens_are_high_entropy_and_distinct() {
        let a = random_token().unwrap();
        let b = random_token().unwrap();
        assert_ne!(a, b);
        // 32 bytes is 43 unpadded base64url characters.
        assert_eq!(a.len(), 43);
    }
}
