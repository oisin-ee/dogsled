import SwiftUI

// The Sled Run loaders, as the web portal draws them (apps/web/src/sled.rs and
// apps/web/assets/sled.css). The sled faces left, so the scenery scrolls to the right
// under it. Lengths are in scene units: the scene is 300 by 168 units, the inline
// track 34 by 12. SledRig.swift holds the rig of Momo and Kaya:
// momokaya-brand brand/animation/sled-run/derive.py writes it.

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

/// A sine wave over time: `amplitude * sin(2π seconds / period + phase)`.
struct SledWave {
    let amplitude: CGFloat
    let period: CGFloat
    let phase: CGFloat

    func at(_ seconds: Double) -> CGFloat {
        amplitude * sin(2 * .pi * CGFloat(fmod(seconds, Double(period))) / period + phase)
    }
}

/// A piece of art and where it sits, in scene units from the duo's top left corner.
struct SledArt {
    let image: String
    let frame: CGRect
}

/// A node of the rig. It turns its art and its children around the pivot and lifts them.
struct SledNode {
    let parent: Int?
    let art: SledArt?
    let pivot: CGPoint
    let turn: SledWave?
    let lift: SledWave?
}

/// The snow that the back of the runners throws up.
struct SledSpray {
    let at: CGPoint
    let travel: CGVector
    let period: Double
    let radii: [CGFloat]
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
}

/// Momo and Kaya on the sled, in scene units. `seconds` is nil when nothing moves.
private func drawDuo(_ context: GraphicsContext, seconds: Double?) {
    var spaces: [CGAffineTransform] = []
    for node in SledRig.nodes {
        let turn = seconds.flatMap { node.turn?.at($0) } ?? 0
        let lift = seconds.flatMap { node.lift?.at($0) } ?? 0
        let own = CGAffineTransform(translationX: -node.pivot.x, y: -node.pivot.y)
            .concatenating(CGAffineTransform(rotationAngle: turn * .pi / 180))
            .concatenating(CGAffineTransform(translationX: node.pivot.x, y: node.pivot.y - lift))
        let space = node.parent.map { own.concatenating(spaces[$0]) } ?? own
        spaces.append(space)
        guard let art = node.art else { continue }
        var piece = context
        piece.concatenate(space)
        piece.draw(Image(art.image).interpolation(.high), in: art.frame)
    }
    guard let seconds else { return }
    let spray = SledRig.spray
    for (index, radius) in spray.radii.enumerated() {
        let progress = fmod(seconds / spray.period + Double(index) / Double(spray.radii.count), 1)
        let center = CGPoint(
            x: spray.at.x + spray.travel.dx * progress,
            y: spray.at.y + spray.travel.dy * progress
        )
        var puff = context
        puff.opacity = 1 - progress
        puff.fill(
            Path(ellipseIn: CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)),
            with: .style(.secondary)
        )
    }
}

/// Momo and Kaya ride their sled past the mountains. It is decoration only.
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
                var duo = context
                duo.scaleBy(x: unit, y: unit)
                duo.translateBy(
                    x: (Scenery.width - SledRig.size.width) / 2,
                    y: Scenery.height - SledRig.ground - SledRig.size.height
                )
                drawDuo(duo, seconds: reduceMotion ? nil : seconds)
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
