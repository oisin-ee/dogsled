import SwiftUI
import VisionKit

/// VisionKit decodes only QR codes and returns the payload directly to this process.
struct PairScanner: UIViewControllerRepresentable {
    enum Scan { case code(String), unavailable }
    let finish: (Scan) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(finish: finish) }

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])])
        scanner.delegate = context.coordinator
        do { try scanner.startScanning() }
        catch { Task { @MainActor in context.coordinator.complete(.unavailable) } }
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {}

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
        coordinator.finish = nil
        scanner.delegate = nil
        scanner.stopScanning()
    }

    @MainActor final class Coordinator: DataScannerViewControllerDelegate {
        var finish: ((Scan) -> Void)?

        init(finish: @escaping (Scan) -> Void) { self.finish = finish }

        func complete(_ scan: Scan) {
            let callback = finish
            finish = nil
            callback?(scan)
        }

        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            for case let .barcode(code) in items {
                if let payload = code.payloadStringValue {
                    complete(.code(payload))
                    return
                }
            }
        }

        func dataScanner(_ scanner: DataScannerViewController, becameUnavailableWithError error: DataScannerViewController.ScanningUnavailable) {
            complete(.unavailable)
        }
    }
}
