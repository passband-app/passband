//! The last rung of package identity: the order itself.
//!
//! A delivery record files under, in order: a carrier tracking number (polled),
//! a store's own package id read from its mail ([`super::amazon`],
//! [`super::ebay`]), and, when the mail has neither, the ORDER: who sent it
//! and which order number it printed, keyed `order:<scope>:<order key>`. That
//! carries a purchase from "Order confirmed" to "Delivered" for any store that
//! never prints a tracking number, with no code per store.
//!
//! WHO SENT IT IS DECIDED BY CODE, not the model. The model names one store
//! four ways across one order's mail ("eBay (Acme Records, Inc.)", "acmerecords",
//! "acmerecords (eBay)"), so the scope is the authenticated sender
//! ([`super::ghost::sender_scope`]). A platform that sends every store's mail
//! from one domain (Shopify, `store+<id>@t.shopifyemail.com`) is scoped by the
//! full address instead, or every store's "#1001" would be one order.
//!
//! THE ORDER NUMBER IS THE MODEL'S, CHECKED BY CODE: it must appear in the
//! mail whole ([`mail_prints`]). A number the model invented, or read off a
//! different mail in the thread, keys nothing.
//!
//! One record keys one row: of its order numbers the mail prints, the one with
//! the smallest key, so the same set of numbers always picks the same order.
use crate::triage::text::rx;
use regex::Regex;
use std::sync::OnceLock;

/// The prefix every order key carries in `shipments.tracking_number`. Like the
/// store package keys it holds a `:`, which no sanitized carrier number can,
/// so the poller never sends it to a carrier.
pub const KEY_PREFIX: &str = "order:";

/// Sending domains that carry many unrelated stores' mail.
const RELAY_DOMAINS: &[&str] = &["shopifyemail.com"];

/// Is this a key [`key`] minted?
pub fn is_key(number: &str) -> bool {
    number.starts_with(KEY_PREFIX)
}

/// Whose order numbers a mail's are: its authenticated sender's domain, or
/// its full address when that domain is shared (freemail, a store platform).
/// `None` when the From domain did not authenticate: a stranger's mail never
/// opens or advances an order card.
pub fn order_scope(from_addr: &str, auth_pass: Option<bool>) -> Option<String> {
    let scope = super::ghost::sender_scope(from_addr, auth_pass)?;
    if RELAY_DOMAINS.contains(&scope.as_str()) {
        return Some(from_addr.trim().to_lowercase());
    }
    Some(scope)
}

/// The row key for one order of one sender.
pub fn key(scope: &str, order_key: &str) -> String {
    format!("{KEY_PREFIX}{scope}:{order_key}")
}

/// The order half of a row key [`key`] minted.
pub fn order_of(row_key: &str) -> Option<&str> {
    row_key
        .strip_prefix(KEY_PREFIX)?
        .rsplit_once(':')
        .map(|(_, order)| order)
}

/// May a package from one of these two rows' senders cover the other's order?
/// Only between a store's address on a platform ([`RELAY_DOMAINS`]) and a
/// domain of one organisation: the platform confirms, the store ships, or the
/// reverse. Two companies' domains never mix, two shops on a platform never
/// mix, and a freemail or other shared-domain address (a full address that is
/// not a platform's) joins nothing, whatever name it sends under.
pub fn platform_and_store(a: &str, b: &str) -> bool {
    let scope = |row_key: &str| {
        row_key
            .strip_prefix(KEY_PREFIX)
            .and_then(|rest| rest.rsplit_once(':'))
            .map(|(scope, _)| scope.to_string())
    };
    let platform = |scope: &str| {
        scope.rsplit_once('@').is_some_and(|(_, domain)| {
            RELAY_DOMAINS
                .iter()
                .any(|relay| domain == *relay || domain.ends_with(&format!(".{relay}")))
        })
    };
    let (Some(a), Some(b)) = (scope(a), scope(b)) else {
        return false;
    };
    (platform(&a) && !b.contains('@')) || (platform(&b) && !a.contains('@'))
}

/// Is this order key long enough to be looked for in ANOTHER sender's mail?
/// A store that numbers its orders from 1000 shares its four-digit numbers
/// with every other one, so those stay with the sender that printed them.
pub fn distinctive(order_key: &str) -> bool {
    usable(order_key) && order_key.chars().count() >= 5
}

/// Do two store names name one store? They are equal as merchant keys, or one
/// is the other's leading words: "Acme" and "Acme Systems", never "Acme" and
/// "Acmeville". Only ever asked about two mails that print one
/// [`distinctive`] order number; a name alone never joins anything.
pub fn same_store(a: &str, b: &str) -> bool {
    use super::order_link::merchant_key;
    let (x, y) = (merchant_key(a), merchant_key(b));
    if x.is_empty() || y.is_empty() {
        return false;
    }
    if x == y {
        return true;
    }
    let (a, b): (Vec<_>, Vec<_>) = (chunks(a).collect(), chunks(b).collect());
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short.iter().map(|w| w.chars().count()).sum::<usize>() >= 4 && long.starts_with(&short)
}

/// Can this order key identify an order? Four characters at least, one of
/// them a digit: "A1" or "ORDER" is not a purchase.
pub fn usable(order_key: &str) -> bool {
    order_key.len() >= 4 && order_key.bytes().any(|b| b.is_ascii_digit())
}

/// Letters-and-digits runs, upper-cased, in order: how both a mail and an
/// order number are compared.
fn chunks(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().flat_map(char::to_uppercase).collect())
}

/// The mail's tokens, for [`mail_prints`]: its text, and its HTML with the
/// markup taken out, so `width="1000"` is not a printed order #1000.
pub fn mail_tokens(text: &str, html: &str) -> Vec<String> {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let visible = TAG
        .get_or_init(|| rx(r"(?s)<[^>]*>"))
        .replace_all(html, " ");
    chunks(text).chain(chunks(&visible)).collect()
}

/// Does the mail print this order number whole? Its letter-and-digit runs
/// must appear as consecutive tokens of the mail, so "01-23456-78901" is found
/// in "Order #01-23456-78901" and "PO/2024/001" in "PO 2024/001", but "#5001"
/// is not in "#50019".
pub fn mail_prints(tokens: &[String], order_ref: &str) -> bool {
    let want: Vec<String> = chunks(order_ref).collect();
    !want.is_empty() && tokens.windows(want.len()).any(|w| w == want.as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_is_the_authenticated_sender() {
        assert_eq!(
            order_scope("orders@pillows.example.com", Some(true)).as_deref(),
            Some("example.com")
        );
        assert_eq!(
            order_scope("orders@status.example.org", Some(true)).as_deref(),
            Some("example.org"),
            "subdomains of one store are one store"
        );
        for auth in [None, Some(false)] {
            assert_eq!(order_scope("orders@pillows.example.com", auth), None);
        }
    }

    #[test]
    fn two_shopify_stores_are_two_scopes() {
        let tubes = order_scope("store+111111@t.shopifyemail.com", Some(true));
        let stamps = order_scope("store+222222@t.shopifyemail.com", Some(true));
        assert_eq!(tubes.as_deref(), Some("store+111111@t.shopifyemail.com"));
        assert_ne!(tubes, stamps);
    }

    #[test]
    fn the_key_names_sender_and_order() {
        let k = key("example.com", "4600000017");
        assert_eq!(k, "order:example.com:4600000017");
        assert!(is_key(&k));
        assert!(!is_key("ebay:1:2"));
    }

    #[test]
    fn an_order_key_reads_back_out_of_its_row_key() {
        let k = key("store+111111@t.shopifyemail.com", "AC26000017");
        assert_eq!(order_of(&k), Some("AC26000017"));
        assert_eq!(order_of("ebay:1:2"), None);
        assert_eq!(order_of("1Z999AA10123456784"), None);
    }

    #[test]
    fn only_a_platform_address_and_a_company_domain_mix() {
        let of = |scope: &str| key(scope, "AC26000017");
        let shop = of("store+111111@t.shopifyemail.com");
        assert!(platform_and_store(&shop, &of("example.com")));
        assert!(platform_and_store(&of("example.com"), &shop));
        for (a, b) in [
            (of("example.com"), of("example.net")),
            (shop.clone(), of("store+222222@t.shopifyemail.com")),
            (shop.clone(), of("acme@gmail.com")),
            (of("a@notshopifyemail.com"), of("example.com")),
            (shop.clone(), "1Z999AA10123456784".to_string()),
        ] {
            assert!(!platform_and_store(&a, &b), "{a} {b}");
            assert!(!platform_and_store(&b, &a), "{b} {a}");
        }
    }

    #[test]
    fn one_store_by_its_leading_words() {
        assert!(same_store("Acme", "Acme Systems"));
        assert!(same_store("ACME SYSTEMS", "acme"));
        assert!(same_store("Acme-Systems", "AcmeSystems"));
        assert!(!same_store("Acme", "Acmeville"), "not inside a word");
        assert!(
            !same_store("Systems", "Acme Systems"),
            "not a trailing word"
        );
        assert!(!same_store("Acme Audio", "Acme Systems"));
        assert!(!same_store("The", "The Pillow Shop"), "too short to say");
        assert!(!same_store("", "Acme") && !same_store("!", "?"));
    }

    #[test]
    fn a_four_digit_order_is_not_distinctive() {
        assert!(!distinctive("1001"));
        assert!(distinctive("50019"));
        assert!(!distinctive("ORDER"));
    }

    #[test]
    fn usable_orders_have_a_digit_and_some_length() {
        assert!(usable("5001"));
        assert!(!usable("A1"));
        assert!(!usable("ORDER"));
    }

    #[test]
    fn the_order_must_be_printed_whole() {
        let tokens = mail_tokens(
            "Order #50019 confirmed.",
            "<p>Order&nbsp;#01-23456-78901, $16.81.</p><td width=\"99999\">PO 2024/001</td>",
        );
        assert!(mail_prints(&tokens, "#50019"));
        assert!(mail_prints(&tokens, "01-23456-78901"));
        assert!(mail_prints(&tokens, "PO/2024/001"), "separators may differ");
        assert!(!mail_prints(&tokens, "5001"), "a prefix is not the order");
        assert!(!mail_prints(&tokens, "15386-01"), "nor a piece of one");
        assert!(!mail_prints(&tokens, "99999"), "markup is not printed");
        assert!(!mail_prints(&tokens, "77777"), "an invented order");
        assert!(!mail_prints(&tokens, "#"), "nothing to find");
    }
}
