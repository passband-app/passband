// Small circular sender avatar. Somebody in the user's own Contacts wears their
// photo from there (`ContactPhotos`). Other people get initials over a
// deterministic theme-aware background derived from the sender string. Both are
// local, never a network fetch, because a remote avatar leaks the human
// correspondent graph.
// Service and company senders (no-reply@, order-update@, "Acme Support") get
// the domain favicon, fetched once per domain, or initials when there is none.

import SwiftUI

struct Avatar: View {
    let sender: String
    var size: CGFloat = 22
    /// Draw a subtle accent ring (e.g. a known contact).
    var known = false
    /// Resolve THIS domain's icon instead of asking `SenderIdentity` whether
    /// `sender` has earned one.
    ///
    /// The default (nil) is the privacy rule this file is built on: a human
    /// correspondent's domain never leaves the device. An override is a caller
    /// asserting it holds a domain that names a SERVICE, on evidence this view
    /// cannot see — the rules page passes one only for a whole-domain rule
    /// (`*@garmin.com`), which the owner wrote as a statement about a domain.
    /// A caller that cannot make that case must not pass this.
    var domainOverride: String?

    /// The image WITH its domain, so a view reused for another sender never
    /// draws the last one's logo.
    @State private var favicon: (domain: String, image: PlatformImage)?

    /// The contact photo WITH its sender and the index it came from, for the
    /// same reason, and so an edit in Contacts retires it.
    @State private var photo: (key: PhotoKey, image: PlatformImage)?

    private struct PhotoKey: Hashable {
        let sender: String
        let generation: Int
    }

    private var photoKey: PhotoKey {
        PhotoKey(sender: sender, generation: ContactPhotos.shared.generation)
    }

    /// An override names a domain, not a person, so it never wears a face.
    private var contactPhoto: PlatformImage? {
        guard domainOverride == nil, ContactPhotos.shared.card(for: sender) != nil else { return nil }
        if let photo, photo.key == photoKey { return photo.image }
        return ContactPhotos.shared.cached(sender)
    }

    private var resolved: SenderID.Resolved { SenderCache.resolved(sender) }
    private var domain: String? { domainOverride ?? resolved.faviconDomain }

    /// Prefer this frame's image, else a synchronous cache read: a row rebuilt
    /// because a selection flip switched which branch of a conditional modifier
    /// it lives in loses `@State`, and would flash initials for the frame
    /// `.task` takes to hand the same cached image back.
    private var image: PlatformImage? {
        guard let domain else { return nil }
        if let favicon, favicon.domain == domain { return favicon.image }
        return FaviconLoader.shared.cached(domain)
    }

    var body: some View {
        Group {
            if let contactPhoto {
                Image(platformImage: contactPhoto)
                    .resizable()
                    .interpolation(.high)
                    .aspectRatio(contentMode: .fill)
                    .frame(width: size, height: size)
                    .clipShape(Circle())
            } else if let favicon = image {
                Image(platformImage: favicon)
                    .resizable()
                    .interpolation(.high)
                    .aspectRatio(contentMode: .fit)
                    .frame(width: size, height: size)
                    .clipShape(RoundedRectangle(cornerRadius: size * 0.24, style: .continuous))
            } else {
                initialsAvatar
            }
        }
        .overlay {
            if known {
                Circle().strokeBorder(Palette.accent.opacity(0.6), lineWidth: 1.5)
            }
        }
        .help(sender)
        .task(id: domain) { await loadFavicon() }
        .task(id: photoKey) {
            let key = photoKey
            guard domainOverride == nil, let image = await ContactPhotos.shared.load(sender) else { return }
            if !Task.isCancelled { photo = (key, image) }
        }
    }

    private var initialsAvatar: some View {
        let r = resolved
        let colors = Palette.avatarPalette[r.slot % Palette.avatarPalette.count]
        return Text(r.initials)
            // Sized to the disc, not the type ramp: the caller picked the disc,
            // and initials that grew past it with density would crowd the rim.
            .font(.system(size: size * 0.42, weight: .semibold))
            .foregroundStyle(colors.fg)
            .frame(width: size, height: size)
            .background(Circle().fill(colors.bg))
    }

    private func loadFavicon() async {
        guard !FixtureMode.isEnabled else { return }
        guard let domain, let url = SenderID.faviconURL(domain) else { return }
        let loader = FaviconLoader.shared
        // Two tries at most: the icon service can be slow the first time it is
        // asked about a domain and quick the next. The cooldown belongs to the
        // DOMAIN, so each try waits it out first. Otherwise a row that arrived
        // mid-cooldown would spend its tries on requests never sent.
        for _ in 0..<2 {
            while let wait = loader.cooldown(domain) {
                guard (try? await Task.sleep(for: wait, clock: .continuous)) != nil else { return }
            }
            guard !Task.isCancelled, FaviconCache.shared.verdict(domain) != .failed else { return }
            if let image = await loader.load(url: url, domain: domain) {
                if !Task.isCancelled { favicon = (domain, image) }
                return
            }
        }
    }
}

/// Fetches + memoizes favicons: a loaded icon is kept in memory while there is
/// room. A "no icon" answer is persisted (see `FaviconCache`), which sender
/// avatars check before asking; a request that got no answer may be tried again after
/// `unansweredRetry`. Ephemeral session, no
/// cookies, no referrer.
@MainActor
final class FaviconLoader {
    static let shared = FaviconLoader()

    /// A logo per domain, so this only bounds how many distinct BRANDS a session
    /// keeps art for. Icons are tiny; the cap is here so the table cannot grow
    /// without end, not because it is expected to fill.
    private static let cacheMax = 512

    /// FAILURES ARE NOT MEMOIZED HERE: `FaviconCache` owns the negative verdict
    /// and ages it out after a week, so a domain that was merely offline stays
    /// re-fetchable rather than pinned dead for the life of the process.
    private let memo = AsyncMemo<String, PlatformImage?>(limit: cacheMax, keep: { $0 != nil })

    /// Seconds to leave a domain alone after a request got no answer, so
    /// scrolling while offline does not start a fetch per row.
    private static let unansweredRetry = Duration.seconds(60)
    /// `ContinuousClock`, not `Date`: setting the system clock back must not
    /// stretch a cooldown.
    private var unanswered: [String: ContinuousClock.Instant] = [:]

    private enum Outcome {
        case image(PlatformImage)
        case noIcon
        case unanswered
    }

    private let session = Sessions.ephemeral(timeout: 8, cookies: .neverSent)

    private init() {}

    /// Already-loaded image, no async hop — lets a rebuilt `Avatar` draw on its
    /// first frame.
    func cached(_ domain: String) -> PlatformImage? { memo.cached(domain) ?? nil }

    /// How long until `domain` may be asked about again, or nil when it may be
    /// asked now.
    func cooldown(_ domain: String) -> Duration? {
        guard let last = unanswered[domain] else { return nil }
        let left = Self.unansweredRetry - (ContinuousClock.now - last)
        return left > .zero ? left : nil
    }

    /// One fetch at a time per domain, joiners included. The outcome is
    /// recorded from INSIDE the fetch so it lands before any joiner resumes.
    func load(url: URL, domain: String) async -> PlatformImage? {
        await memo.resolve(domain) { [self] in
            guard cooldown(domain) == nil else { return nil }
            switch await Self.fetch(url, session) {
            case .image(let image):
                unanswered[domain] = nil
                FaviconCache.shared.record(domain, .ok)
                return image
            case .noIcon:
                unanswered[domain] = nil
                FaviconCache.shared.record(domain, .failed)
                return nil
            case .unanswered:
                unanswered[domain] = .now
                return nil
            }
        }
    }

    private static func fetch(_ url: URL, _ session: URLSession) async -> Outcome {
        var req = URLRequest(url: url)
        req.setValue("", forHTTPHeaderField: "Referer")
        guard let (data, response) = try? await session.data(for: req),
            let status = (response as? HTTPURLResponse)?.statusCode,
            SenderID.isIconVerdict(status: status)
        else { return .unanswered }
        // Blank/tiny responses (DDG's fallback) aren't real logos.
        guard status == 200, let image = PlatformImage(data: data),
            image.size.width > 1, image.size.height > 1
        else { return .noIcon }
        return .image(image)
    }
}
