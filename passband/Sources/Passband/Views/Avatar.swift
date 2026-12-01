// Small circular sender avatar. Human senders get initials over a deterministic
// theme-aware background derived from the sender string — local only, never a
// network fetch, because a remote avatar leaks the human correspondent graph.
// Robot/brand senders (no-reply@, notifications@, billing@) get the domain
// favicon, fetched once per domain, falling back to initials on failure.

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

    @State private var favicon: PlatformImage?
    @State private var failed = false

    private var resolved: SenderID.Resolved { SenderCache.resolved(sender) }
    private var domain: String? { domainOverride ?? resolved.faviconDomain }

    /// Prefer this frame's image, else a synchronous cache read: a row rebuilt
    /// because a selection flip switched which branch of a conditional modifier
    /// it lives in loses `@State`, and would flash initials for the frame
    /// `.task` takes to hand the same cached image back.
    private var image: PlatformImage? {
        favicon ?? domain.flatMap { FaviconLoader.shared.cached($0) }
    }

    var body: some View {
        Group {
            if let favicon = image, !failed {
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
        .task(id: sender) { await loadFavicon() }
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
        guard let domain else { return }
        guard let url = SenderID.faviconURL(domain) else { return }
        // NO ANSWER IS ASKED AGAIN, backing off, for as long as the row is
        // mounted: the board outlives every visit to it, so a row that gave up
        // at launch would wear initials until the app quit.
        var wait: Duration = .seconds(15)
        while !Task.isCancelled {
            // A domain known to have no icon never re-fetches.
            if FaviconCache.shared.verdict(domain) == .failed {
                failed = true
                return
            }
            if let image = await FaviconLoader.shared.load(url: url, domain: domain) {
                favicon = image
                return
            }
            if FaviconCache.shared.verdict(domain) == .failed { continue }
            do { try await Task.sleep(for: wait) } catch { return }
            wait = min(wait * 2, .seconds(600))
        }
    }
}

/// Fetches + memoizes favicons: one answered request per domain per launch, the
/// verdict persisted so a domain with no icon is not re-asked every session.
/// Ephemeral session, no cookies, no referrer.
@MainActor
final class FaviconLoader {
    static let shared = FaviconLoader()

    /// A logo per domain, so this only bounds how many distinct BRANDS a session
    /// keeps art for. Icons are tiny; the cap is here so the table cannot grow
    /// without end, not because it is expected to fill.
    private static let cacheMax = 512

    /// FAILURES ARE NOT MEMOIZED HERE: `FaviconCache` owns the negative verdict
    /// and ages it out after a week, and a fetch that got no answer has no
    /// verdict at all, so it stays re-fetchable.
    private let memo = AsyncMemo<String, PlatformImage?>(limit: cacheMax, keep: { $0 != nil })

    private let session = Sessions.ephemeral(timeout: 8, cookies: .neverSent)

    private init() {}

    /// Already-loaded image, no async hop — lets a rebuilt `Avatar` draw on its
    /// first frame.
    func cached(_ domain: String) -> PlatformImage? { memo.cached(domain) ?? nil }

    /// Fetch once per domain per launch, joiners included. The verdict is
    /// recorded from INSIDE the fetch so it lands before any joiner resumes.
    /// Nil with no `.failed` verdict means the service never answered.
    func load(url: URL, domain: String) async -> PlatformImage? {
        await memo.resolve(domain) { [session] in
            let (image, verdict) = await Self.fetch(url, session)
            if let verdict { FaviconCache.shared.record(domain, verdict) }
            return image
        }
    }

    private static func fetch(
        _ url: URL, _ session: URLSession
    ) async -> (PlatformImage?, FaviconCache.Verdict?) {
        var req = URLRequest(url: url)
        req.setValue("", forHTTPHeaderField: "Referer")
        guard let (data, response) = try? await session.data(for: req),
            let http = response as? HTTPURLResponse
        else { return (nil, nil) }
        // Blank/tiny responses (DDG's fallback) aren't real logos.
        let image = PlatformImage(data: data).flatMap {
            $0.size.width > 1 && $0.size.height > 1 ? $0 : nil
        }
        let verdict = FaviconCache.answer(status: http.statusCode, usable: image != nil)
        return (verdict == .ok ? image : nil, verdict)
    }
}
