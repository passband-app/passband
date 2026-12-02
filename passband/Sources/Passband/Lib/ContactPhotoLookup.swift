// Whose photo goes beside a sender: the one in the user's own Contacts.
//
// PRIVACY: this is the only place a person's picture comes from, and it is
// local. Nothing is asked of the network and nothing read here is sent or
// saved; see SenderIdentity for the rule it sits under. The system's own
// Contacts permission is the switch, so there is no setting of ours.
//
// BY EXACT ADDRESS, NEVER BY NAME. A display name is whatever the sender typed,
// so matching on it would let anybody called "Mom" wear Mom's face. An address
// on two cards with photos matches neither: the wrong face is worse than
// initials.
//
// Foundation and Contacts only, because the iOS notification extension
// compiles it too.

import Contacts
import Foundation

enum ContactPhotoLookup {
    /// The parts of a contact the rule reads, so it can be tested without a
    /// real address book.
    struct Card {
        let id: String
        let addresses: [String]
        let hasPhoto: Bool
    }

    /// Address to card, for every address exactly one card with a photo has.
    static func index(_ cards: [Card]) -> [String: String] {
        var owners: [String: Set<String>] = [:]
        for card in cards where card.hasPhoto {
            for address in card.addresses {
                let key = normalized(address)
                if !key.isEmpty { owners[key, default: []].insert(card.id) }
            }
        }
        return owners.compactMapValues { $0.count == 1 ? $0.first : nil }
    }

    /// One spelling for both sides of the match. Case only: dots and "+tags"
    /// make a different mailbox at some providers, and so a different person.
    static func normalized(_ address: String) -> String {
        address.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    /// Whether the user has let us read contacts. On iOS that includes
    /// choosing only some of them.
    static var allowed: Bool {
        switch CNContactStore.authorizationStatus(for: .contacts) {
        case .authorized: return true
        #if os(iOS)
            case .limited: return true
        #endif
        default: return false
        }
    }

    /// Every address with a photo. Slow with a big address book: never call it
    /// on the main thread. nil when Contacts could not be read.
    static func readIndex() -> [String: String]? {
        guard allowed else { return nil }
        let request = CNContactFetchRequest(keysToFetch: keys)
        var cards: [Card] = []
        do {
            try CNContactStore().enumerateContacts(with: request) { contact, _ in
                cards.append(card(contact))
            }
        } catch {
            return nil
        }
        return index(cards)
    }

    /// A card's small photo. Off the main thread, like `readIndex`.
    static func photo(card id: String) -> Data? {
        guard allowed else { return nil }
        let keys = [CNContactThumbnailImageDataKey as CNKeyDescriptor]
        return try? CNContactStore().unifiedContact(withIdentifier: id, keysToFetch: keys)
            .thumbnailImageData
    }

    /// One address's photo without reading the whole book, for the
    /// notification extension, which is a new process for most pushes.
    static func photo(address: String) -> Data? {
        let address = normalized(address)
        guard allowed, address.contains("@") else { return nil }
        // The system's match may be looser than ours, so `index` decides.
        let found = try? CNContactStore().unifiedContacts(
            matching: CNContact.predicateForContacts(matchingEmailAddress: address),
            keysToFetch: keys)
        return index((found ?? []).map(card))[address].flatMap(photo(card:))
    }

    private static var keys: [CNKeyDescriptor] {
        [CNContactEmailAddressesKey as CNKeyDescriptor, CNContactImageDataAvailableKey as CNKeyDescriptor]
    }

    private static func card(_ contact: CNContact) -> Card {
        Card(
            id: contact.identifier,
            addresses: contact.emailAddresses.map { $0.value as String },
            hasPhoto: contact.imageDataAvailable)
    }
}
