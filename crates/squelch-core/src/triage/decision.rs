//! Model-owned semantic decisions. Defaults support construction; validation is
//! mandatory before a decision becomes authoritative.
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

macro_rules! decision_enum {
    ($name:ident { $first:ident $(, $variant:ident)* $(,)? }) => {
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { #[default] $first, $($variant),* }
    };
}
decision_enum!(EmailKind {
    General,
    Correspondence,
    Editorial,
    Promotional,
    Bill,
    Receipt,
    FinancialUpdate,
    Delivery,
    EventReservation,
    AccountService,
    AuthenticationSecurity
});
decision_enum!(MessageDestination { Reading });
// What a Reading message is for the person reading it: a piece meant to be
// read like an article or post, or a promotion. Only meaningful when
// `destinations` holds Reading.
decision_enum!(ReadingKind { Content, Promotion });
decision_enum!(AttentionState {
    Informational,
    NeedsUser,
    WaitingOnOthers,
    Resolved
});
decision_enum!(ActionKind {
    Review,
    Reply,
    Pay,
    Decide,
    Attend,
    Other
});
// `security_alert` is no longer offered to the model (agent-triage-v12 split
// it into `account_change`, `app_grant` and `signin_receipt`); it stays so
// stored decisions still deserialize.
decision_enum!(AuthKind {
    Otp,
    PasswordReset,
    SignInLink,
    Verification,
    LoginAlert,
    SecurityAlert,
    AccountChange,
    AppGrant,
    SigninReceipt
});
impl AuthKind {
    /// The one kind a client sees for a message, picked by priority across
    /// `auth.kinds` (never `kinds[0]`). Codes and links the owner asked for
    /// win, then setup, then the alerts, receipts last. Every place that
    /// reads a sealed kind goes through this.
    pub fn priority_pick(kinds: &[AuthKind]) -> Option<AuthKind> {
        kinds.iter().copied().min_by_key(|kind| kind.priority())
    }

    fn priority(self) -> u8 {
        match self {
            AuthKind::Otp => 0,
            AuthKind::SignInLink => 1,
            AuthKind::PasswordReset => 2,
            AuthKind::Verification => 3,
            AuthKind::AccountChange => 4,
            AuthKind::AppGrant => 5,
            AuthKind::LoginAlert => 6,
            AuthKind::SecurityAlert => 7,
            AuthKind::SigninReceipt => 8,
        }
    }

    /// Whether mail of this kind (the priority-picked one) is placed in FYE
    /// by the model's attention pick, like any other mail. A kind names what
    /// the mail is; it is not a placement on its own.
    ///
    /// No for a code, sign-in link or reset the owner asked for (using it is
    /// the whole task, and it is gone in minutes), and for sign-in alerts and
    /// receipts (the Auth page's "That was me" card is where those are
    /// answered). Yes for setup, account changes and app grants, which can be
    /// news: a new account with the tax authority is not a password reset.
    /// The SQL form is `auth_kinds_skip_fye_pick_sql!`, pinned to this.
    pub fn takes_fye_pick(self) -> bool {
        match self {
            AuthKind::Verification | AuthKind::AccountChange | AuthKind::AppGrant => true,
            AuthKind::Otp
            | AuthKind::SignInLink
            | AuthKind::PasswordReset
            | AuthKind::LoginAlert
            | AuthKind::SecurityAlert
            | AuthKind::SigninReceipt => false,
        }
    }

    /// The snake_case name stored in decision JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            AuthKind::Otp => "otp",
            AuthKind::PasswordReset => "password_reset",
            AuthKind::SignInLink => "sign_in_link",
            AuthKind::Verification => "verification",
            AuthKind::LoginAlert => "login_alert",
            AuthKind::SecurityAlert => "security_alert",
            AuthKind::AccountChange => "account_change",
            AuthKind::AppGrant => "app_grant",
            AuthKind::SigninReceipt => "signin_receipt",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EvidenceRef {
    pub message_id: i64,
    /// A field or attachment location, never a quoted credential.
    pub location: String,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AuthAssessment {
    pub kinds: Vec<AuthKind>,
    pub evidence: Vec<EvidenceRef>,
    /// A takeover-class `account_change` (recovery email or phone, SIM or
    /// number, 2FA off or moved, password, account email). Only meaningful
    /// with `account_change`; validation normalizes it to false otherwise.
    #[serde(default)]
    pub critical: bool,
}
impl AuthAssessment {
    pub fn is_auth(&self) -> bool {
        !self.kinds.is_empty()
    }
    /// Whether the model's FYE pick places this mail: always for mail with
    /// no auth kind, else as [`AuthKind::takes_fye_pick`] says for the kind a
    /// client sees.
    pub fn takes_fye_pick(&self) -> bool {
        AuthKind::priority_pick(&self.kinds).is_none_or(AuthKind::takes_fye_pick)
    }
    /// A takeover-class account change. `critical` is normalized at decision
    /// time, and read through this so a stray flag beside another kind still
    /// means nothing. `auth_fye_sql!` is the SQL form.
    pub fn is_critical(&self) -> bool {
        self.critical && self.kinds.contains(&AuthKind::AccountChange)
    }
}
// What a cold pitch is after. `favor_ask` is a stranger asking for the
// owner's time or help (advice, an intro, a review) with nothing to sell.
decision_enum!(OutreachKind {
    Other,
    Sales,
    Recruiting,
    Investor,
    Partnership,
    Press,
    Services,
    FavorAsk
});
// How much of the pitch was written for this owner. `personal` asks
// something that would not make sense sent to anyone else; `templated` reads
// as personal, but its details are decoration (a public project or school
// anyone, or any model, can look up) and the pitch stands with them swapped
// out; `mail_merge` is plainly a sequence or campaign.
decision_enum!(OutreachShape {
    MailMerge,
    Templated,
    Personal
});
// Whether this owner would want to see this pitch, from what Passband knows
// about them. `Unlikely` is placed for them: never FYE, never a push
// (`OutreachAssessment::apply_gate`).
decision_enum!(OutreachWanted {
    Unsure,
    Likely,
    Unlikely
});

// Whether the text reads as generated by a language model. A guess: it is
// one input to the model's own `shape` and `wanted`, and the application
// never reads it, so it can neither hide a message nor hold a push.
decision_enum!(AiWritten {
    Unclear,
    Likely,
    Unlikely
});

/// Cold outreach: mail from a stranger the owner has never written to,
/// replied to, or been introduced to on the thread, written to get something
/// from them. WHETHER mail is cold is the application's call (`first_contact`
/// in the agent context, computed from stored mail, never from text); the
/// model only says what the pitch is and whether this owner wants it, and an
/// assessment on mail that is not first contact is dropped at commit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OutreachAssessment {
    pub kind: OutreachKind,
    /// Evidence, never a verdict: see [`AiWritten`]. Asked for before `shape`
    /// and `wanted`, which weigh it. An answer that leaves it out is unclear.
    #[serde(default)]
    pub ai_written: AiWritten,
    pub shape: OutreachShape,
    /// A follow-up in an unanswered sequence ("bumping this", "circling
    /// back"), as opposed to a first touch.
    pub follow_up: bool,
    pub wanted: OutreachWanted,
    /// Model-authored, short, never shown on /mcp.
    pub reason: String,
    /// Who the sender says they are, as the mail states it: their role and
    /// their organization. UNTRUSTED (the sender wrote it); the sender
    /// research reads it as a claim to check, never as a fact. Null when the
    /// mail does not say.
    pub claimed_role: Option<String>,
    pub claimed_organization: Option<String>,
    /// Set by the application, never the model: the assessment was made on
    /// first contact and CARRIED onto a later decision about the same message
    /// once the thread stopped being cold (the owner replied). Kept so the
    /// outreach history still counts the pitches the owner answered; it
    /// places nothing and labels nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carried: bool,
}

impl OutreachAssessment {
    /// The highest notification importance an unwanted pitch may carry:
    /// under the push threshold (`notify.min_importance`, 40).
    pub const UNWANTED_MAX_IMPORTANCE: u8 = 30;
    /// The highest an unsure pitch may carry: also under the push threshold,
    /// so a pitch the model could not call never interrupts. Where it is
    /// PLACED stays the model's call.
    pub const UNSURE_MAX_IMPORTANCE: u8 = 35;
    /// The longest a claimed role or organization may be.
    pub const MAX_CLAIM_CHARS: usize = 80;

    /// The application's half of outreach, run at commit after
    /// [`normalize`](super::agent::normalize_decision):
    ///
    /// - Mail that is not first contact is never placed as a pitch, whatever
    ///   the model said: someone the owner wrote to is never "cold". The
    ///   assessment made while it WAS first contact (`previous`) is carried,
    ///   marked [`carried`](Self::carried), so the outreach history keeps
    ///   counting the pitches the owner went on to answer.
    /// - An unsure pitch never pushes.
    /// - An unwanted pitch is Noise: not FYE, not Reading, no record (an
    ///   event in it would file it under Calendar and draw a suggested event,
    ///   an invoice under Billing), and never pushes.
    ///
    /// Both caps yield to a sender rule that asks to SEE this mail
    /// (`surface_rule`): the owner's own word outranks Passband's guess.
    pub fn apply_gate(
        decision: &mut MessageDecision,
        first_contact: bool,
        surface_rule: bool,
        previous: Option<&OutreachAssessment>,
    ) {
        if !first_contact {
            decision.outreach = previous.map(|assessment| OutreachAssessment {
                carried: true,
                ..assessment.clone()
            });
            return;
        }
        let Some(outreach) = &mut decision.outreach else {
            return;
        };
        outreach.carried = false;
        if surface_rule {
            return;
        }
        let cap = match outreach.wanted {
            OutreachWanted::Likely => return,
            OutreachWanted::Unsure => Self::UNSURE_MAX_IMPORTANCE,
            OutreachWanted::Unlikely => {
                decision.attention.show_in_fye = false;
                decision
                    .destinations
                    .retain(|d| *d != MessageDestination::Reading);
                decision.reading_kind = None;
                decision.ends = None;
                decision.records.clear();
                Self::UNWANTED_MAX_IMPORTANCE
            }
        };
        decision.notification.importance = decision.notification.importance.min(cap);
    }

    /// Whether this pitch may never push, whatever its score: the caps above
    /// are numbers, and the push threshold (`notify.min_importance`) can be
    /// set below them. A sender rule asking to see the mail is the caller's
    /// to check.
    pub fn holds_push(&self) -> bool {
        !self.carried && self.wanted != OutreachWanted::Likely
    }

    /// Who the sender says they are is text the SENDER wrote: one line each,
    /// cut to [`MAX_CLAIM_CHARS`](Self::MAX_CLAIM_CHARS), format and control
    /// characters dropped, blank as none. The prompt asks for this; here it
    /// holds.
    pub fn bound_claims(&mut self) {
        for claim in [&mut self.claimed_role, &mut self.claimed_organization] {
            *claim = claim.take().and_then(|text| {
                let line = text
                    .replace(super::text::LINE_SEPARATORS, " ")
                    .chars()
                    .filter(|c| {
                        c.is_whitespace()
                            || !(c.is_control() || crate::sync::sender_signals::is_format_char(*c))
                    })
                    .collect::<String>()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                (!line.is_empty())
                    .then(|| crate::text::truncate_chars(&line, Self::MAX_CLAIM_CHARS))
            });
        }
    }

    /// Whether this pitch is one the sender research looks into by itself:
    /// one written for this owner that triage could not call. A wanted one is
    /// already shown and an unwanted one already filed, so there a lookup
    /// changes nothing unless the owner asks for it.
    pub fn worth_research(&self) -> bool {
        !self.carried
            && self.shape == OutreachShape::Personal
            && self.wanted == OutreachWanted::Unsure
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccessAssessment {
    pub restricted: bool,
    pub reason: String,
    pub evidence: Vec<EvidenceRef>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SupportedTime {
    /// ISO date or RFC3339 timestamp. Do not invent a time for a date-only fact.
    pub value: String,
    pub timezone: Option<String>,
    pub source_message_id: i64,
    pub interpreted_relative: bool,
}
/// What a [`SupportedTime`] value says, once read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatedTime {
    /// A timestamp with an offset: one instant.
    Instant(DateTime<Utc>),
    /// A date and a time with NO offset: a local time, wherever the thing
    /// happens. This is how the triage agent writes most timed events (the
    /// zone name rides beside it in `timezone`), so a reader that only
    /// understands offsets understands a quarter of them.
    Local(chrono::NaiveDateTime),
    /// A date with no time.
    Day(chrono::NaiveDate),
}

impl SupportedTime {
    /// Read `value`. THE ONE PARSER for a stated time: `ends` is validated
    /// with it and smart clear reads every stored date with it, so the two
    /// cannot disagree about what counts as a time. `None` for anything else
    /// ("next Friday evening"), which a caller must treat as a time it cannot
    /// read, never as no time at all.
    pub fn stated(&self) -> Option<StatedTime> {
        let value = self.value.trim();
        if let Ok(at) = DateTime::parse_from_rfc3339(value) {
            return Some(StatedTime::Instant(at.with_timezone(&Utc)));
        }
        // With a `T` between the date and the time, or a space: the same
        // local time either way.
        for format in [
            "%Y-%m-%dT%H:%M:%S%.f",
            "%Y-%m-%dT%H:%M",
            "%Y-%m-%d %H:%M:%S%.f",
            "%Y-%m-%d %H:%M",
        ] {
            if let Ok(local) = chrono::NaiveDateTime::parse_from_str(value, format) {
                return Some(StatedTime::Local(local));
            }
        }
        chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .ok()
            .map(StatedTime::Day)
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AttentionFactors {
    pub urgency: f64,
    pub action_need: f64,
    pub personal_relevance: f64,
    pub importance: f64,
    pub attention_at: Option<SupportedTime>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AttentionAction {
    /// Existing action ID when updating; the executor assigns new IDs.
    pub id: Option<String>,
    pub kind: ActionKind,
    pub description: String,
    pub resolved: bool,
    pub due: Option<SupportedTime>,
    pub evidence: Vec<EvidenceRef>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ThreadAttentionDecision {
    pub show_in_fye: bool,
    pub state: AttentionState,
    pub actions: Vec<AttentionAction>,
    pub summary: String,
    pub factors: AttentionFactors,
    pub relevant_message_ids: Vec<i64>,
    pub evidence: Vec<EvidenceRef>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NotificationAdvice {
    #[serde(default)]
    pub login_code: Option<super::login_code::LoginCode>,
    pub importance: u8,
    pub title: String,
    pub body: String,
    pub reason: String,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RuleException {
    pub rule_id: i64,
    pub reason: String,
    pub evidence: Vec<EvidenceRef>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RelatedAttentionUpdate {
    pub thread_id: String,
    pub expected_revision: i64,
    pub attention: ThreadAttentionDecision,
    pub evidence: Vec<EvidenceRef>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RevisitRequest {
    pub at: DateTime<Utc>,
    pub reason: String,
}
/// The model's answer to a scheduled re-check: this message no longer needs
/// anything from the owner. Only a `revisit:` job may apply it, and only past
/// the store's rails (`store::sqlite::agent_triage::apply_done`); anywhere
/// else it is recorded in the decision and ignored. `reason` is model-authored
/// and untrusted: never logged, never put in a prompt.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DoneRequest {
    pub reason: String,
    pub evidence: Vec<EvidenceRef>,
}

decision_enum!(EventRecordKind {
    Other,
    Ticket,
    Travel,
    Reservation,
    Invite,
    Proposal
});
// `Committed` means the user already booked, bought, registered or accepted.
decision_enum!(EventCommitment {
    Unknown,
    Committed,
    Invited,
    Proposed
});
// What THIS message does to the event. `Agreed` is evidence the user accepted.
decision_enum!(EventChange {
    Created,
    Updated,
    Cancelled,
    Agreed
});
decision_enum!(LikelihoodBand {
    Maybe,
    Likely,
    Unlikely
});
/// The model's guess at an event's length. Never a fact: it is only emitted
/// when the mail states no end. `minutes` is signed so a nonsense value
/// deserializes and is laundered (`triage::ghost`) instead of failing the step.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DurationEstimate {
    pub minutes: i64,
    pub basis: String,
}
/// The identity verdict for one event record: the ghosts it was shown and
/// the one the model said it is. `same_as` counts only when it is in
/// `offered` (the store re-checks); None with ghosts offered is "a new
/// event", which keeps the record off every offered ghost.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventIdentity {
    #[serde(default)]
    pub offered: Vec<i64>,
    #[serde(default)]
    pub same_as: Option<i64>,
}
impl EventIdentity {
    /// The pick, only when it was one of the offered ghosts.
    pub fn pick(&self) -> Option<i64> {
        self.same_as.filter(|id| self.offered.contains(id))
    }
}
// What dealing with a message takes, in the model's words: the closed half
// of `EffortEstimate`. `reply` and `involved` are never a quick clear,
// whatever the seconds say (`crate::quick_clear`).
decision_enum!(EffortTask {
    Glance,
    Skim,
    QuickAction,
    Reply,
    LongRead,
    Involved
});
/// The model's estimate of how long the owner needs to be done with a
/// message, from opening it to closing it, including any quick step it asks
/// for. Never a fact: it prices a quick-clear queue, and a dwell history from
/// the owner's own looks beats it. `seconds` is signed so a nonsense value
/// deserializes and is laundered ([`EffortEstimate::sanitized`]) instead of
/// failing the step, the way [`DurationEstimate::minutes`] is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EffortEstimate {
    pub seconds: i64,
    pub task: EffortTask,
}
impl EffortEstimate {
    /// The most one estimate may claim: an hour. Past it the number says
    /// "long", and nothing reads it more finely than that.
    pub const MAX_SECONDS: i64 = 3_600;

    /// The estimate with its seconds clamped to `1..=MAX_SECONDS`, or `None`
    /// for one that claims no time at all (zero or negative): an estimate
    /// that cannot be true is no estimate.
    pub fn sanitized(self) -> Option<Self> {
        (self.seconds > 0).then(|| Self {
            seconds: self.seconds.min(Self::MAX_SECONDS),
            task: self.task,
        })
    }

    /// The seconds as a reader should take them, clamped again on read: a
    /// stored row may predate the clamp or have been written by hand.
    pub fn secs(&self) -> Option<u32> {
        (self.seconds > 0).then(|| self.seconds.min(Self::MAX_SECONDS) as u32)
    }
}
/// A prior for a non-committed event becoming a commitment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EventLikelihood {
    pub band: LikelihoodBand,
    pub reason: String,
}

/// Explicit facts only. No record proposal implicitly closes an obligation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordProposal {
    Bill {
        merchant: String,
        amount: Option<f64>,
        currency: Option<String>,
        due: Option<SupportedTime>,
        autopay: Option<bool>,
        evidence: Vec<EvidenceRef>,
    },
    Receipt {
        merchant: String,
        amount: Option<f64>,
        currency: Option<String>,
        evidence: Vec<EvidenceRef>,
    },
    /// `item_name`, `merchant` and `order_refs` arrived after decisions were
    /// already being stored, so each defaults: reconcile re-reads EVERY stored
    /// decision_json, and one that cannot deserialize fails the whole pass.
    /// Many-to-many on purpose: one box can carry several orders, and one order
    /// can ship in several boxes (several records, often several emails).
    Delivery {
        carrier: Option<String>,
        tracking_number: Option<String>,
        status: String,
        #[serde(default)]
        item_name: Option<String>,
        #[serde(default)]
        merchant: Option<String>,
        #[serde(default)]
        order_refs: Vec<String>,
        evidence: Vec<EvidenceRef>,
    },
    /// Every field after `location` arrived after decisions were already being
    /// stored, so each defaults, as on `Delivery`. `end` is a STATED end only;
    /// a guess lives in `duration_estimate` and is never promoted to `end`.
    Event {
        title: String,
        start: Option<SupportedTime>,
        location: Option<String>,
        #[serde(default)]
        end: Option<SupportedTime>,
        #[serde(default)]
        duration_estimate: Option<DurationEstimate>,
        #[serde(default)]
        event_kind: EventRecordKind,
        #[serde(default)]
        commitment: EventCommitment,
        #[serde(default)]
        change: EventChange,
        /// iCalendar UID, confirmation or booking numbers, event page URL.
        #[serde(default)]
        identity_refs: Vec<String>,
        #[serde(default)]
        likelihood: Option<EventLikelihood>,
        evidence: Vec<EvidenceRef>,
        /// Which existing ghost this record is, as a second model call judged
        /// it after the investigation (`triage::event_identity`). Never part
        /// of the agent's own schema: the worker fills it before the commit.
        /// None when nothing was asked (no candidate) or the call failed, and
        /// then the store's own rules decide.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity: Option<EventIdentity>,
    },
    FinancialUpdate {
        institution: String,
        description: String,
        evidence: Vec<EvidenceRef>,
    },
}
impl RecordProposal {
    pub fn evidence(&self) -> &[EvidenceRef] {
        match self {
            Self::Bill { evidence, .. }
            | Self::Receipt { evidence, .. }
            | Self::Delivery { evidence, .. }
            | Self::Event { evidence, .. }
            | Self::FinancialUpdate { evidence, .. } => evidence,
        }
    }
}
impl MessageDecision {
    /// Is this Reading message a PROMOTION rather than a piece to read? The
    /// model's own `reading_kind` when it gave one. Decisions stored before
    /// that field existed fall back to the kinds triage already gave them,
    /// the same fallback the clients apply: content is editorial and not
    /// promotional, so everything else is promotion only when it is
    /// positively marked promotional. An older row with neither kind is
    /// NEITHER here, which is the careful answer for a caller that clears
    /// promotions.
    pub fn is_reading_promotion(&self) -> bool {
        match self.reading_kind {
            Some(kind) => kind == ReadingKind::Promotion,
            None => {
                self.kinds.contains(&EmailKind::Promotional)
                    && !self.kinds.contains(&EmailKind::Editorial)
            }
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MessageDecision {
    pub kinds: Vec<EmailKind>,
    pub destinations: Vec<MessageDestination>,
    /// Arrived after decisions were already stored, so it defaults (see the
    /// note on `RecordProposal::Delivery`); older rows read as None and the
    /// client falls back to `kinds`.
    #[serde(default)]
    pub reading_kind: Option<ReadingKind>,
    /// When the offer, sale or event a Reading message is about ENDS, and only
    /// when the message itself says so. What lets smart clear clear an expired
    /// promotion from a stored fact instead of a second model call. Defaults
    /// for the reason `reading_kind` does: stored decisions predate it.
    #[serde(default)]
    pub ends: Option<SupportedTime>,
    pub summary: String,
    pub reason: String,
    pub auth: AuthAssessment,
    pub external_access: AccessAssessment,
    pub attention: ThreadAttentionDecision,
    pub records: Vec<RecordProposal>,
    pub related_updates: Vec<RelatedAttentionUpdate>,
    pub rule_exceptions: Vec<RuleException>,
    pub notification: NotificationAdvice,
    pub revisit: Option<RevisitRequest>,
    /// Arrived after decisions were already stored, so it defaults (see
    /// `reading_kind`).
    #[serde(default)]
    pub done: Option<DoneRequest>,
    /// How long dealing with this message takes, the model's estimate
    /// (agent-triage-v26). Defaults for the reason `reading_kind` does:
    /// every decision stored before v26 has none.
    #[serde(default)]
    pub effort: Option<EffortEstimate>,
    /// Cold outreach (agent-triage-v28). Null for everything else, and
    /// dropped at commit on mail that is not first contact
    /// ([`OutreachAssessment::apply_gate`]). Defaults for the reason
    /// `reading_kind` does.
    #[serde(default)]
    pub outreach: Option<OutreachAssessment>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One kind per message, by priority, never `kinds[0]`.
    #[test]
    fn the_client_kind_is_the_priority_pick() {
        use AuthKind::*;
        let order = [
            Otp,
            SignInLink,
            PasswordReset,
            Verification,
            AccountChange,
            AppGrant,
            LoginAlert,
            SecurityAlert,
            SigninReceipt,
        ];
        for (i, &high) in order.iter().enumerate() {
            for &low in &order[i + 1..] {
                assert_eq!(AuthKind::priority_pick(&[low, high]), Some(high));
                assert_eq!(AuthKind::priority_pick(&[high, low]), Some(high));
            }
        }
        assert_eq!(AuthKind::priority_pick(&[]), None);
        for kind in order {
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::json!(kind.as_str())
            );
        }
    }

    /// Stored v11 decisions carry `security_alert` and no `critical`.
    #[test]
    fn a_v11_auth_assessment_still_deserializes() {
        let stored: AuthAssessment = serde_json::from_value(serde_json::json!({
            "kinds": ["security_alert"],
            "evidence": [{"message_id": 7, "location": "body"}],
        }))
        .unwrap();
        assert_eq!(stored.kinds, vec![AuthKind::SecurityAlert]);
        assert!(!stored.critical);
        assert!(!stored.is_critical());
    }

    /// Reconcile re-reads every stored decision_json, so an `event` record
    /// written before the calendar fields existed must still deserialize, with
    /// each new field at its default.
    #[test]
    fn an_event_record_without_the_calendar_fields_still_deserializes() {
        let old = serde_json::json!({
            "kind": "event",
            "title": "Dinner",
            "start": {"value": "2026-10-03T19:30:00-04:00", "timezone": null,
                      "source_message_id": 7, "interpreted_relative": false},
            "location": "Via Carota",
            "evidence": [{"message_id": 7, "location": "body"}],
        });
        let record: RecordProposal = serde_json::from_value(old).unwrap();
        let RecordProposal::Event {
            title,
            end,
            duration_estimate,
            event_kind,
            commitment,
            change,
            identity_refs,
            likelihood,
            evidence,
            ..
        } = record
        else {
            panic!("not an event");
        };
        assert_eq!(title, "Dinner");
        assert_eq!(end, None);
        assert_eq!(duration_estimate, None);
        assert_eq!(event_kind, EventRecordKind::Other);
        assert_eq!(commitment, EventCommitment::Unknown);
        assert_eq!(change, EventChange::Created);
        assert!(identity_refs.is_empty());
        assert_eq!(likelihood, None);
        assert_eq!(evidence.len(), 1);
    }

    /// Reconcile re-reads every stored decision_json, so a decision written
    /// before `done` existed must still deserialize, with no done.
    #[test]
    fn a_decision_without_done_still_deserializes() {
        let mut old = serde_json::to_value(MessageDecision::default()).unwrap();
        old.as_object_mut().unwrap().remove("done").unwrap();
        let decision: MessageDecision = serde_json::from_value(old).unwrap();
        assert_eq!(decision.done, None);
    }

    /// Every decision stored before agent-triage-v26 has no `effort`.
    #[test]
    fn a_decision_without_effort_still_deserializes() {
        let mut old = serde_json::to_value(MessageDecision::default()).unwrap();
        old.as_object_mut().unwrap().remove("effort").unwrap();
        let decision: MessageDecision = serde_json::from_value(old).unwrap();
        assert_eq!(decision.effort, None);
    }

    #[test]
    fn an_effort_estimate_is_clamped_and_a_timeless_one_is_dropped() {
        let e = |seconds| EffortEstimate {
            seconds,
            task: EffortTask::Glance,
        };
        assert_eq!(e(8).sanitized(), Some(e(8)));
        assert_eq!(e(99_999).sanitized(), Some(e(EffortEstimate::MAX_SECONDS)));
        assert_eq!(e(0).sanitized(), None);
        assert_eq!(e(-5).sanitized(), None);
        // Clamped on read too, for a row that never went through the clamp.
        assert_eq!(e(99_999).secs(), Some(3_600));
        assert_eq!(e(-1).secs(), None);
        let json = serde_json::to_value(e(30)).unwrap();
        assert_eq!(json, serde_json::json!({"seconds": 30, "task": "glance"}));
        let quick: EffortEstimate =
            serde_json::from_value(serde_json::json!({"seconds": 20, "task": "quick_action"}))
                .unwrap();
        assert_eq!(quick.task, EffortTask::QuickAction);
    }

    #[test]
    fn an_event_record_with_the_calendar_fields_round_trips() {
        let record = RecordProposal::Event {
            title: "Show".into(),
            start: None,
            location: None,
            end: None,
            duration_estimate: Some(DurationEstimate {
                minutes: 150,
                basis: "doors 7, show 8".into(),
            }),
            event_kind: EventRecordKind::Ticket,
            commitment: EventCommitment::Committed,
            change: EventChange::Updated,
            identity_refs: vec!["ABC123".into()],
            likelihood: Some(EventLikelihood {
                band: LikelihoodBand::Likely,
                reason: "paid".into(),
            }),
            evidence: vec![],
            identity: None,
        };
        let json = serde_json::to_value(&record).unwrap();
        assert_eq!(json["event_kind"], "ticket");
        assert_eq!(json["commitment"], "committed");
        assert_eq!(json["change"], "updated");
        assert_eq!(json["likelihood"]["band"], "likely");
        assert_eq!(
            serde_json::from_value::<RecordProposal>(json).unwrap(),
            record
        );
    }
}
