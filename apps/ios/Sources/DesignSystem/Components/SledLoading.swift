import SwiftUI

// The Sled Run loaders, as the web portal draws them (apps/web/assets/sled.css).
// The sled faces left, so the scenery scrolls to the right under it. Lengths are in
// scene units: the scene is 300 by 168 units, the inline track 34 by 12.

/// A region that is loading: Momo and Kaya ride the sled above the title.
/// VoiceOver reads the title.
struct SledRunView: View {
    private let title: Text
    @ScaledMetric(relativeTo: .body) private var width: CGFloat = 240

    init(_ title: LocalizedStringKey) { self.title = Text(title) }
    @_disfavoredOverload init(_ title: some StringProtocol) { self.title = Text(title) }

    var body: some View {
        VStack {
            SledScene().frame(maxWidth: width)
            title.foregroundStyle(.secondary).multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityAddTraits(.updatesFrequently)
    }
}

/// Inline words for work in progress, after the small sled on its track.
struct SledLabel: View {
    private let title: Text

    init(_ title: LocalizedStringKey) { self.title = Text(title) }
    @_disfavoredOverload init(_ title: some StringProtocol) { self.title = Text(title) }

    var body: some View {
        HStack {
            SledTrack()
            title
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityAddTraits(.updatesFrequently)
    }
}

private struct Layer {
    let shapes: [[CGPoint]]
    let tile: CGFloat
    let height: CGFloat
    let lift: CGFloat
    let loop: Double

    func path(unit: CGFloat, left: CGFloat, top: CGFloat) -> Path {
        Path { path in
            for shape in shapes {
                path.addLines(shape.map { CGPoint(x: left + $0.x * unit, y: top + $0.y * unit) })
                path.closeSubpath()
            }
        }
    }
}

private func points(_ pairs: [(CGFloat, CGFloat)]) -> [CGPoint] { pairs.map { CGPoint(x: $0.0, y: $0.1) } }

private enum Scenery {
    static let width: CGFloat = 300
    static let height: CGFloat = 168
    static let ridge = Layer(shapes: [points([
        (0, 72), (0, 40), (22, 26), (36, 34), (66, 8), (86, 28), (104, 18), (132, 42),
        (156, 22), (176, 32), (204, 6), (226, 28), (240, 40), (240, 72),
    ])], tile: 240, height: 72, lift: 0, loop: 16)
    static let pines = Layer(shapes: [
        points([(15, 3), (25, 19), (21, 19), (30, 33), (18, 33), (18, 36), (12, 36), (12, 33), (0, 33), (9, 19), (5, 19)]),
        points([(66, 15), (72, 25), (69, 25), (75, 33), (68, 33), (68, 36), (64, 36), (64, 33), (57, 33), (63, 25), (60, 25)]),
        points([(111, 9), (120, 22), (116, 22), (125, 33), (114, 33), (114, 36), (108, 36), (108, 33), (97, 33), (106, 22), (102, 22)]),
    ], tile: 144, height: 36, lift: 0, loop: 3)
    static let snow = Layer(shapes: [
        points([(0, 0), (10, 0), (10, 2), (0, 2)]),
        points([(18, 0), (22, 0), (22, 2), (18, 2)]),
    ], tile: 32, height: 2, lift: 3, loop: 0.4)
    /// Momo and Kaya on the sled: 220 units wide, 0.676 as tall as wide.
    static let duoWidth: CGFloat = 220
    static let duoAspect: CGFloat = 971 / 1436
    static let bob = 0.7
}

/// Momo and Kaya ride the README sled past the mountains. It is decoration only.
private struct SledScene: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(paused: reduceMotion)) { timeline in
            let seconds = reduceMotion ? 0 : timeline.date.timeIntervalSinceReferenceDate
            Canvas { context, size in
                let unit = size.width / Scenery.width
                for (layer, style) in [
                    (Scenery.ridge, AnyShapeStyle(.quaternary)),
                    (Scenery.pines, AnyShapeStyle(.tertiary)),
                    (Scenery.snow, AnyShapeStyle(.secondary)),
                ] {
                    let shift = layer.tile * fmod(seconds, layer.loop) / layer.loop
                    let top = size.height - (layer.height + layer.lift) * unit
                    var left = shift - layer.tile
                    while left < Scenery.width {
                        context.fill(layer.path(unit: unit, left: left * unit, top: top), with: .style(style))
                        left += layer.tile
                    }
                }
                context.fill(
                    Path(CGRect(x: 0, y: size.height - 1, width: size.width, height: 1)),
                    with: .color(Color(uiColor: .separator))
                )
                let lift = max(0, sin(2 * .pi * fmod(seconds, Scenery.bob) / Scenery.bob))
                let width = Scenery.duoWidth * unit
                let height = width * Scenery.duoAspect
                var duo = context
                duo.translateBy(x: (size.width - width) / 2 + width * 0.3, y: size.height - 3 * lift)
                duo.rotate(by: .degrees(-1.5 * lift))
                duo.draw(Image("SledDuo"), in: CGRect(x: -width * 0.3, y: -height, width: width, height: height))
            }
        }
        .aspectRatio(Scenery.width / Scenery.height, contentMode: .fit)
        .accessibilityHidden(true)
    }
}

/// The small sled that glides left along its track. It is decoration only.
private struct SledTrack: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric(relativeTo: .body) private var width: CGFloat = 34
    private static let glide = 1.4

    var body: some View {
        TimelineView(.animation(paused: reduceMotion)) { timeline in
            let progress = reduceMotion
                ? nil
                : fmod(timeline.date.timeIntervalSinceReferenceDate, Self.glide) / Self.glide
            Canvas { context, size in
                let unit = size.width / 34
                context.fill(
                    Path(CGRect(x: 0, y: size.height - unit, width: size.width, height: unit)),
                    with: .style(.tertiary)
                )
                let offset: CGFloat
                let opacity: Double
                if let progress {
                    let eased = progress < 0.5 ? 2 * progress * progress : 1 - pow(-2 * progress + 2, 2) / 2
                    offset = 14 * (1 - eased)
                    opacity = min(1, min(progress, 1 - progress) / 0.2)
                } else {
                    offset = 7
                    opacity = 1
                }
                var sled = context
                sled.opacity = opacity
                sled.translateBy(x: offset * unit, y: size.height - 11 * unit)
                sled.scaleBy(x: unit, y: unit)
                sled.stroke(Self.glyph, with: .foreground, style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
            }
        }
        .aspectRatio(34 / 12, contentMode: .fit)
        .frame(width: width)
        .accessibilityHidden(true)
    }

    /// The sled glyph, 20 by 10 units, facing left.
    private static let glyph = Path { path in
        path.move(to: CGPoint(x: 19, y: 9))
        path.addLine(to: CGPoint(x: 5, y: 9))
        path.addCurve(to: CGPoint(x: 1.25, y: 6.6), control1: CGPoint(x: 2.8, y: 9), control2: CGPoint(x: 1.25, y: 8))
        path.addCurve(to: CGPoint(x: 3.4, y: 5.3), control1: CGPoint(x: 1.25, y: 5.4), control2: CGPoint(x: 2.3, y: 4.8))
        path.move(to: CGPoint(x: 4, y: 5.25))
        path.addLine(to: CGPoint(x: 18.5, y: 5.25))
        for x in [8.0, 14.0] {
            path.move(to: CGPoint(x: x, y: 5.25))
            path.addLine(to: CGPoint(x: x, y: 9))
        }
    }
}
