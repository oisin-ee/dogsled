// The Sled Run rig. momokaya-brand brand/animation/sled-run/derive.py writes this file from rig.toml beside it. Edit those, not this file.

import CoreGraphics

enum SledRig {
    /// The duo, in scene units.
    static let size = CGSize(width: 220.0, height: 137.52)

    /// How far the runners sit above the ground line, in scene units.
    static let ground: CGFloat = 2.0

    static let spray = SledSpray(
        at: CGPoint(x: 205.63, y: 135.23),
        travel: CGVector(dx: 34.0, dy: -18.0),
        period: 0.8,
        radii: [2.4, 1.6, 2.0, 1.4, 2.2]
    )

    /// The nodes in drawing order. A parent comes before its children.
    static let nodes: [SledNode] = [
        // sled
        SledNode(
            parent: nil,
            art: nil,
            pivot: CGPoint(x: 181.95, y: 136.05),
            turn: SledWave(amplitude: 2.0, period: 0.7, phase: 0.0),
            lift: SledWave(amplitude: 2.61, period: 0.7, phase: 1.2)
        ),
        // kaya-tail
        SledNode(
            parent: 0,
            art: SledArt(image: "Sled/KayaTail", frame: CGRect(x: 173.78, y: 69.09, width: 43.28, height: 51.28)),
            pivot: CGPoint(x: 183.9, y: 114.0),
            turn: SledWave(amplitude: 12.0, period: 0.6, phase: 0.0),
            lift: nil
        ),
        // body
        SledNode(
            parent: 0,
            art: SledArt(image: "Sled/Body", frame: CGRect(x: 0.0, y: 37.73, width: 220.0, height: 99.79)),
            pivot: CGPoint(x: 0.0, y: 0.0),
            turn: nil,
            lift: nil
        ),
        // momo-head
        SledNode(
            parent: 0,
            art: nil,
            pivot: CGPoint(x: 65.17, y: 72.84),
            turn: SledWave(amplitude: 4.0, period: 1.4, phase: 0.0),
            lift: nil
        ),
        // momo-ear-left
        SledNode(
            parent: 3,
            art: SledArt(image: "Sled/MomoEarLeft", frame: CGRect(x: 40.67, y: 0.16, width: 18.46, height: 24.5)),
            pivot: CGPoint(x: 49.49, y: 17.8),
            turn: SledWave(amplitude: 10.0, period: 0.45, phase: 0.0),
            lift: nil
        ),
        // momo-ear-right
        SledNode(
            parent: 3,
            art: SledArt(image: "Sled/MomoEarRight", frame: CGRect(x: 63.86, y: 0.0, width: 21.89, height: 27.93)),
            pivot: CGPoint(x: 74.48, y: 20.09),
            turn: SledWave(amplitude: 9.0, period: 0.45, phase: 1.2),
            lift: nil
        ),
        // momo-face
        SledNode(
            parent: 3,
            art: SledArt(image: "Sled/MomoHead", frame: CGRect(x: 28.42, y: 12.41, width: 66.31, height: 59.12)),
            pivot: CGPoint(x: 0.0, y: 0.0),
            turn: nil,
            lift: nil
        ),
        // kaya-head
        SledNode(
            parent: 0,
            art: nil,
            pivot: CGPoint(x: 137.85, y: 71.54),
            turn: SledWave(amplitude: 4.0, period: 1.4, phase: 1.6),
            lift: nil
        ),
        // kaya-ear-left
        SledNode(
            parent: 7,
            art: SledArt(image: "Sled/KayaEarLeft", frame: CGRect(x: 110.73, y: 0.16, width: 16.82, height: 24.83)),
            pivot: CGPoint(x: 118.25, y: 18.13),
            turn: SledWave(amplitude: 10.0, period: 0.5, phase: 0.5),
            lift: nil
        ),
        // kaya-ear-right
        SledNode(
            parent: 7,
            art: SledArt(image: "Sled/KayaEarRight", frame: CGRect(x: 136.05, y: 0.0, width: 21.72, height: 30.87)),
            pivot: CGPoint(x: 147.48, y: 21.89),
            turn: SledWave(amplitude: 9.0, period: 0.5, phase: 1.8),
            lift: nil
        ),
        // kaya-face
        SledNode(
            parent: 7,
            art: SledArt(image: "Sled/KayaHead", frame: CGRect(x: 100.94, y: 8.17, width: 64.19, height: 65.98)),
            pivot: CGPoint(x: 0.0, y: 0.0),
            turn: nil,
            lift: nil
        ),
        // kaya-scarf-upper
        SledNode(
            parent: 0,
            art: nil,
            pivot: CGPoint(x: 158.75, y: 60.1),
            turn: SledWave(amplitude: 7.0, period: 0.6, phase: 0.0),
            lift: nil
        ),
        // kaya-scarf-upper-tip
        SledNode(
            parent: 11,
            art: SledArt(image: "Sled/KayaScarfUpperTip", frame: CGRect(x: 185.21, y: 37.89, width: 29.89, height: 15.68)),
            pivot: CGPoint(x: 186.84, y: 47.36),
            turn: SledWave(amplitude: 10.0, period: 0.6, phase: -1.2),
            lift: nil
        ),
        // kaya-scarf-upper-root
        SledNode(
            parent: 11,
            art: SledArt(image: "Sled/KayaScarfUpper", frame: CGRect(x: 155.81, y: 40.18, width: 31.03, height: 22.38)),
            pivot: CGPoint(x: 0.0, y: 0.0),
            turn: nil,
            lift: nil
        ),
        // kaya-scarf-lower
        SledNode(
            parent: 0,
            art: nil,
            pivot: CGPoint(x: 158.75, y: 65.0),
            turn: SledWave(amplitude: 7.0, period: 0.6, phase: 1.0),
            lift: nil
        ),
        // kaya-scarf-lower-tip
        SledNode(
            parent: 14,
            art: SledArt(image: "Sled/KayaScarfLowerTip", frame: CGRect(x: 186.84, y: 52.59, width: 32.99, height: 14.54)),
            pivot: CGPoint(x: 188.48, y: 60.92),
            turn: SledWave(amplitude: 10.0, period: 0.6, phase: -0.2),
            lift: nil
        ),
        // kaya-scarf-lower-root
        SledNode(
            parent: 14,
            art: SledArt(image: "Sled/KayaScarfLower", frame: CGRect(x: 155.81, y: 55.69, width: 32.67, height: 14.86)),
            pivot: CGPoint(x: 0.0, y: 0.0),
            turn: nil,
            lift: nil
        ),
        // momo-scarf
        SledNode(
            parent: 0,
            art: SledArt(image: "Sled/MomoScarf", frame: CGRect(x: 41.32, y: 60.43, width: 48.34, height: 21.89)),
            pivot: CGPoint(x: 0.0, y: 0.0),
            turn: nil,
            lift: nil
        ),
        // kaya-scarf
        SledNode(
            parent: 0,
            art: SledArt(image: "Sled/KayaScarf", frame: CGRect(x: 114.33, y: 57.82, width: 44.59, height: 22.21)),
            pivot: CGPoint(x: 0.0, y: 0.0),
            turn: nil,
            lift: nil
        ),
    ]
}
