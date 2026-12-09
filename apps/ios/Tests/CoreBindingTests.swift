import App
import DogsledCore
import Foundation
import XCTest

final class CoreBindingTests: XCTestCase {
    func testStartExposesTheDogsledRestoreFence() throws {
        let core = CoreFfi()
        let start = Event.start(apiUrl: "http://127.0.0.1:8080")
        _ = try core.update(data: Data(start.bincodeSerialize()))
        let view = try ViewModel.bincodeDeserialize(input: Array(core.view()))
        XCTAssertEqual(view.entrance, .restoring)
        XCTAssertEqual(view.restore, view.identity)
        XCTAssertEqual(view.board, .loading)
    }
}
