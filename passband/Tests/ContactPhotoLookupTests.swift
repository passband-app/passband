// Whose photo a sender may wear (Lib/ContactPhotoLookup.swift), on invented
// cards. Nothing here reads the machine's real Contacts.

import Foundation

@main
struct ContactPhotoLookupTests {
    nonisolated(unsafe) static var failures = 0

    static func check(_ ok: Bool, _ what: String) {
        if !ok {
            failures += 1
            print("FAIL: \(what)")
        }
    }

    typealias Card = ContactPhotoLookup.Card

    static func main() {
        let found = ContactPhotoLookup.index([
            Card(id: "nina", addresses: ["Nina@Larkhouse.example ", "nina@home.example"], hasPhoto: true),
            Card(id: "omar", addresses: ["omar@friends.example"], hasPhoto: false),
            Card(id: "blank", addresses: ["", "  "], hasPhoto: true),
        ])
        check(found["nina@larkhouse.example"] == "nina", "case and spaces do not matter")
        check(found["nina@home.example"] == "nina", "every address on a card matches")
        check(found["omar@friends.example"] == nil, "a card with no photo matches nothing")
        check(found[""] == nil && found.count == 2, "an empty address matches nothing")

        let shared = ContactPhotoLookup.index([
            Card(id: "a", addresses: ["home@family.example", "a@family.example"], hasPhoto: true),
            Card(id: "b", addresses: ["HOME@family.example"], hasPhoto: true),
        ])
        check(shared["home@family.example"] == nil, "an address two faces share wears neither")
        check(shared["a@family.example"] == "a", "their other addresses still match")

        let onePhoto = ContactPhotoLookup.index([
            Card(id: "a", addresses: ["home@family.example"], hasPhoto: true),
            Card(id: "b", addresses: ["home@family.example"], hasPhoto: false),
        ])
        check(onePhoto["home@family.example"] == "a", "a card with no photo does not block one that has it")

        let twice = ContactPhotoLookup.index([
            Card(id: "a", addresses: ["a@x.example", "A@x.example"], hasPhoto: true)
        ])
        check(twice["a@x.example"] == "a", "one card listing an address twice is still one card")

        // The name is the sender's to choose. Only the address may match.
        for sender in ["Nina <nina@impostor.example>", "\"nina@larkhouse.example\" <x@impostor.example>"] {
            let address = ContactPhotoLookup.normalized(SenderID.address(sender))
            check(found[address] == nil, "a borrowed name wears no photo: \(sender)")
        }
        // Dots and tags can be somebody else's mailbox.
        for near in ["ni.na@larkhouse.example", "nina+x@larkhouse.example", "nina@larkhouse.example.evil.example"] {
            check(found[ContactPhotoLookup.normalized(near)] == nil, "a near miss wears no photo: \(near)")
        }

        if failures > 0 {
            print("\(failures) contact photo checks failed")
            exit(1)
        }
        print("contact photo checks passed")
    }
}
