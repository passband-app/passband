// The Visual Update's three scenes, in the language at the top of
// VignetteStage.swift. The one exception is colour: the app icon and the two
// contact photos keep their own, because their look is what the page is about.

import SwiftUI

// MARK: - home

/// THE NEW HOME: mail that needs you in a list, and records in a sidebar
/// beside it. Mail arrives at the top of the list, then a package's goes to
/// the sidebar instead. That is the whole lesson: where each kind lands.
///
/// The seam: each is checked off and leaves, the rows close up behind it, and
/// the page is the one the loop began on.
enum HomeScene: VignetteDrawing {
    /// Both have landed and neither has left.
    static let posterTime: Double = 2.7

    private static let window = CGRect(x: 14, y: 11, width: 212, height: 98)
    private static let sidebar: CGFloat = 162
    private static let top: CGFloat = 29
    private static let rowHeight: CGFloat = 15
    private static let recordHeight: CGFloat = 8

    private static let mailIn: Double = 0.45
    private static let recordIn: Double = 1.55
    private static let mailOut: Double = 3.0
    private static let recordOut: Double = 3.8

    private static let rows: [(tint: Int, sender: CGFloat, line: CGFloat)] = [
        (1, 24, 62), (2, 18, 48), (0, 28, 54), (1, 20, 66),
    ]

    static func draw(_ ctx: inout GraphicsContext, t: Double) {
        let shape = Path(roundedRect: window, cornerRadius: 8, style: .continuous)
        ctx.fill(shape, with: .color(VignettePalette.card.opacity(0.7)))
        var page = ctx
        page.clip(to: shape)
        page.fill(
            Path(CGRect(x: sidebar, y: top, width: window.maxX - sidebar, height: window.maxY - top)),
            with: .color(VignettePalette.phosphor.opacity(0.09)))
        // The headline, over the list and the sidebar both.
        VignetteKit.bar(
            &page, CGRect(x: window.minX + 10, y: window.minY + 7, width: 92, height: 4.4),
            VignettePalette.ink.opacity(0.85))
        page.fill(
            Path(CGRect(x: window.minX, y: top, width: window.width, height: 0.5)), with: .color(VignettePalette.edge))
        page.fill(
            Path(CGRect(x: sidebar, y: top, width: 0.5, height: window.maxY - top)), with: .color(VignettePalette.edge))
        drawList(page, t: t)
        drawRecords(page, t: t)
        ctx.stroke(shape, with: .color(VignettePalette.edge), lineWidth: 0.5)
    }

    /// How open the gap for an arrival is, how visible the arrival is, and how
    /// far its check is drawn. The gap opens first and closes last.
    private static func beat(_ t: Double, in start: Double, out end: Double) -> (gap: Double, shown: Double, check: Double) {
        let ease = VignetteClock.ease
        return (
            ease(t, start, start + 0.4) - ease(t, end + 0.5, end + 0.85),
            ease(t, start + 0.2, start + 0.6) - ease(t, end + 0.3, end + 0.6),
            ease(t, end, end + 0.22)
        )
    }

    private static func drawList(_ ctx: GraphicsContext, t: Double) {
        let new = beat(t, in: mailIn, out: mailOut)
        let first = top + 3
        for (index, row) in rows.enumerated() {
            drawRow(ctx, row, y: first + rowHeight * (CGFloat(index) + CGFloat(new.gap)), opacity: 1, lit: 0, check: 0)
        }
        drawRow(
            ctx, (0, 26, 58), y: first - 6 * CGFloat(1 - VignetteClock.ease(t, mailIn + 0.2, mailIn + 0.6)),
            opacity: new.shown, lit: 1 - VignetteClock.ease(t, 1.2, 1.5), check: new.check)
    }

    private static func drawRow(
        _ ctx: GraphicsContext, _ row: (tint: Int, sender: CGFloat, line: CGFloat), y: CGFloat, opacity: Double,
        lit: Double, check: Double
    ) {
        guard opacity > 0.01 else { return }
        var layer = ctx
        layer.opacity *= opacity
        let mid = y + rowHeight / 2 - 0.5
        let x = window.minX + 10
        if lit > 0 {
            layer.fill(
                Path(
                    roundedRect: CGRect(x: x - 5, y: y, width: sidebar - x, height: rowHeight - 1), cornerRadius: 3.5,
                    style: .continuous),
                with: .color(VignettePalette.phosphor.opacity(0.22 * lit)))
        }
        VignetteKit.avatar(&layer, center: CGPoint(x: x + 4, y: mid), diameter: 8, tint: row.tint, opacity: 0.9)
        VignetteKit.bar(
            &layer, CGRect(x: x + 13, y: mid - 1.4, width: row.sender, height: 2.8), VignettePalette.ink.opacity(0.85))
        VignetteKit.bar(
            &layer, CGRect(x: x + 18 + row.sender, y: mid - 1.2, width: row.line, height: 2.4), VignettePalette.dim)
        layer.fill(
            Path(CGRect(x: x, y: y + rowHeight - 0.5, width: sidebar - x - 8, height: 0.5)),
            with: .color(VignettePalette.edge))
        VignetteKit.check(&layer, center: CGPoint(x: sidebar - 13, y: mid), size: 2.8, progress: check)
    }

    /// Three sections. The package joins the middle one, and the last makes
    /// room for it.
    private static func drawRecords(_ ctx: GraphicsContext, t: Double) {
        let new = beat(t, in: recordIn, out: recordOut)
        let sections: [(title: CGFloat, records: [CGFloat])] = [(22, [34, 28]), (26, [30]), (18, [26])]
        var y = top + 7
        for (index, section) in sections.enumerated() {
            var layer = ctx
            let x = sidebar + 8
            layer.fill(
                Path(roundedRect: CGRect(x: x, y: y - 0.6, width: 4, height: 4), cornerRadius: 1.2),
                with: .color(VignettePalette.phosphor.opacity(0.8)))
            VignetteKit.bar(
                &layer, CGRect(x: x + 7, y: y, width: section.title, height: 2.8), VignettePalette.ink.opacity(0.8))
            y += recordHeight
            if index == 1 {
                drawRecord(
                    ctx, 36, y: y - 4 * CGFloat(1 - VignetteClock.ease(t, recordIn + 0.2, recordIn + 0.6)),
                    opacity: new.shown, lit: 1 - VignetteClock.ease(t, 2.3, 2.6), check: new.check)
                y += recordHeight * CGFloat(new.gap)
            }
            for width in section.records {
                drawRecord(ctx, width, y: y, opacity: 1, lit: 0, check: 0)
                y += recordHeight
            }
            y += 3.5
        }
    }

    private static func drawRecord(
        _ ctx: GraphicsContext, _ width: CGFloat, y: CGFloat, opacity: Double, lit: Double, check: Double
    ) {
        guard opacity > 0.01 else { return }
        var layer = ctx
        layer.opacity *= opacity
        let x = sidebar + 8
        if lit > 0 {
            layer.fill(
                Path(
                    roundedRect: CGRect(x: x - 3, y: y - 2.2, width: window.maxX - x - 2, height: recordHeight - 1),
                    cornerRadius: 2.5, style: .continuous),
                with: .color(VignettePalette.phosphor.opacity(0.28 * lit)))
        }
        VignetteKit.bar(
            &layer, CGRect(x: x, y: y, width: width, height: 2.4),
            lit > 0.5 ? VignettePalette.ink.opacity(0.85) : VignettePalette.dim)
        VignetteKit.check(&layer, center: CGPoint(x: window.maxX - 9, y: y + 1.2), size: 2.2, progress: check)
    }
}

// MARK: - app icon

/// THE NEW ICON, in a row of other apps. Its bars drop, then tune back in from
/// the middle out, the passband rises with them, and the flap's edge lights
/// up. The shapes are the icon's own (Passband.icon/Assets, 1024 canvas).
///
/// The seam: it starts and ends as the finished icon.
enum AppIconScene: VignetteDrawing {
    /// The finished icon.
    static let posterTime: Double = 0.2

    private static let side: CGFloat = 84
    private static let tops: [CGFloat] = [672.58, 613.51, 465.68, 401.61, 465.68, 613.51, 672.58]
    private static let barBase: CGFloat = 722.2
    private static let floor: CGFloat = 680.4

    static func draw(_ ctx: inout GraphicsContext, t: Double) {
        let ease = VignetteClock.ease
        for x: CGFloat in [10, 182] {
            let tile = Path(roundedRect: CGRect(x: x, y: 36, width: 48, height: 48), cornerRadius: 11, style: .continuous)
            ctx.fill(tile, with: .color(VignettePalette.faint))
            ctx.stroke(tile, with: .color(VignettePalette.edge), lineWidth: 0.5)
        }

        let fall = ease(t, 0.5, 0.95)
        let settle = ease(t, 2.35, 2.65) - ease(t, 2.9, 3.4)
        var icon = ctx
        icon.translateBy(x: 120, y: 60)
        icon.scaleBy(x: 1 + 0.04 * CGFloat(settle), y: 1 + 0.04 * CGFloat(settle))
        icon.translateBy(x: -side / 2, y: -side / 2)

        let tile = Path(roundedRect: CGRect(x: 0, y: 0, width: side, height: side), cornerRadius: side * 0.225, style: .continuous)
        var lifted = icon
        lifted.addFilter(.shadow(color: VignettePalette.phosphor.opacity(0.22 + 0.4 * settle), radius: 9))
        lifted.fill(
            tile,
            with: .linearGradient(
                Gradient(colors: [Color(hex: 0xF4F2EB), Color(hex: 0xDDDAD2)]),
                startPoint: .zero, endPoint: CGPoint(x: 0, y: side)))

        // Into the icon's own canvas, and its layers' shared transform.
        icon.scaleBy(x: side / 1024, y: side / 1024)
        icon.translateBy(x: 512, y: 522)
        icon.scaleBy(x: 1.0605, y: 1.0605)
        icon.translateBy(x: -512, y: -522)

        let body = Path(roundedRect: CGRect(x: 164.4, y: 297.6, width: 695.2, height: 448.8), cornerRadius: 66)
        icon.fill(
            body,
            with: .linearGradient(
                Gradient(colors: [Color(hex: 0x3D8FBD), Color(hex: 0x16577A)]),
                startPoint: CGPoint(x: 0, y: 297.6), endPoint: CGPoint(x: 0, y: 746.4)))

        let lift = 1 - 0.45 * fall * (1 - ease(t, 1.1, 1.95))
        icon.fill(
            band(lift),
            with: .linearGradient(
                Gradient(stops: [
                    .init(color: Color(hex: 0xFFCF9E), location: 0),
                    .init(color: Color(hex: 0xFB9F84), location: 0.6),
                    .init(color: Color(hex: 0xEF8A8A), location: 1),
                ]),
                startPoint: CGPoint(x: 0, y: 383.4), endPoint: CGPoint(x: 0, y: 746.4)))

        for (index, top) in tops.enumerated() {
            let start = 1.1 + 0.17 * Double(abs(index - 3))
            let rise = ease(t, start, start + 0.4)
            let level = 1 - fall * (1 - rise)
            let height = VignetteClock.mix(35.2, barBase - top, level)
            let hot = ease(t, start, start + 0.25) - ease(t, start + 0.4, start + 0.9)
            icon.fill(
                Path(
                    roundedRect: CGRect(
                        x: 269.84 + 71.545 * CGFloat(index), y: barBase - height, width: 55.04, height: height),
                    cornerRadius: 17.6),
                with: .color(Color(hex: 0xFFE1C8).opacity(0.35 + 0.55 * hot)))
        }

        // The flap: ice, with the passband's glow showing through it.
        icon.fill(flap, with: .color(Color(hex: 0xD8EEF9).opacity(0.95)))
        var glow = icon
        glow.clip(to: flap)
        glow.fill(
            Path(CGRect(x: 300, y: 297.6, width: 424, height: 290)),
            with: .radialGradient(
                Gradient(colors: [Color(hex: 0xFFC091).opacity(0.75 * lift), Color(hex: 0xFFC091).opacity(0)]),
                center: CGPoint(x: 512, y: 500), startRadius: 0, endRadius: 170))
        icon.stroke(flap, with: .color(.white.opacity(0.85)), lineWidth: 6)
        let trace = ease(t, 1.9, 2.6)
        let traced = trace > 0 ? 1 - ease(t, 2.9, 3.4) : 0
        if traced > 0 {
            var edge = icon
            edge.addFilter(.shadow(color: VignettePalette.phosphor.opacity(traced), radius: 2))
            edge.stroke(
                flap.trimmedPath(from: 0, to: trace), with: .color(VignettePalette.phosphor.opacity(0.9 * traced)),
                style: StrokeStyle(lineWidth: 10, lineCap: .round, lineJoin: .round))
        }
    }

    /// The flat-topped bell, `lift` of its height, down to the body's floor.
    /// The numbers are brand/lib/geometry.ts's.
    private static func band(_ lift: Double) -> Path {
        func f(_ x: CGFloat) -> CGFloat { exp(-pow(abs((x - 512) / 192.5), 3.2)) }
        let edge = f(164.4)
        // The body's lower corners, drawn rather than clipped to, a hair
        // outside it: a clip on the same edge lets the body show as a line.
        var path = Path()
        path.move(to: CGPoint(x: 163.4, y: floor))
        for step in 0...80 {
            let x = 164.4 + 695.2 * CGFloat(step) / 80
            path.addLine(to: CGPoint(x: x, y: floor - 297 * CGFloat(lift) * max(0, (f(x) - edge) / (1 - edge))))
        }
        path.addLine(to: CGPoint(x: 860.6, y: floor))
        path.addQuadCurve(to: CGPoint(x: 793.6, y: 748.4), control: CGPoint(x: 860.6, y: 748.4))
        path.addLine(to: CGPoint(x: 230.4, y: 748.4))
        path.addQuadCurve(to: CGPoint(x: 163.4, y: floor), control: CGPoint(x: 163.4, y: 748.4))
        path.closeSubpath()
        return path
    }

    private static let flap: Path = {
        var path = Path()
        path.move(to: CGPoint(x: 200.7, y: 297.6))
        path.addLine(to: CGPoint(x: 823.3, y: 297.6))
        path.addQuadCurve(to: CGPoint(x: 820, y: 333.9), control: CGPoint(x: 853, y: 300.9))
        path.addCurve(
            to: CGPoint(x: 512, y: 566.88), control1: CGPoint(x: 637.14, y: 566.88), control2: CGPoint(x: 589, y: 566.88))
        path.addCurve(
            to: CGPoint(x: 204, y: 333.9), control1: CGPoint(x: 435, y: 566.88), control2: CGPoint(x: 386.86, y: 566.88))
        path.addQuadCurve(to: CGPoint(x: 200.7, y: 297.6), control: CGPoint(x: 171, y: 300.9))
        path.closeSubpath()
        return path
    }()
}

// MARK: - contact photos

/// CONTACT PHOTOS: mail on the left, Contacts on the right. Each contact's
/// photo goes to the mail from that person, one at a time. A company keeps its
/// logo and somebody who is not in Contacts keeps their plain dot, because
/// that is what the app does.
///
/// No key: there is nothing to press. The seam: the photos fade back to dots.
enum ContactPhotosScene: VignetteDrawing {
    /// Both photos have landed, beside the logo and the plain dot.
    static let posterTime: Double = 3.0

    private struct Face {
        let ground, skin, hair, shirt: Color
        let long: Bool
    }

    private static let faces = [
        Face(
            ground: Color(hex: 0xF2B279), skin: Color(hex: 0x8D5A3C), hair: Color(hex: 0x2A1B17),
            shirt: Color(hex: 0xF7EBD8), long: true),
        Face(
            ground: Color(hex: 0x8CC4C9), skin: Color(hex: 0xEBBE9B), hair: Color(hex: 0x6B3E26),
            shirt: Color(hex: 0x2F5D86), long: false),
    ]
    /// The mail row each contact's photo goes to.
    private static let owners = [0, 2]
    private static let starts: [Double] = [0.6, 1.5]
    private static let reset: Double = 4.1

    private static let diameter: CGFloat = 16
    private static let rowHeight: CGFloat = 24
    private static let contacts = CGRect(x: 166, y: 22, width: 60, height: 76)

    private static func rowCenter(_ row: Int) -> CGPoint { CGPoint(x: 29, y: 24 + rowHeight * CGFloat(row)) }
    private static func contactCenter(_ index: Int) -> CGPoint {
        CGPoint(x: contacts.minX + 15, y: contacts.minY + 30 + 27 * CGFloat(index))
    }

    static func draw(_ ctx: inout GraphicsContext, t: Double) {
        let ease = VignetteClock.ease
        let away = ease(t, reset, reset + 0.4)
        for row in 0..<4 { drawMail(&ctx, row, t: t, away: away) }

        let card = Path(roundedRect: contacts, cornerRadius: 8, style: .continuous)
        ctx.fill(card, with: .color(VignettePalette.card))
        ctx.stroke(card, with: .color(VignettePalette.edge), lineWidth: 0.5)
        VignetteKit.bar(
            &ctx, CGRect(x: contacts.minX + 8, y: contacts.minY + 8, width: 26, height: 3),
            VignettePalette.ink.opacity(0.8))
        for (index, face) in faces.enumerated() {
            let center = contactCenter(index)
            draw(face, in: ctx, center: center)
            VignetteKit.bar(
                &ctx, CGRect(x: center.x + 13, y: center.y - 1.4, width: index == 0 ? 25 : 20, height: 2.8),
                VignettePalette.dim)
        }

        // The copies on their way over. The card keeps its own.
        for (index, face) in faces.enumerated() {
            let p = ease(t, starts[index], starts[index] + 0.6)
            guard p > 0, p < 1 else { continue }
            let from = contactCenter(index), to = rowCenter(owners[index])
            var layer = ctx
            layer.addFilter(.shadow(color: VignettePalette.phosphor.opacity(0.9), radius: 4))
            draw(
                face, in: layer,
                center: CGPoint(x: VignetteClock.mix(from.x, to.x, p), y: VignetteClock.mix(from.y, to.y, p)))
        }
    }

    private static func drawMail(_ ctx: inout GraphicsContext, _ row: Int, t: Double, away: Double) {
        let center = rowCenter(row)
        let rect = CGRect(x: 14, y: center.y - 10.5, width: 138, height: 21)
        let shape = Path(roundedRect: rect, cornerRadius: 6, style: .continuous)
        ctx.fill(shape, with: .color(VignettePalette.card))
        ctx.stroke(shape, with: .color(VignettePalette.edge), lineWidth: 0.5)

        if row == 1 {
            drawLogo(ctx, center: center)
        } else {
            VignetteKit.avatar(&ctx, center: center, diameter: diameter, tint: row == 3 ? 1 : row, opacity: 0.8)
        }
        if let index = owners.firstIndex(of: row) {
            let landed = starts[index] + 0.6
            if t >= landed, away < 1 {
                var layer = ctx
                layer.opacity *= 1 - away
                draw(faces[index], in: layer, center: center)
                let ring = 1 - VignetteClock.ease(t, landed + 0.2, landed + 0.7)
                ctx.stroke(shape, with: .color(VignettePalette.phosphor.opacity(0.85 * ring)), lineWidth: 0.8)
            }
        }
        let widths: [(CGFloat, CGFloat)] = [(40, 76), (52, 64), (34, 84), (46, 58)]
        VignetteKit.bar(
            &ctx, CGRect(x: 43, y: center.y - 5, width: widths[row].0, height: 3), VignettePalette.ink.opacity(0.8))
        VignetteKit.bar(
            &ctx, CGRect(x: 43, y: center.y + 2, width: widths[row].1, height: 2.5), VignettePalette.dim)
    }

    /// A company's, so a rounded square, as in the app.
    private static func drawLogo(_ ctx: GraphicsContext, center: CGPoint) {
        let rect = CGRect(
            x: center.x - diameter / 2, y: center.y - diameter / 2, width: diameter, height: diameter)
        ctx.fill(
            Path(roundedRect: rect, cornerRadius: diameter * 0.24, style: .continuous),
            with: .color(VignettePalette.avatar[2]))
        for (index, height) in [CGFloat(5), 9, 7].enumerated() {
            ctx.fill(
                Path(
                    roundedRect: CGRect(
                        x: center.x - 4.8 + 3.5 * CGFloat(index), y: rect.maxY - 3.5 - height, width: 2.6, height: height),
                    cornerRadius: 0.8),
                with: .color(VignettePalette.groundTop))
        }
    }

    /// A head and shoulders, cropped to the circle like any contact photo.
    private static func draw(_ face: Face, in ctx: GraphicsContext, center: CGPoint) {
        // One layer, so a shadow or a fade takes the photo whole.
        ctx.drawLayer { layer in
            let r = diameter / 2
            let circle = Path(ellipseIn: CGRect(x: center.x - r, y: center.y - r, width: diameter, height: diameter))
            func oval(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) -> Path {
                Path(ellipseIn: CGRect(x: center.x + (x - w / 2) * r, y: center.y + (y - h / 2) * r, width: w * r, height: h * r))
            }
            layer.clip(to: circle)
            layer.fill(circle, with: .color(face.ground))
            if face.long {
                layer.fill(
                    Path(
                        roundedRect: CGRect(x: center.x - 0.53 * r, y: center.y - 0.65 * r, width: 1.06 * r, height: 1.3 * r),
                        cornerRadius: 0.5 * r),
                    with: .color(face.hair))
            }
            layer.fill(oval(0, 1.05, 1.5, 1.05), with: .color(face.shirt))
            layer.fill(oval(0, 0.42, 0.3, 0.5), with: .color(face.skin))
            layer.fill(oval(0, -0.4, 0.84, 0.66), with: .color(face.hair))
            layer.fill(oval(0, -0.08, 0.7, 0.86), with: .color(face.skin))
            layer.fill(oval(face.long ? 0.1 : -0.06, -0.46, 0.72, 0.3), with: .color(face.hair))
        }
    }
}
