// The passband palette. Every color is defined for BOTH appearances: on glass,
// ink has to be darker in light mode and lighter in dark than it would be on an
// opaque fill, because the material lets the backdrop's luminance through.
// The accent marks state, never decoration. Tier colors are fixed and never
// reused for chrome: coral overdue, amber deadline, green signal, lock auth.

import SwiftUI

/// The dark values the Mac and the phone do not share. The Mac's night is a
/// neutral charcoal page between smoked-steel sidebars, with the icon's
/// envelope blue and one touch of its peach; the phone keeps the blue-black
/// one. Light is the same on both.
private enum Night {
    #if os(macOS)
        static let accent = Color(hex: 0x58A8D6)
        static let accentInk = Color(hex: 0x8FCBEC)
        static let tint = Color(hex: 0x3D8FBD)
        static let reader = Color(hex: 0x1A1B1D)
        static let canvas = Color(hex: 0x151617)
    #else
        static let accent = Color(hex: 0x4E9BEA)
        static let accentInk = Color(hex: 0x82BAF5)
        static let tint = Color(hex: 0x2B7FD4)
        static let reader = Color(hex: 0x131A24)
        static let canvas = Color(hex: 0x0E141D)
    #endif
}

enum Palette {
    // MARK: - the accent

    /// The passband blue. Saturated on purpose.
    static let accent = Color(
        light: Color(hex: 0x2B7FD4), dark: Night.accent)
    /// Deeper blue for amounts, links and pressed states.
    static let accentInk = Color(
        light: Color(hex: 0x1C63AE), dark: Night.accentInk)
    /// The wash behind a selected row / CTA fill.
    static let accentSoft = Color(
        light: Color(hex: 0x2B7FD4).opacity(0.14),
        dark: Night.accent.opacity(0.20))

    /// The glass tint the app's own chrome uses. Alpha stays low: a tint this
    /// saturated stops being glass and becomes a blue box.
    static let glassTint = Color(
        light: Color(hex: 0x2B7FD4).opacity(0.10), dark: Night.tint.opacity(0.10))
    /// A stronger tint for surfaces that must read as "passband's own".
    static let glassTintStrong = Color(
        light: Color(hex: 0x2B7FD4).opacity(0.18), dark: Night.tint.opacity(0.18))

    /// The ground the Mac sitrep's mail sits on. In light, between the window
    /// backdrop and a glass card: a card's own value reads as white at the size
    /// of a page. Nearly opaque, so it is one colour down the page where the
    /// backdrop is not. Nothing in dark: the backdrop is the page there.
    static let pageGround = Color(
        light: Color(hex: 0xE0E8F2).opacity(0.85), dark: .clear)

    /// The tint over the sidebar material: passband blue by day, smoked steel
    /// by night.
    static let sidebar = Color(
        light: Color(hex: 0x2B7FD4).opacity(0.05), dark: Color(hex: 0x7D9AB2).opacity(0.10))

    /// The For-your-eyes count on the Mac: at night, the icon's peach, and
    /// nothing else wears it. By day it is a count like any other.
    static let bandSoft = Color(light: hairline, dark: Color(hex: 0xFFA35E).opacity(0.22))
    static let bandInk = Color(light: inkFaint, dark: Color(hex: 0xFFC59A))

    /// Search evidence is distinct from blue selection and unfinished status.
    static let searchMatch = Color(light: Color(hex: 0xFAEDC3), dark: Color(hex: 0x594B29))
    static let searchMatchInk = Color(light: Color(hex: 0x493B0D), dark: Color(hex: 0xFFF0BD))

    // MARK: - tier semantics

    /// past_due / overdue.
    static let danger = Color(light: Color(hex: 0xD6412F), dark: Color(hex: 0xFF7A68))
    static let dangerSoft = Color(hex: 0xD6412F).opacity(0.16)
    /// deadline.
    static let warn = Color(light: Color(hex: 0xB5761A), dark: Color(hex: 0xE8AC4C))
    static let warnSoft = Color(hex: 0xB5761A).opacity(0.16)
    /// signal / positive / synced.
    static let positive = Color(light: Color(hex: 0x1F7A4D), dark: Color(hex: 0x4FC08A))
    static let positiveSoft = Color(hex: 0x1F7A4D).opacity(0.16)
    /// sealed / auth.
    static let lock = Color(light: Color(hex: 0x5D4BD6), dark: Color(hex: 0x9B8CF5))
    static let lockSoft = Color(hex: 0x5D4BD6).opacity(0.16)

    static func tierColor(_ tier: Tier) -> Color {
        switch tier {
        case .pastDue: danger
        case .deadline: warn
        case .signal: positive
        case .noise: inkFaintest
        }
    }

    /// Importance -> color bucket. High importance leans hot.
    static func importanceColor(_ n: Int) -> Color {
        if n >= 85 { return danger }
        if n >= 70 { return warn }
        if n >= 40 { return ink }
        return inkDim
    }

    // MARK: - chart series

    // The usage page's marks. Each pair or ramp was run through a colour-
    // deficiency check against the pane it sits on, in both appearances, which
    // is why the dark steps are their own values rather than the accent's: the
    // accent's dark step is too light to sit inside a chart's lightness band.

    /// Mail in / mail out — a cool/warm pair that stays apart under every
    /// deficiency.
    static let chartIn = Color(light: Color(hex: 0x2B7FD4), dark: Color(hex: 0x3D8EDC))
    static let chartOut = Color(light: Color(hex: 0xC9682E), dark: Color(hex: 0xD6763C))
    /// The signal fill of the signal-to-noise stack: the tier green, at a step
    /// that clears a dark pane. Noise is the de-emphasis gray beside it.
    static let chartSignal = Color(light: Color(hex: 0x1F7A4D), dark: Color(hex: 0x3BA873))
    static let chartNoise = Color(
        light: Color(hex: 0x94A2B2).opacity(0.5), dark: Color(hex: 0x62707F).opacity(0.6))
    /// The pipeline's stages in pipeline order — stage 1, stage 2, the
    /// extractors — as one blue, light to dark: an ordered set gets a ramp,
    /// not three hues.
    static let chartStages: [Color] = [
        Color(light: Color(hex: 0x5E9EDC), dark: Color(hex: 0xA9CBF0)),
        Color(light: Color(hex: 0x2B7FD4), dark: Color(hex: 0x4E9BEA)),
        Color(light: Color(hex: 0x1C4E82), dark: Color(hex: 0x2C5F93)),
    ]

    // MARK: - ink ladder

    static let ink = Color(light: Color(hex: 0x141C26), dark: Color(hex: 0xE9EEF5))
    static let inkDim = Color(light: Color(hex: 0x455465), dark: Color(hex: 0xA8B4C4))
    static let inkFaint = Color(light: Color(hex: 0x6B7A8B), dark: Color(hex: 0x808E9F))
    static let inkFaintest = Color(light: Color(hex: 0x94A2B2), dark: Color(hex: 0x62707F))

    // MARK: - lines

    /// A hairline INSIDE a glass pane — ink-side, so it reads on the pane's own
    /// tint instead of dissolving into the specular edge.
    static let hairline = Color(
        light: Color(hex: 0x1E3246).opacity(0.12), dark: Color(hex: 0xFFFFFF).opacity(0.10))
    static let hairlineStrong = Color(
        light: Color(hex: 0x1E3246).opacity(0.20), dark: Color(hex: 0xFFFFFF).opacity(0.18))

    // MARK: - reading surface

    /// Long-form mail is a reading PAGE, not a glass panel: body copy must never
    /// sit on a busy wallpaper, so message cards stay solid.
    static let readerBackground = Color(
        light: Color(hex: 0xF7FAFD), dark: Night.reader)

    /// A Reading card whose newest mail is something to read rather than a
    /// promotion: a faint warm paper tint, so the pieces worth sitting down
    /// with stand apart from the offers without shouting.
    static let readingContent = Color(
        light: Color(hex: 0xC9A15A).opacity(0.32), dark: Color(hex: 0xE8CF9E).opacity(0.20))

    /// The stand-in canvas when glass has nothing to sample.
    static let canvas = Color(light: Color(hex: 0xEDF3FA), dark: Night.canvas)

    // MARK: - avatar palette

    /// Ten theme-aware pairs, picked deterministically by sender address.
    static let avatarPalette: [(bg: Color, fg: Color)] = avatarHex.map {
        (bg: Color(light: $0.bg.light, dark: $0.bg.dark), fg: Color(light: $0.fg.light, dark: $0.fg.dark))
    }

    /// THROUGH THE CACHE, not `SenderID.slot` directly: the slot is a parse of
    /// the address plus a hash of it, and this is asked once per message on
    /// every render of a surface that lists them — the reader's minimap asks for
    /// the whole thread. `SenderCache` already holds the answer for the avatar
    /// beside the same name.
    @MainActor
    static func avatarColors(for sender: String) -> (bg: Color, fg: Color) {
        avatarPalette[SenderCache.resolved(sender).slot % avatarPalette.count]
    }
}

// MARK: - color helpers

extension Color {
    /// Build a color from a 24-bit RGB literal.
    init(hex: UInt32) {
        self.init(
            .sRGB,
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255,
            opacity: 1)
    }

    /// A dynamic color that resolves per appearance.
    init(light: Color, dark: Color) {
        self = Platform.dynamicColor(light: light, dark: dark)
    }

    init(light: UInt32, dark: UInt32) {
        self.init(light: Color(hex: light), dark: Color(hex: dark))
    }
}
