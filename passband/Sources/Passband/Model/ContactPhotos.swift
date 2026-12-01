// Contacts' photos for `Avatar`, in memory only. The rule for whose photo a
// sender gets is `ContactPhotoLookup`'s; this keeps the index and the loaded
// pictures, and reads both again when Contacts changes.

import Contacts
import Foundation
import Observation

@MainActor
@Observable
final class ContactPhotos {
    static let shared = ContactPhotos()

    /// Address to contact card. `Avatar` reads this, so every one on screen
    /// redraws when it changes, which is at launch and on an edit in Contacts.
    private var cards: [String: String] = [:]
    /// Moves with `cards`. A picture loaded before a change is never kept.
    private(set) var generation = 0

    @ObservationIgnored private var memo = AsyncMemo<String, PlatformImage?>(
        limit: 512, keep: { $0 != nil })
    @ObservationIgnored private var started = false
    @ObservationIgnored private var asked = false
    @ObservationIgnored private var refreshTask: Task<Void, Never>?

    private init() {}

    /// Read Contacts if we may, and otherwise ask, once, when `mayAsk`. Called
    /// on every poll with a mailbox on screen: during setup it would be one
    /// more question about nothing anybody can see yet. `mayAsk` is false while
    /// another one-time card or system dialog has the moment. The system keeps
    /// the answer, so an app that has one never asks again.
    func start(mayAsk: Bool) {
        // The fixture mailbox is not the user's, and neither are its people.
        guard !FixtureMode.isEnabled else { return }
        if !started {
            started = true
            NotificationCenter.default.addObserver(
                forName: .CNContactStoreDidChange, object: nil, queue: .main
            ) { _ in
                MainActor.assumeIsolated { ContactPhotos.shared.refresh(after: .seconds(1)) }
            }
            if ContactPhotoLookup.allowed { refresh() }
        }
        guard mayAsk, !asked,
            CNContactStore.authorizationStatus(for: .contacts) == .notDetermined
        else { return }
        asked = true
        Task {
            _ = try? await CNContactStore().requestAccess(for: .contacts)
            refresh()
        }
    }

    /// Read the index again. An edit can post a burst of changes, so each one
    /// replaces the read that was waiting.
    func refresh(after delay: Duration = .zero) {
        guard started, !FixtureMode.isEnabled else { return }
        refreshTask?.cancel()
        refreshTask = Task {
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled else { return }
            let allowed = ContactPhotoLookup.allowed
            let read = await Task.detached(priority: .utility) {
                ContactPhotoLookup.readIndex()
            }.value
            guard !Task.isCancelled else { return }
            // A failed read keeps what we have. Access taken away does not.
            guard let next = read ?? (allowed ? nil : [:]) else { return }
            memo.clear()
            cards = next
            generation += 1
        }
    }

    /// The contact card for this sender, if it has a photo.
    func card(for sender: String) -> String? {
        guard !FixtureMode.isEnabled, !cards.isEmpty else { return nil }
        return cards[ContactPhotoLookup.normalized(SenderCache.resolved(sender).address)]
    }

    /// The photo, if it is already loaded.
    func cached(_ sender: String) -> PlatformImage? {
        card(for: sender).flatMap { memo.cached($0) ?? nil }
    }

    func load(_ sender: String) async -> PlatformImage? {
        guard let card = card(for: sender) else { return nil }
        let asked = generation
        let image = await memo.resolve(card) {
            let data = await Task.detached(priority: .userInitiated) {
                ContactPhotoLookup.photo(card: card)
            }.value
            return data.flatMap { PlatformImage(data: $0) }
        }
        return asked == generation ? image : nil
    }
}
