//! Sender falloff: bulk mail from a sender whose every past decision was
//! quiet is triaged by a cheaper model.
//!
//! The rule is per ADDRESS, never per domain: a shop's receipts and its
//! promotions often share a domain and rarely an address.
//!
//! The cheaper model may only say "still quiet". An answer that would surface
//! the mail ([`surfaces`]) is thrown away and the usual model decides, at the
//! price of both calls.
//!
//! Background work only (`triage::batch`'s lane): arrivals always get the
//! usual model, and the cheaper model keeps a prompt cache of its own that
//! only pays for itself in a batch.

use super::decision::MessageDecision;

/// What the rule knows about a message and its sender.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Facts {
    /// The message carries `List-Unsubscribe`.
    pub bulk: bool,
    /// The owner has written to this sender.
    pub known_contact: bool,
    /// The owner has sent mail into this thread.
    pub replied_in_thread: bool,
    pub history: SenderHistory,
}

/// A sender's stored decisions, this message's own left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SenderHistory {
    /// How many there are.
    pub decided: u32,
    /// Whether any was loud ([`loud`]). A decision that cannot be read
    /// counts as loud.
    pub ever_loud: bool,
}

/// Whether this message goes to the cheaper model. With no loud decision
/// ever allowed, the streak of quiet ones is simply how many there are.
pub fn falls_off(facts: &Facts, streak: u32) -> bool {
    facts.bulk
        && !facts.known_contact
        && !facts.replied_in_thread
        && !facts.history.ever_loud
        && facts.history.decided >= streak
}

/// A decision the owner would have been shown or protected by: FYE, sealed,
/// or auth. `store`'s `sender_history` reads the same three fields in SQL;
/// keep them together.
pub fn loud(decision: &MessageDecision) -> bool {
    decision.attention.show_in_fye || decision.external_access.restricted || decision.auth.is_auth()
}

/// Whether a cheaper model's answer must be thrown away: a loud one, or one
/// that would push.
pub fn surfaces(decision: &MessageDecision, min_importance: u8) -> bool {
    loud(decision) || decision.notification.importance >= min_importance
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet_bulk() -> Facts {
        Facts {
            bulk: true,
            history: SenderHistory {
                decided: 3,
                ever_loud: false,
            },
            ..Default::default()
        }
    }

    #[test]
    fn only_bulk_mail_from_a_long_quiet_sender_falls_off() {
        assert!(falls_off(&quiet_bulk(), 3));
        let cases = [
            Facts {
                bulk: false,
                ..quiet_bulk()
            },
            Facts {
                known_contact: true,
                ..quiet_bulk()
            },
            Facts {
                replied_in_thread: true,
                ..quiet_bulk()
            },
            Facts {
                history: SenderHistory {
                    decided: 2,
                    ever_loud: false,
                },
                ..quiet_bulk()
            },
            Facts {
                history: SenderHistory {
                    decided: 300,
                    ever_loud: true,
                },
                ..quiet_bulk()
            },
        ];
        for facts in cases {
            assert!(!falls_off(&facts, 3), "{facts:?}");
        }
    }

    #[test]
    fn an_answer_that_surfaces_mail_is_never_kept() {
        let quiet = MessageDecision::default();
        assert!(!surfaces(&quiet, 50));
        let mut fye = quiet.clone();
        fye.attention.show_in_fye = true;
        let mut sealed = quiet.clone();
        sealed.external_access.restricted = true;
        let mut push = quiet.clone();
        push.notification.importance = 50;
        for decision in [&fye, &sealed, &push] {
            assert!(surfaces(decision, 50));
        }
        assert!(!loud(&push), "a push alone is not the history's loud");
    }
}
