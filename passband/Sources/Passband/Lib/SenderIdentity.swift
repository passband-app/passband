// Sender avatars + display names — deterministic and initials-based by default.
//
// PRIVACY: human correspondents are NEVER resolved over the network (no
// Gravatar, no favicon) — the human correspondent graph must not leave the
// device. The only exception is ROBOT/BRAND senders, which name a service
// rather than a person — in the local-part (no-reply@) or in the display name
// standing in for the domain ("Airbnb <express@airbnb.com>") — and those fetch
// the domain's favicon once.

import Foundation

/// Palette slots — 10 theme-aware pairs (see Palette.avatarPalette).
let avatarSlots = 10

/// The avatar palette as plain hex, one row per slot: (background, initials),
/// each with a light and a dark value. Spelled HERE, in a Foundation-only file,
/// because the iOS notification extension draws the same tiles and cannot load
/// SwiftUI's `Palette`; `Palette.avatarPalette` is built from this table.
let avatarHex: [(bg: (light: UInt32, dark: UInt32), fg: (light: UInt32, dark: UInt32))] = [
    ((0xD8E6F8, 0x24384F), (0x1C4E82, 0xA9CBF0)),
    ((0xDCE9E1, 0x22392E), (0x246148, 0x9AD3B6)),
    ((0xF3E2DC, 0x442C26), (0x8E4231, 0xEBA894)),
    ((0xE6E1F5, 0x2F2A4A), (0x4C3E9C, 0xB8ACF2)),
    ((0xF5EBD5, 0x3E2E1B), (0x7E5A16, 0xE2C078)),
    ((0xDCE7EE, 0x25333D), (0x2C5568, 0x9EC4D8)),
    ((0xEFDEE9, 0x3E2839), (0x83366A, 0xE0A6CD)),
    ((0xE0EAD8, 0x2A3726), (0x466A2E, 0xB4D69A)),
    ((0xE9E3DA, 0x37312A), (0x6A5540, 0xD3C0A6)),
    ((0xDDE0F0, 0x282C45), (0x3B4490, 0xAAB2EE)),
]

enum SenderID {
    struct Parsed {
        var name: String
        var addr: String
    }

    /// "Sarah Chen <sarah@acme.com>" -> ("Sarah Chen", "sarah@acme.com").
    ///
    /// Plain string scanning, not regex, deliberately: a row parses its sender
    /// several times over (name, initials, slot, robot verdict), so a long list
    /// ran thousands of `Regex` matches per frame and scrolling crawled.
    static func parse(_ sender: String) -> Parsed {
        let s = sender.trimmingCharacters(in: .whitespacesAndNewlines)

        // "Name <addr>" — take the LAST angle-bracket pair, which is what a
        // display name containing brackets would leave intact.
        if let open = s.lastIndex(of: "<"), let close = s.lastIndex(of: ">"), open < close {
            let addr = String(s[s.index(after: open)..<close])
                .trimmingCharacters(in: .whitespaces)
            if addr.contains("@") {
                let name = String(s[s.startIndex..<open])
                    .replacingOccurrences(of: "\"", with: "")
                    .replacingOccurrences(of: "'", with: "")
                    .trimmingCharacters(in: .whitespaces)
                return Parsed(name: name, addr: addr)
            }
        }

        // "Name addr@host" (no brackets): split on the last space when the tail
        // looks like an address.
        if let space = s.lastIndex(of: " ") {
            let tail = String(s[s.index(after: space)...])
            if tail.contains("@"), !tail.contains(" ") {
                let name = String(s[s.startIndex..<space])
                    .replacingOccurrences(of: "\"", with: "")
                    .replacingOccurrences(of: "'", with: "")
                    .trimmingCharacters(in: .whitespaces)
                return Parsed(name: name, addr: tail)
            }
        }

        // A bare address has no display name: callers treat a non-empty `name`
        // as a real one, and `initials` would render the domain's letters
        // ("jrivera97@gmail.com" -> "JC", the C of ".com").
        if s.contains("@") { return Parsed(name: "", addr: s) }
        return Parsed(name: s, addr: s)
    }

    /// Everything a row needs about a sender. Rows re-evaluate constantly
    /// (hover, selection, poll) and the derivation is pure, so `SenderCache`
    /// memoizes this by raw sender string.
    struct Resolved: Sendable {
        var displayName: String
        var initials: String
        var slot: Int
        var faviconDomain: String?
    }

    static func resolve(_ sender: String) -> Resolved {
        Resolved(
            displayName: displayName(sender),
            initials: initials(sender),
            slot: slot(sender),
            faviconDomain: eligibleFaviconDomain(sender))
    }

    /// Bare address (lowercased) from a sender string — the grouping key.
    static func address(_ sender: String) -> String {
        parse(sender).addr.lowercased()
    }

    /// The mailbox before the "@", with any "+tag" dropped. The ONE place this
    /// is spelled: initials, the robot and brand verdicts and both name rules
    /// all read the same local-part, and used to each extract it by hand.
    static func localPart(_ addr: String) -> String {
        let local = addr.split(separator: "@").first.map(String.init) ?? ""
        return local.split(separator: "+").first.map(String.init) ?? local
    }

    /// Split a comma-joined recipient list into its individual entries, each
    /// still in the "Name <addr>" shape `parse` expects.
    ///
    /// QUOTE- AND BRACKET-AWARE, because a display name is allowed to hold a
    /// comma: a plain `split(separator: ",")` turns `"Doe, John" <j@x.com>`
    /// into two nonsense recipients, and the sent page would name a person
    /// after the punctuation in their own address book entry.
    static func recipients(_ list: String) -> [String] {
        var out: [String] = []
        var current = ""
        var inQuotes = false
        var inAngle = false
        for ch in list {
            switch ch {
            case "\"" where !inAngle: inQuotes.toggle()
            case "<" where !inQuotes: inAngle = true
            case ">" where !inQuotes: inAngle = false
            case "," where !inQuotes && !inAngle:
                let token = current.trimmingCharacters(in: .whitespacesAndNewlines)
                if !token.isEmpty { out.append(token) }
                current = ""
                continue
            default: break
            }
            current.append(ch)
        }
        let tail = current.trimmingCharacters(in: .whitespacesAndNewlines)
        if !tail.isEmpty { out.append(tail) }
        return out
    }

    /// Up to two initials for a sender. THE SOURCE IS NEVER THE FULL ADDRESS —
    /// the domain leaks in otherwise ("jrivera97@gmail.com" -> "JC"). Order: a
    /// real display name, then the brand/robot label (so a row labelled
    /// "Corpnet" shows CO, not the IC of "info@corpnet.com"), then the
    /// local-part alone.
    static func initials(_ sender: String) -> String {
        let p = parse(sender)
        let local = localPart(p.addr)

        var source = p.name
        if source.isEmpty {
            let shown = displayName(sender)
            source = (!shown.isEmpty && shown.lowercased() != p.addr.lowercased()) ? shown : local
        }

        let words = source
            .split(whereSeparator: { $0 == " " || $0 == "." || $0 == "_" || $0 == "-" })
            .filter { $0.contains(where: { $0.isLetter || $0.isNumber }) }
        if words.count >= 2 {
            return (String(words[0].prefix(1)) + String(words[1].prefix(1))).uppercased()
        }
        if words.count == 1, words[0].count >= 2 {
            return String(words[0].prefix(2)).uppercased()
        }
        let fallback = local.first.map(String.init) ?? source.first.map(String.init) ?? "?"
        return fallback.uppercased()
    }

    /// Deterministic djb2 hash of the address (stable across sessions).
    private static func hashAddr(_ addr: String) -> UInt32 {
        let a = parse(addr).addr.lowercased()
        var h: UInt32 = 5381
        for scalar in a.unicodeScalars {
            h = (h &<< 5) &+ h &+ UInt32(truncatingIfNeeded: scalar.value)
        }
        return h
    }

    /// Palette slot 0..avatarSlots-1 for a sender, deterministic by address.
    static func slot(_ sender: String) -> Int { Int(hashAddr(sender) % UInt32(avatarSlots)) }

    // MARK: - robot / brand senders

    /// Robot local-part shapes (segment BEFORE any "+tag"). These are automated
    /// service mailboxes, not people — safe to resolve a favicon for.
    private static let robotLocals: Set<String> = [
        "no-reply", "noreply", "do-not-reply", "donotreply", "notification", "notifications",
        "alert", "alerts", "update", "updates", "news", "newsletter", "marketing", "mailer",
        "billing", "receipt", "receipts", "order", "orders", "team", "hello", "info", "support",
        "account", "accounts", "security", "admin", "service", "contact", "help", "feedback",
        "mail", "email", "invoice", "invoices", "statement", "statements", "confirmation",
        "confirmations", "tracking", "delivery", "digest", "bulletin",
    ]

    /// Two-part public suffixes, so `foo.co.uk` is not read as the site "co".
    /// NOT the full Public Suffix List — that is thousands of entries and a
    /// standing maintenance debt for what is, here, a favicon lookup and a
    /// fallback label. These are the ones a reader actually receives mail from;
    /// anything missed degrades to a slightly wrong label, never a crash.
    private static let compoundSuffixes: Set<String> = [
        "co.uk", "org.uk", "ac.uk", "gov.uk", "me.uk", "ltd.uk", "plc.uk",
        "com.au", "net.au", "org.au", "edu.au", "gov.au",
        "co.jp", "or.jp", "ne.jp", "ac.jp",
        "co.nz", "co.za", "co.in", "co.kr", "co.il", "co.th",
        "com.br", "com.mx", "com.sg", "com.tr", "com.cn", "com.hk", "com.tw",
        "com.ar", "com.co", "com.pl", "com.ua",
    ]

    /// Unambiguous automation markers, matched against the local-part with its
    /// separators SQUASHED ("no.reply.alerts", "billing-noreply"), which
    /// `robotLocals`' whole-local-part match misses. Narrow on purpose:
    /// segment-matching robotLocals' human-capable words (hello, info, support)
    /// would favicon-fetch a domain a HUMAN corresponds with.
    private static let robotMarkers = [
        "noreply", "donotreply", "mailerdaemon", "automailer", "automated", "autoconfirm",
    ]

    /// True if the sender's local-part (pre-"+tag") is a known robot shape.
    static func isRobot(_ sender: String) -> Bool {
        let base = localPart(parse(sender).addr).lowercased()
        if robotLocals.contains(base) { return true }
        // "no.reply.alerts" / "no_reply" / "billing-noreply" -> "...noreply..."
        let squashed = base.filter { $0.isLetter || $0.isNumber }
        return robotMarkers.contains { squashed.contains($0) }
    }

    /// Base domain for a favicon lookup: strip ONE leading mail-ish subdomain
    /// label, keeping a two-label minimum.
    static func faviconDomain(_ sender: String) -> String? {
        let addr = parse(sender).addr
        let parts = addr.split(separator: "@")
        guard parts.count >= 2 else { return nil }
        var host = String(parts[parts.count - 1]).lowercased()
        while host.hasSuffix(".") { host.removeLast() }
        guard host.contains(".") else { return nil }
        let labels = host.split(separator: ".").map(String.init)
        guard labels.count >= 2 else { return nil }

        // THE REGISTRABLE DOMAIN, not a whitelist of prefixes to peel. A list
        // of mail-ish words falls behind: `emails.dollar.com`, plural and
        // therefore not on it, would keep its subdomain, name Dollar Car
        // Rental "Emails", and ask an icon service about a host that has no
        // icon. Taking the last two labels has no list to fall behind: every
        // `<anything>.dollar.com` resolves to dollar.com, and the apex is also
        // far likelier to actually serve a favicon than a bulk-mail subdomain.
        let lastTwo = labels.suffix(2).joined(separator: ".")
        if labels.count >= 3, compoundSuffixes.contains(lastTwo) {
            return labels.suffix(3).joined(separator: ".")
        }
        return lastTwo
    }

    /// The brand's base label — the first label of the favicon domain.
    static func baseLabel(_ sender: String) -> String? {
        guard let domain = faviconDomain(sender) else { return nil }
        let first = domain.split(separator: ".").first.map(String.init) ?? ""
        return first.isEmpty ? nil : first
    }

    /// The base label as a NAME: each hyphen-separated word capitalized, the
    /// hyphens kept. "stripe" -> "Stripe", "t-mobile" -> "T-Mobile",
    /// "marks-and-spencer" -> "Marks-And-Spencer". `capitalizingFirst` alone
    /// gave "Marks-and-spencer", which reads as a typo.
    static func brandLabel(_ sender: String) -> String? {
        guard let base = baseLabel(sender) else { return nil }
        return base.split(separator: "-", omittingEmptySubsequences: false)
            .map { Fmt.capitalizingFirst(String($0)) }
            .joined(separator: "-")
    }

    /// The label of a SERVICE sender, or nil for a human: a brand shows its
    /// local-part as given ("eBay"), a robot mailbox its domain's label
    /// ("Stripe"). The one arm both name rules share, so a row and a banner
    /// agree about every service by construction.
    private static func serviceLabel(_ sender: String) -> String? {
        if isBrand(sender) {
            let local = localPart(parse(sender).addr)
            if !local.isEmpty { return local }
        }
        if isRobot(sender), let label = brandLabel(sender) { return label }
        return nil
    }

    /// Consumer mail hosts, where a display name matching the host asserts
    /// nothing at all: the domain belongs to the mailbox provider, not to the
    /// sender, so "Gmail <friend@gmail.com>" is a person with an odd display
    /// name and not a brand mailing you. Vetoed only for the DISPLAY-NAME arm
    /// below — a robot local-part at one of these is still a service.
    private static let consumerHosts: Set<String> = [
        "gmail.com", "googlemail.com", "outlook.com", "hotmail.com", "live.com", "msn.com",
        "yahoo.com", "ymail.com", "aol.com", "icloud.com", "me.com", "mac.com",
        "proton.me", "protonmail.com", "pm.me", "gmx.com", "gmx.net", "mail.com",
        "zoho.com", "fastmail.com", "hey.com", "yandex.com", "qq.com", "163.com",
        "126.com", "naver.com", "web.de", "t-online.de",
    ]

    /// The words of a brandable name, each folded to plain lowercase letters
    /// and digits: "Blue Apron" and "blue-apron" become the same two tokens,
    /// "Nestlé" and "nestle" the same one, "L'Oréal" and "loreal" the same one
    /// (the apostrophe is dropped INSIDE a token rather than splitting it).
    private static func nameTokens(_ s: String) -> [String] {
        s.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil)
            .split(whereSeparator: { $0.isWhitespace || $0 == "-" || $0 == "." || $0 == "_" })
            .map { $0.filter { $0.isLetter || $0.isNumber } }
            .filter { !$0.isEmpty }
    }

    /// True when the sender presents itself AS the brand rather than as a
    /// person, by either of the two ways mail actually does that:
    ///
    ///  1. the local-part equals the domain's base label ("eBay@eBay.com"), or
    ///  2. the DISPLAY NAME is the domain, word for word
    ///     ("Airbnb <express@airbnb.com>").
    ///
    /// (2) is the common shape and (1) alone missed it: bulk mail goes out from
    /// whatever routing mailbox the sender's ESP minted — express@, e@,
    /// news-2938@ — under the brand's own name, and none of those local-parts
    /// is on `robotLocals` either. So the brand went unrecognised and got a
    /// human's treatment: initials, and no logo anywhere it appeared.
    ///
    /// WORD FOR WORD is what keeps (2) inside the privacy rule, and the first
    /// cut of it — squashing both sides to letters and digits and comparing —
    /// was outside: it read "Jane Doe <jane@janedoe.com>" as a brand and sent
    /// janedoe.com off to the icon service, which is a private correspondent's
    /// domain leaving the device, the one thing this file exists to prevent.
    /// The freelancer, the consultant and the family domain are the COMMON
    /// shape of a personal address, not an edge case.
    ///
    /// The tokens are what tell the two apart, because the two register their
    /// domains differently and always have. A brand with a two-word name buys
    /// the hyphen — blue-apron.com, marks-and-spencer.co.uk, t-mobile.com — and
    /// its tokens line up with its name's. A person buys the concatenation —
    /// janedoe.com, bobsmith.com — and "Jane Doe" is two tokens against one.
    /// Same reason "Airbnb Support" is not the brand: three-vs-one.
    ///
    /// Matched against the label AND the whole domain, because some brands are
    /// named with the TLD attached and mean it ("Booking.com").
    ///
    /// WHAT IS STILL REACHABLE, stated plainly: a person whose ONE-WORD display
    /// name is their own registrable domain — "Anderson <john@anderson.com>".
    /// No shape available at this layer separates that from "Airbnb", and the
    /// signal that would (`sender_known`, the daemon's Sent-derived contacts)
    /// does not reach `Avatar`'s call sites yet. It is the narrowest form of
    /// the leak and it is a deliberate remainder, not an oversight.
    static func isBrand(_ sender: String) -> Bool {
        let parsed = parse(sender)
        guard let domain = faviconDomain(sender) else { return false }
        let base = domain.split(separator: ".").first.map(String.init) ?? ""
        guard !base.isEmpty else { return false }

        let local = localPart(parsed.addr)
        if !local.isEmpty, local.lowercased() == base { return true }

        guard !consumerHosts.contains(domain) else { return false }
        // `parse().name`, never `displayName` — displayName asks THIS question
        // on its way to an answer, and the two calling each other never returns.
        let name = nameTokens(parsed.name)
        guard !name.isEmpty else { return false }
        return name == nameTokens(base) || name == nameTokens(domain)
    }

    /// The name to SHOW for a sender, in a row:
    ///  1. A display name that differs from the raw address wins.
    ///  2. A service sender's label (`serviceLabel`): "eBay", "Stripe".
    ///  3. Otherwise the address as-is.
    /// Never emits "x@x.com"-style redundancy. A NOTIFICATION never takes
    /// step 3; see `readableName`.
    static func displayName(_ sender: String) -> String {
        let p = parse(sender)
        if !p.name.isEmpty, p.name.lowercased() != p.addr.lowercased() { return p.name }
        return serviceLabel(sender) ?? p.addr
    }

    // MARK: - notification names

    /// The name a NOTIFICATION shows for a sender. Never an address.
    ///
    /// `displayName` is the row's label, and a row may fall back to the raw
    /// address: it sits in a column with room, beside an avatar, and the
    /// address is at least exact. A banner is a different surface. Its title
    /// is a few words in bold on a lock screen or over somebody's work, and
    /// "bounce-1234-5678@em.brand.com" in that spot is not information, it is
    /// noise the person has to read past to reach the summary. So this walks
    /// the same evidence in the same order and REFUSES the last step, saying
    /// the most specific readable thing it can instead:
    ///
    ///  1. A display name that is a name (`usableName`): not a robot word
    ///     ("No Reply", "Notifications"), with any undecoded encoded-word
    ///     dropped and any address inside it replaced by what THAT address
    ///     reads as. A display name that is the domain spelled out
    ///     ("acme.com") is the brand and reads as one.
    ///  2. Otherwise the address alone (`addressLabel`): a brand's local-part
    ///     as given ("eBay"); a robot mailbox's domain label ("Stripe"); a
    ///     dotted human local-part humanized (sarah.chen@ -> "Sarah Chen");
    ///     anything else at a real domain, the domain's label ("Acme"); and
    ///     at a consumer mailbox with an opaque local-part, the local-part
    ///     alone ("jrivera97"), because "@gmail.com" names the provider and
    ///     not the sender.
    static func readableName(_ sender: String) -> String {
        let p = parse(sender)
        // No address at all ("Bob"): whatever was given IS the name.
        guard p.addr.contains("@") else { return p.name }
        if let name = usableName(p.name, addr: p.addr) { return name }
        return addressLabel(p.addr)
    }

    /// What a bare address reads as, when there is no name to go on.
    private static func addressLabel(_ addr: String) -> String {
        if let service = serviceLabel(addr) { return service }
        let local = localPart(addr)
        if let human = humanizedLocal(local) { return human }
        let label = brandLabel(addr)
        if let domain = faviconDomain(addr), !consumerHosts.contains(domain), let label {
            return label
        }
        return local.isEmpty ? (label ?? addr) : local
    }

    /// A display name that reads as a name, cleaned, or nil when it does not.
    ///
    /// Three cleanups, in this order. A trailing bracketed address is dropped
    /// ("Sarah Chen (sarah@acme.com)" keeps the name in front of it). An
    /// RFC 2047 encoded-word the daemon did not decode is dropped wherever it
    /// sits, because "=?UTF-8?Q?M=C3=BCller?=" is bytes and not a name. And an
    /// address left INSIDE the name is replaced by what that address reads
    /// as, not deleted: Google Groups relays "'sarah@acme.com' via Team", and
    /// deleting the word leaves "via Team", which names nobody. A lone "@"
    /// ("Sarah @ Acme") is punctuation and stays.
    private static func usableName(_ raw: String, addr: String) -> String? {
        var name = raw.trimmingCharacters(in: .whitespaces)

        // "(sarah@acme.com)" / "[sarah@acme.com]" / "<sarah@acme.com>" at the end.
        for (open, close) in [("(", ")"), ("[", "]"), ("<", ">")] {
            guard name.hasSuffix(close), let start = name.lastIndex(of: Character(open))
            else { continue }
            let inner = name[name.index(after: start)..<name.index(before: name.endIndex)]
            if isAddressShaped(String(inner)) {
                name = String(name[..<start]).trimmingCharacters(in: .whitespaces)
            }
        }

        let words = name.split(whereSeparator: { $0.isWhitespace }).map(String.init)
            .filter { !$0.contains("=?") }
            .map { word -> String in
                let bare = word.trimmingCharacters(in: CharacterSet(charactersIn: "()[]<>\"'"))
                return isAddressShaped(bare) ? addressLabel(bare) : word
            }
        name =
            words.joined(separator: " ")
            .trimmingCharacters(in: CharacterSet(charactersIn: "()[]<>\"' "))
        guard !name.isEmpty, name.contains(where: { $0.isLetter }) else { return nil }

        // A name that is only the robot word says nothing about WHO.
        let squashed = name.lowercased().filter { $0.isLetter || $0.isNumber }
        if robotLocals.contains(nameTokens(name).joined(separator: "-")) { return nil }
        if robotLocals.contains(squashed) { return nil }
        if robotMarkers.contains(where: { squashed.contains($0) }) { return nil }

        // The domain spelled out as the name is the brand: say it as one.
        if let host = addr.split(separator: "@").last.map({ String($0).lowercased() }),
            name.lowercased() == host || name.lowercased() == faviconDomain(addr),
            let label = brandLabel(addr)
        {
            return label
        }
        return name
    }

    /// "x@y.z": something on both sides of one "@", and a dot in the host.
    /// A lone "@" or "@acme" is not an address.
    private static func isAddressShaped(_ word: String) -> Bool {
        let parts = word.split(separator: "@", omittingEmptySubsequences: false)
        guard parts.count == 2, !parts[0].isEmpty, parts[1].contains(".") else { return false }
        return !parts[1].hasPrefix(".") && !parts[1].hasSuffix(".")
    }

    /// Mailbox ROLE words. A local-part built from these is a function, not a
    /// person, and humanizing it prints a fake employee in bold: "Account
    /// Security", "Customer Service", "Hr Team". These are the ones that show
    /// up joined by dots and dashes; the whole-local-part shapes are already
    /// `robotLocals`, and both sets veto.
    private static let roleWords: Set<String> = [
        "account", "accounts", "security", "order", "orders", "confirm", "confirmation",
        "confirmations", "customer", "customers", "service", "services", "ship", "shipping",
        "shipment", "shipments", "team", "hr", "it", "ops", "sales", "press", "legal", "privacy",
        "careers", "jobs", "recruiting", "talent", "payments", "payment", "billing", "invoice",
        "member", "members", "membership", "welcome", "verify", "verification", "auth", "login",
        "signin", "care", "success", "onboarding", "community", "events", "promo", "promotions",
        "offers", "deals", "rewards", "loyalty", "notify", "system", "robot", "bot", "daemon",
        "postmaster", "webmaster", "hostmaster", "abuse", "helpdesk", "servicedesk", "desk",
        "ticket", "tickets", "bounce", "bounces", "return", "returns", "refund", "refunds",
        "subscription", "subscriptions", "renewal", "renewals", "reminder", "reminders",
        "notice", "notices", "announce", "announcement", "announcements", "status", "report",
        "reports", "summary", "daily", "weekly", "monthly", "editor", "editorial", "store",
        "shop", "app", "apps", "web", "mobile", "partner", "partners", "affiliate",
        "affiliates", "finance", "accounting", "payroll", "benefits", "product", "engineering",
        "dev", "devops", "reply", "no", "do", "not", "auto", "noreply",
    ]

    /// "sarah.chen" / "sarah_chen" / "sarah-chen" -> "Sarah Chen". Two or three
    /// all-letter tokens, none of them a mailbox role word, or nothing: a
    /// digit, a lone token or a longer run is an identifier, not a name, and
    /// guessing at it would print "Jsmith" in bold. Only the shape a person
    /// types their own name in gets read as one.
    private static func humanizedLocal(_ local: String) -> String? {
        let tokens = local.lowercased()
            .split(whereSeparator: { $0 == "." || $0 == "_" || $0 == "-" })
            .map(String.init)
        guard (2...3).contains(tokens.count) else { return nil }
        guard tokens.allSatisfy({ !$0.isEmpty && $0.allSatisfy(\.isLetter) }) else { return nil }
        guard !tokens.contains(where: { robotLocals.contains($0) || roleWords.contains($0) })
        else { return nil }
        return tokens.map { $0.prefix(1).uppercased() + $0.dropFirst() }.joined(separator: " ")
    }

    /// DuckDuckGo icon service URL for a base domain.
    static func faviconURL(_ domain: String) -> URL? {
        URL(string: "https://icons.duckduckgo.com/ip3/\(logoDomain(domain)).ico")
    }

    /// Sending domains whose brand lives on a different site. Their apex
    /// serves no icon of its own, so every banner from them wore initials
    /// ("AW" for an AWS login code from login.awsapps.com). Only for the icon
    /// lookup: the label and the rule pattern still use the sending domain.
    /// Short on purpose; add a domain when its mail is seen wearing initials.
    static let logoAliases: [String: String] = [
        "awsapps.com": "aws.amazon.com",
        "signin.aws": "aws.amazon.com",
        "amazonaws.com": "aws.amazon.com",
    ]

    /// The domain to ask the icon service about for `domain`.
    static func logoDomain(_ domain: String) -> String {
        logoAliases[domain.lowercased()] ?? domain
    }

    /// The favicon domain to use for a sender, or nil when it must stay local
    /// (a human correspondent — never resolved over the network).
    static func eligibleFaviconDomain(_ sender: String) -> String? {
        (isRobot(sender) || isBrand(sender)) ? faviconDomain(sender) : nil
    }

    /// Turn a sender into a "*@domain" rule pattern.
    static func patternFromSender(_ sender: String) -> String {
        let addr = parse(sender).addr
        if let at = addr.lastIndex(of: "@") {
            return "*@" + String(addr[addr.index(after: at)...])
        }
        return addr
    }
}

// MARK: - favicon pacing

/// When a domain whose icon request got no answer may be asked again. ONE
/// CLOCK PER DOMAIN, not one per row: rows that each kept their own, and
/// started over on every remount, would send a struggling service more the
/// more it refused. A throttle (429) holds every domain.
struct FaviconPace {
    static let first: TimeInterval = 15
    static let longest: TimeInterval = 600
    static let throttleHold: TimeInterval = 300

    private var waits: [String: (until: Date, wait: TimeInterval)] = [:]
    private var heldUntil = Date.distantPast

    /// Seconds until `domain` may be asked; 0 is now.
    func delay(_ domain: String, now: Date = Date()) -> TimeInterval {
        let until = max(waits[domain]?.until ?? .distantPast, heldUntil)
        return max(0, until.timeIntervalSince(now))
    }

    mutating func noAnswer(_ domain: String, throttled: Bool, now: Date = Date()) {
        let wait = waits[domain].map { min($0.wait * 2, Self.longest) } ?? Self.first
        waits[domain] = (now.addingTimeInterval(wait), wait)
        if throttled { heldUntil = now.addingTimeInterval(Self.throttleHold) }
    }

    mutating func answered(_ domain: String) { waits[domain] = nil }
}

// MARK: - favicon verdict cache

/// Per-domain verdict, persisted in UserDefaults. "ok" = the image loaded;
/// "none" = the icon service answered and has no usable icon.
///
/// NO ANSWER IS NOT A VERDICT: a timeout, an offline moment or a rate-limit
/// says nothing about the domain, so it is never recorded (`answer`). Recorded,
/// one slow launch takes every logo off the board for a week. A real "none" is
/// not permanent either: it carries its timestamp and is asked again after
/// `failedRetry`.
@MainActor
final class FaviconCache {
    static let shared = FaviconCache()
    static let key = "passband.favicons"
    /// The stored form of a failure. Not "failed", which is what builds that
    /// recorded timeouts as failures wrote: see `init`.
    private static let storedNone = "none"
    private let defaults: UserDefaults
    /// How long a failure is trusted before the domain is worth another attempt.
    private static let failedRetry: TimeInterval = 7 * 24 * 60 * 60

    enum Verdict: String { case ok, failed }

    private enum Entry {
        case ok
        case failed(at: Date)
    }

    private var mem: [String: Entry] = [:]

    /// `defaults` is settable for the suite.
    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        guard let raw = defaults.dictionary(forKey: Self.key) else { return }
        for (domain, value) in raw {
            if let s = value as? String, s == Verdict.ok.rawValue {
                mem[domain] = .ok
            } else if let dict = value as? [String: Any],
                dict["v"] as? String == Self.storedNone,
                let t = dict["t"] as? Double
            {
                mem[domain] = .failed(at: Date(timeIntervalSince1970: t))
            }
            // Any "failed", bare or timestamped, may be a timeout, and nothing
            // in it says which: drop it and ask about the domain again.
        }
    }

    /// What an HTTP answer says about a domain, or nil when it says nothing
    /// (rate-limited, the service erroring) and is worth asking again.
    /// `usable`: the body decoded to a real image, not the blank fallback.
    nonisolated static func answer(status: Int, usable: Bool) -> Verdict? {
        switch status {
        case 200: usable ? .ok : .failed
        case 404, 410: .failed
        default: nil
        }
    }

    /// Cached verdict for a domain. nil when the domain is unresolved OR when its
    /// recorded failure has aged out — both mean "try again".
    func verdict(_ domain: String, now: Date = Date()) -> Verdict? {
        switch mem[domain] {
        case .none: return nil
        case .ok: return .ok
        case .failed(let at):
            return now.timeIntervalSince(at) < Self.failedRetry ? .failed : nil
        }
    }

    func record(_ domain: String, _ verdict: Verdict, now: Date = Date()) {
        switch verdict {
        case .ok:
            if case .ok = mem[domain] { return }
            mem[domain] = .ok
        case .failed:
            mem[domain] = .failed(at: now)
        }
        persist()
    }

    private func persist() {
        var out: [String: Any] = [:]
        for (domain, entry) in mem {
            switch entry {
            case .ok:
                out[domain] = Verdict.ok.rawValue
            case .failed(let at):
                out[domain] = ["v": Self.storedNone, "t": at.timeIntervalSince1970]
            }
        }
        defaults.set(out, forKey: Self.key)
    }
}


/// The memo table for `SenderID.resolve`. Main-actor isolated because that is
/// the only place rows render; `SenderID` itself stays nonisolated so pure
/// helpers can run off the main actor.
@MainActor
enum SenderCache {
    private static var cache = LRUMap<String, SenderID.Resolved>(limit: cap)
    /// Bound the table — a long session can see a lot of distinct senders.
    private static let cap = 4000

    static func resolved(_ sender: String) -> SenderID.Resolved {
        if let hit = cache.get(sender) { return hit }
        let value = SenderID.resolve(sender)
        cache.set(sender, value)
        return value
    }
}
