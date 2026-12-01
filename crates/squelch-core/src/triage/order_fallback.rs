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
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// The prefix every order key carries in `shipments.tracking_number`. Like the
/// store package keys it holds a `:`, which no sanitized carrier number can,
/// so the poller never sends it to a carrier.
pub const KEY_PREFIX: &str = "order:";

/// Sending domains that carry many unrelated stores' mail.
const RELAY_DOMAINS: &[&str] = &["shopifyemail.com"];

/// Organisation domains that are the platform itself, never a store's own.
const PLATFORM_DOMAINS: &[&str] = &["shopify.com", "shopifyemail.com", "shop.app"];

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

/// One shop on a platform and the domain it sells from: what an order link
/// `https://<domain>/<shop id>/orders/<token>` says.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Shop {
    /// The link host's organisation domain, as in a sender scope.
    pub domain: String,
    /// The platform's id for the shop, as in `store+<id>@t.shopifyemail.com`.
    pub id: String,
}

/// The shop two order rows would have to share for their senders to be one
/// store: one row's scope is a shop's platform address, the other's a company
/// domain. Only the question; a mail's [`shop_links`] answer it. `None` for
/// two companies, two shops, and any other full-address scope (freemail).
pub fn shop_between(a: &str, b: &str) -> Option<Shop> {
    let scope = |row_key: &str| {
        let (scope, _) = row_key.strip_prefix(KEY_PREFIX)?.rsplit_once(':')?;
        Some(scope.to_string())
    };
    let shop_id = |scope: &str| {
        let (local, domain) = scope.rsplit_once('@')?;
        let relay = RELAY_DOMAINS
            .iter()
            .any(|relay| domain == *relay || domain.ends_with(&format!(".{relay}")));
        let id = local.strip_prefix("store+")?;
        (relay && is_shop_id(id)).then(|| id.to_string())
    };
    let (a, b) = (scope(a)?, scope(b)?);
    let shop = |platform: &str, company: &str| {
        (!company.contains('@')).then_some(())?;
        Some(Shop {
            domain: company.to_string(),
            id: shop_id(platform)?,
        })
    };
    shop(&a, &b).or_else(|| shop(&b, &a))
}

fn is_shop_id(id: &str) -> bool {
    (5..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// The shops a mail's order links name. Read for a ROW'S own mail, whose
/// sender is the row's: another sender's mail can link to anything. It trusts
/// the link's whole organisation domain, and it does not know who wrote the
/// text around the link, so the caller wants one shop across the whole row.
pub fn shop_links(text: &str, html: &str) -> BTreeSet<Shop> {
    static LINK: OnceLock<Regex> = OnceLock::new();
    let link = LINK.get_or_init(|| rx(r#"https?://[^\s"'<>()\[\]]+"#));
    [text, html]
        .into_iter()
        .flat_map(|part| link.find_iter(part))
        .filter_map(|m| {
            let url = url::Url::parse(m.as_str()).ok()?;
            if url.scheme() != "https" {
                return None;
            }
            let mut path = url.path_segments()?;
            let (id, orders, token) = (path.next()?, path.next()?, path.next()?);
            let token_ok = token.len() >= 16 && token.bytes().all(|b| b.is_ascii_hexdigit());
            if !is_shop_id(id) || orders != "orders" || !token_ok {
                return None;
            }
            let domain = super::ghost::organisation_domain(url.host_str()?)?;
            (!PLATFORM_DOMAINS.contains(&domain.as_str())).then(|| Shop {
                domain,
                id: id.to_string(),
            })
        })
        .collect()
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
    fn only_a_shops_address_and_a_company_domain_can_be_one_store() {
        let of = |scope: &str| key(scope, "1001");
        let shop = of("store+111111@t.shopifyemail.com");
        let acme = Some(Shop {
            domain: "example.com".into(),
            id: "111111".into(),
        });
        assert_eq!(shop_between(&shop, &of("example.com")), acme);
        assert_eq!(shop_between(&of("example.com"), &shop), acme);
        for (a, b) in [
            (of("example.com"), of("example.net")),
            (shop.clone(), of("store+222222@t.shopifyemail.com")),
            (shop.clone(), of("acme@gmail.com")),
            (of("store+111111@notshopifyemail.com"), of("example.com")),
            (of("news@t.shopifyemail.com"), of("example.com")),
            (shop.clone(), "1Z999AA10123456784".to_string()),
        ] {
            assert_eq!(shop_between(&a, &b), None, "{a} {b}");
            assert_eq!(shop_between(&b, &a), None, "{b} {a}");
        }
    }

    #[test]
    fn an_order_link_names_the_shop_and_its_domain() {
        const TOKEN: &str = "00112233445566778899aabbccddeeff";
        let found = |text: &str, html: &str| -> Vec<(String, String)> {
            shop_links(text, html)
                .into_iter()
                .map(|s| (s.domain, s.id))
                .collect()
        };
        let link = format!("https://shop.example.com/111111/orders/{TOKEN}/authenticate?key=x");
        let one = [("example.com".to_string(), "111111".to_string())];
        assert_eq!(found(&format!("View your order ( {link} )"), ""), one);
        assert_eq!(found("", &format!("<a href=\"{link}\">View</a>")), one);
        for not in [
            format!("http://example.com/111111/orders/{TOKEN}"),
            format!("https://example.com/shop/orders/{TOKEN}"),
            format!("https://example.com/111111/pages/{TOKEN}"),
            "https://example.com/111111/orders/1001".to_string(),
            format!("https://example.com/x/111111/orders/{TOKEN}"),
            format!("https://click.example.net/?u=https://example.com/111111/orders/{TOKEN}"),
            format!("http://click.example.net/?u=https://example.com/111111/orders/{TOKEN}"),
            format!("https://checkout.shopify.com/111111/orders/{TOKEN}"),
            format!("example.com/111111/orders/{TOKEN}"),
        ] {
            assert!(found(&not, "").is_empty(), "{not}");
        }
        assert_eq!(
            found(
                &format!("https://example.com@evil.example.net/111111/orders/{TOKEN}"),
                ""
            ),
            [("example.net".to_string(), "111111".to_string())],
            "the host, not the user name before it"
        );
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
