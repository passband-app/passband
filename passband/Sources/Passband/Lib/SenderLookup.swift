// "Who is this?" on the contact card: what it may say about a sender, and
// the state of a lookup while the card is open. The view is in
// Views/ContactCard.swift; this half is free of SwiftUI and of the network,
// so it is tested against a daemon that is a few closures.

import Foundation
import Observation

// MARK: - what the card may say

extension SenderResearch.Result {
    /// Whether the daemon found this ADDRESS to be on the organization's own
    /// domain. Only its word counts, never the model's verdict on its own:
    /// anything else, a value this build does not know included, is no.
    var addressMatches: Bool { address == "domain_match" && verdict == .verified }

    /// The verdict to show: "verified" only says anything beside a match.
    var shownVerdict: SenderResearch.Verdict {
        verdict == .verified && !addressMatches ? .plausible : verdict
    }

    /// A check's status to show. Short of a match, a page that agrees is
    /// about whoever the sender NAMES, and must not read as confirming them.
    func shownStatus(_ check: SenderResearch.Check) -> SenderResearch.CheckStatus {
        check.status == .confirmed && !addressMatches ? .publicRecord : check.status
    }

    /// The organization's own site first, then the pages the checks rest on:
    /// http(s) only, each once, and never one carrying a user name, which is
    /// how a link reads as one site and opens another.
    var links: [URL] {
        var out: [URL] = []
        for raw in [organization.website].compactMap({ $0 }) + sources {
            guard let url = URL(string: raw), let scheme = url.scheme?.lowercased(),
                scheme == "https" || scheme == "http", url.user == nil, url.password == nil,
                url.host() != nil, !out.contains(url)
            else { continue }
            out.append(url)
        }
        return Array(out.prefix(4))
    }
}

enum SenderResearchText {
    /// Said first whenever the address is not shown to match. "Isn't shown"
    /// and no more: nothing here contradicts it either.
    static let addressNotShown =
        "This address isn't shown to belong to the person or organization below."
    /// Over the model's line about them, so it reads as about the name.
    static let aboutTheName = "What the web says about who they name"
    static let couldNotLookUp = "Couldn't look them up. Try again."
    static let stillRunning = "This is taking longer than usual. Check back in a few minutes."

    /// What a state with no result says in its place. nil offers the button.
    static func message(_ status: String) -> String? {
        switch status {
        case "unavailable": "Looking people up isn't available right now."
        case "paused": "Lookups are paused for up to an hour. Try again later."
        case "failed": "Couldn't look them up. Try again in a few minutes."
        case "capped": "That's all the lookups for today. Try again tomorrow."
        default: nil
        }
    }

    static func verdict(_ v: SenderResearch.Verdict) -> String {
        switch v {
        case .verified: "org domain matches"
        case .plausible: "plausible"
        case .unverified: "unverified"
        case .suspicious: "suspicious"
        }
    }

    /// What each verdict does and does not say. `verified` is held by the
    /// daemon to: their newest mail authenticates, their address is on the
    /// organization's own domain, and a source backs a claim.
    static func verdictHelp(_ v: SenderResearch.Verdict) -> String {
        switch v {
        case .verified:
            "Their newest email passed authentication, their address is on the organization's own domain, and a source backs a claim. It doesn't prove who wrote this."
        case .plausible:
            "What they say fits what the search found. That doesn't show it's really them."
        case .unverified: "The search found nothing to back what they say."
        case .suspicious: "Something the search found disagrees with what they say."
        }
    }

    static func checkHelp(_ s: SenderResearch.CheckStatus) -> String {
        switch s {
        case .confirmed: "A source supports this"
        case .publicRecord:
            "A source says this about the person or organization they name. It doesn't show that this is them."
        case .contradicted: "A source disagrees with this"
        case .not_found: "Nothing found either way"
        }
    }
}

// MARK: - the lookup

/// One open card's lookup. Everything it starts belongs to the subject it was
/// started for: a new subject cancels it, and nothing that comes back late is
/// written onto another sender's card, or another account's.
@MainActor
@Observable
final class SenderLookup {
    /// Who the card is about, and in which account's world. Both halves of
    /// the world move in an account switch, at different moments: the epoch
    /// as it begins, the account once the client points at the new daemon.
    struct Scope: Hashable, Sendable {
        var epoch: Int
        var account: UUID?
    }
    struct Subject: Hashable, Sendable {
        var scope: Scope
        var address: String
    }

    /// The daemon, and the world it is asked in.
    struct Door {
        var read: @Sendable (String) async throws -> SenderResearch
        var run: @Sendable (String) async throws -> SenderResearch
        /// Between two reads of a run in flight.
        var wait: @Sendable () async -> Void
        var scope: @MainActor () -> Scope
    }

    /// How many reads a run in flight is followed for. With the card's wait
    /// of four seconds this outlasts the daemon's own limit on the call.
    static let maxPolls = 45

    private(set) var subject: Subject?
    /// `nil` hides the section: an older daemon, a failed read, or nothing
    /// asked yet.
    private var research: SenderResearch?
    /// Said beside (or instead of) the result.
    private(set) var message: String?
    /// A lookup the owner started here is being waited on.
    private var asking = false
    /// A run outlasted the card's patience. It is no longer followed.
    private var stalled = false

    /// The one piece of work in flight, and its place in line: a task whose
    /// ticket is not the newest writes nothing.
    private(set) var task: Task<Void, Never>?
    private var ticket = 0
    private let door: Door

    init(door: Door) { self.door = door }

    /// What to draw for `subject`: nothing while this still holds another's,
    /// which is so for a moment after a change.
    func research(for subject: Subject) -> SenderResearch? {
        self.subject == subject ? research : nil
    }

    var isRunning: Bool { asking || (research?.status == "running" && !stalled) }

    /// Offered only when the daemon says a click would run a new lookup.
    /// Absent (a daemon from before the field) is no.
    var canLookAgain: Bool {
        guard let research, research.result != nil else { return false }
        return research.available && research.can_run == true && !isRunning
    }

    /// The card shows `subject` now: drop whatever it held and read.
    func open(_ subject: Subject) {
        close()
        self.subject = subject
        let ticket = ticket
        task = Task {
            guard let r = try? await door.read(subject.address), holds(ticket) else { return }
            show(r)
            await follow(subject, ticket)
        }
    }

    /// The card is gone. A lookup the daemon has started goes on there.
    func close() {
        task?.cancel()
        task = nil
        ticket += 1
        subject = nil
        research = nil
        message = nil
        asking = false
        stalled = false
    }

    /// The owner's click.
    func lookUp() {
        guard let subject, !isRunning, subject.scope == door.scope() else { return }
        task?.cancel()
        ticket += 1
        let ticket = ticket
        asking = true
        stalled = false
        message = nil
        task = Task {
            do {
                let r = try await door.run(subject.address)
                guard holds(ticket) else { return }
                show(r)
            } catch {
                guard holds(ticket) else { return }
                await recover(subject, ticket)
            }
            // A run that was already in flight (the click paid nothing), or
            // one that outlived the request that started it.
            await follow(subject, ticket)
            if holds(ticket) { asking = false }
        }
    }

    /// The request failed, which says nothing about the lookup: the daemon
    /// may be running it, or have finished it. Ask. With nothing running and
    /// no newer result it is a failure, and the button stays to try again.
    private func recover(_ subject: Subject, _ ticket: Int) async {
        let before = research?.researched_at
        let now = try? await door.read(subject.address)
        guard holds(ticket) else { return }
        guard let now else {
            message = SenderResearchText.couldNotLookUp
            return
        }
        show(now)
        if now.status != "running", message == nil,
            now.result == nil || now.researched_at == before
        {
            message = SenderResearchText.couldNotLookUp
        }
    }

    /// Check back on a run in flight for as long as one can take. A read
    /// that fails is one missed look, not the end of the lookup.
    private func follow(_ subject: Subject, _ ticket: Int) async {
        var polls = 0
        while holds(ticket), research?.status == "running", polls < Self.maxPolls {
            polls += 1
            await door.wait()
            guard holds(ticket) else { return }
            let r = try? await door.read(subject.address)
            guard holds(ticket) else { return }
            if let r { show(r) }
        }
        if holds(ticket), research?.status == "running" {
            stalled = true
            message = SenderResearchText.stillRunning
        }
    }

    /// Take what the daemon answered. A refusal to run (the cap, the pause)
    /// carries no result, and must not take away the one on screen.
    private func show(_ r: SenderResearch) {
        message = r.result == nil ? SenderResearchText.message(r.status) : nil
        if r.status == "capped" || r.status == "paused", research?.result != nil {
            research?.can_run = false
            return
        }
        research = r
    }

    /// Whether the work holding `ticket` may still write: it is the newest,
    /// nothing cancelled it, and the account it asked is still the live one
    /// (which can change before the card hears of it).
    private func holds(_ ticket: Int) -> Bool {
        ticket == self.ticket && !Task.isCancelled && subject?.scope == door.scope()
    }
}
