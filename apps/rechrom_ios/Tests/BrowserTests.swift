import CoreImage
import Network
import UIKit
import XCTest

// The server runs in the UI test runner. The app follows the ordinary
// address, network, DOM, input and rendering paths with no testing protocol.
private final class Fixture {
    private let listener: NWListener
    private let queue = DispatchQueue(label: "RechromFixture")
    private let ready = DispatchSemaphore(value: 0)

    init() throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: parameters)
        listener.stateUpdateHandler = { [weak self] state in
            if case .ready = state { self?.ready.signal() }
            if case .failed = state { self?.ready.signal() }
        }
        listener.newConnectionHandler = { [queue] connection in
            connection.start(queue: queue)
            connection.receive(minimumIncompleteLength: 1, maximumLength: 8192) { _, _, _, _ in
                let html = """
                <!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
                <title>Rechrom fixture</title>
                <style>
                  body{margin:0;background:#174adb}
                  input{display:block;width:80%;height:56px;font:20px sans-serif}
                  div{height:180px;background:#ef2b31}input:valid+div{background:#19c951}
                  footer{height:2400px}
                  #viewport{position:fixed;right:0;top:0;width:32px;height:32px;background:#174adb}
                </style>
                <input required><div>中文 🙂</div><footer></footer><span id="viewport"></span>
                <script>
                  const layoutHeight = innerHeight;
                  visualViewport.addEventListener('resize', event => {
                    const stable = event.isTrusted && innerHeight === layoutHeight;
                    const covered = visualViewport.height < layoutHeight;
                    document.getElementById('viewport').style.background =
                      stable ? (covered ? '#19c951' : '#174adb') : '#ef2b31';
                  });
                </script>
                """
                let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n" +
                    "Content-Length: \(html.utf8.count)\r\nConnection: close\r\n\r\n"
                connection.send(content: Data((headers + html).utf8), completion: .contentProcessed { _ in
                    connection.cancel()
                })
            }
        }
        listener.start(queue: queue)
    }

    func url() throws -> String {
        guard ready.wait(timeout: .now() + 5) == .success, let port = listener.port else {
            throw URLError(.cannotConnectToHost)
        }
        return "http://127.0.0.1:\(port.rawValue)/"
    }

    func stop() { listener.cancel() }
}

final class BrowserTests: XCTestCase {
    private let app = XCUIApplication()
    private let renderer = CIContext()

    private func remember(_ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    // Screenshots are device pixels. XCTest coordinates are in screen points
    // and Core Image uses a bottom-left origin.
    private func matches(_ point: CGPoint, _ rgb: [Int]) -> Bool {
        guard let cg = app.screenshot().image.cgImage else { return false }
        let scale = CGFloat(cg.width) / app.frame.width
        let rect = CGRect(x: floor(point.x * scale), y: CGFloat(cg.height) - 1 - floor(point.y * scale),
                          width: 1, height: 1)
        let image = CIImage(cgImage: cg)
        var bytes = [UInt8](repeating: 0, count: 4)
        renderer.render(image, toBitmap: &bytes, rowBytes: 4, bounds: rect, format: .RGBA8,
                        colorSpace: CGColorSpace(name: CGColorSpace.sRGB))
        return (0..<3).allSatisfy { abs(Int(bytes[$0]) - rgb[$0]) < 25 }
    }

    private func waitFor(_ label: String, _ condition: () -> Bool) throws {
        let deadline = Date().addingTimeInterval(15)
        while Date() < deadline {
            if condition() { remember(label); return }
            RunLoop.current.run(until: Date().addingTimeInterval(0.15))
        }
        remember("Failed – " + label)
        XCTFail("Timed out waiting for \(label)")
        throw URLError(.timedOut)
    }

    // A correct accessibility value can still paint two copies of glyph 0.
    // 你 and 好 each advance one em in the fixture. Compare the ink on each
    // scanline to tolerate horizontal subpixel placement and exclude the caret.
    private func distinctHanGlyphs(before caret: CGRect, em: CGFloat) -> Bool {
        guard !caret.isEmpty, let cg = app.screenshot().image.cgImage else { return false }
        let scale = CGFloat(cg.width) / app.frame.width
        let cell = Int((em * scale).rounded())
        // A stale "ni hao" frame can also have distinct ink in the two cells.
        // It extends past the new caret, where the committed field is empty.
        let width = 3 * cell
        let rect = CGRect(x: (caret.minX * scale).rounded() - CGFloat(2 * cell),
                          y: CGFloat(cg.height) - (caret.midY * scale).rounded() - CGFloat(cell / 2),
                          width: CGFloat(width), height: CGFloat(cell))
        let image = CIImage(cgImage: cg)
        guard cell > 2, image.extent.contains(rect) else { return false }
        var pixels = [UInt8](repeating: 0, count: width * cell * 4)
        renderer.render(image, toBitmap: &pixels, rowBytes: width * 4,
                        bounds: rect, format: .RGBA8, colorSpace: CGColorSpace(name: CGColorSpace.sRGB))
        // A pair of narrow missing-glyph boxes can straddle the cell boundary.
        // Require ink near the left edge of the expected two-em advance too.
        var left = cell
        var first = 0, second = 0, difference = 0
        for y in 0..<cell {
            var a = 0, b = 0
            for x in 1..<(cell - 1) {
                let offset = (y * width + x) * 4
                let ink = 255 - Int(pixels[offset + 1])
                if ink > 100 { left = min(left, x) }
                a += ink
                b += 255 - Int(pixels[offset + cell * 4 + 1])
                if x >= cell / 4 && pixels[offset + 2 * cell * 4 + 1] < 155 { return false }
            }
            first += a
            second += b
            difference += abs(a - b)
        }
        return left < cell / 4 && min(first, second) > cell * cell * 10 && difference * 12 > first + second
    }

    // Tap the candidate on the system keyboard. typeText("你好") skips composition.
    private func chooseCandidate(_ label: String, em: CGFloat) throws {
        let input = app.descendants(matching: .any)["Rechrom.Input"]
        let keyboard = app.keyboards.firstMatch
        try XCTSkipUnless(keyboard.keys["空格"].waitForExistence(timeout: 3) &&
                          keyboard.keys["n"].exists, "Select the Chinese Pinyin QWERTY keyboard")
        for letter in "nihao" { keyboard.keys[String(letter)].tap() }
        let candidate = keyboard.descendants(matching: .any)
            .matching(NSPredicate(format: "label == %@", "你好")).firstMatch
        XCTAssertTrue(candidate.waitForExistence(timeout: 5))
        candidate.tap()
        // Rechrom.Input reports only Page acknowledgements. Keep this separate
        // from the pixel check to distinguish a lost edit from a stale frame.
        try waitFor(label + " – Page value") { (input.value as? String) == "你好" }
        try waitFor(label + " – rendered glyphs") {
            (input.value as? String) == "你好" && self.distinctHanGlyphs(before: input.frame, em: em)
        }
    }

    func testNewTabPinyinCandidate() throws {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        let surface = app.descendants(matching: .any)["Rechrom.Surface"]
        XCTAssertTrue(surface.waitForExistence(timeout: 15))
        let input = app.descendants(matching: .any)["Rechrom.Input"]
        let toolbarBottom = surface.frame.minY + 52
        try waitFor("New tab search focused") {
            if !input.exists || input.frame.midY <= toolbarBottom {
                surface.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
            }
            return input.exists && input.frame.midY > toolbarBottom
        }
        try chooseCandidate("Pinyin in new tab search", em: 16)
        // A new preedit must append to the candidate. Exercise another turn
        // of the input loop without sending the search to an external site.
        app.keyboards.firstMatch.keys["n"].tap()
        try waitFor("New tab accepts another composition") {
            (input.value as? String) == "你好n"
        }
    }

    func testPinyinCandidate() throws {
        continueAfterFailure = false
        let site = try Fixture()
        defer { site.stop() }
        let url = try site.url()
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        let surface = app.descendants(matching: .any)["Rechrom.Surface"]
        XCTAssertTrue(surface.waitForExistence(timeout: 15))
        let frame = surface.frame
        let root = app.coordinate(withNormalizedOffset: .zero)
        func tap(_ x: CGFloat, _ y: CGFloat) {
            root.withOffset(CGVector(dx: frame.minX + x, dy: frame.minY + y)).tap()
        }
        let input = app.descendants(matching: .any)["Rechrom.Input"]
        try waitFor("Address ready") {
            if !input.exists { tap(112, 26) }
            return input.exists
        }
        let keyboard = app.keyboards.firstMatch
        try chooseCandidate("Pinyin in address", em: 16)
        tap(frame.width - 86, 26)
        try waitFor("Cleared address") { input.exists && (input.value as? String ?? "").isEmpty }
        app.typeText(url + "\n")
        let sample = CGPoint(x: frame.midX, y: frame.minY + 190)
        try waitFor("Pinyin input page") { self.matches(sample, [239, 43, 49]) }
        tap(90, 80)
        XCTAssertTrue(input.waitForExistence(timeout: 5))
        try chooseCandidate("Pinyin in page", em: 20)
        tap(155, 210)
        try waitFor("Pinyin keyboard dismissed") { !input.exists && !keyboard.exists }
        tap(90, 80)
        try waitFor("Committed Chinese text") {
            keyboard.exists && input.exists && (input.value as? String) == "你好"
        }
    }

    func testMobileBrowser() throws {
        continueAfterFailure = false
        let site = try Fixture()
        defer { site.stop() }
        let url = try site.url()
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        let surface = app.descendants(matching: .any)["Rechrom.Surface"]
        XCTAssertTrue(surface.waitForExistence(timeout: 15))
        let frame = surface.frame
        let root = app.coordinate(withNormalizedOffset: .zero)
        func at(_ x: CGFloat, _ y: CGFloat) -> XCUICoordinate {
            root.withOffset(CGVector(dx: frame.minX + x, dy: frame.minY + y))
        }
        let sample = CGPoint(x: frame.midX, y: frame.minY + 190)
        let input = app.descendants(matching: .any)["Rechrom.Input"]
        try waitFor("Focused address") {
            if !input.exists { at(112, 26).tap() }
            return input.exists
        }
        app.typeText(url + "\n")
        try waitFor("Loaded document") { self.matches(sample, [239, 43, 49]) }
        at(90, 80).tap()
        XCTAssertTrue(input.waitForExistence(timeout: 5))
        app.typeText("hello")
        try waitFor("Typed in page") { self.matches(sample, [25, 201, 81]) }
        // Only a docked software keyboard should reduce the visual viewport.
        let keyboard = app.keyboards.firstMatch
        let docked = keyboard.exists && keyboard.frame.width >= frame.width
        let viewport = CGPoint(x: frame.maxX - 16, y: frame.minY + 68)
        if docked {
            try waitFor("Only visual viewport shrank") { self.matches(viewport, [25, 201, 81]) }
        }
        at(155, 210).tap()
        try waitFor("Keyboard dismissed") { !input.exists }
        if docked {
            try waitFor("Visual viewport restored") { self.matches(viewport, [23, 74, 219]) }
        }
        at(180, surface.frame.height - 45).press(forDuration: 0.08, thenDragTo: at(180, 120),
                                          withVelocity: .fast, thenHoldForDuration: 0)
        try waitFor("Scrolled document") { self.matches(sample, [23, 74, 219]) }
        let insetSample = CGPoint(x: frame.minX + 5, y: frame.minY + 40)
        XCTAssertTrue(matches(insetSample, [241, 243, 244]), "Toolbar stays visible after a fling")
        func openPicker() throws {
            at(frame.width - 70, 26).tap()
            // Sample the one-point grey border so the white home page
            // cannot satisfy the assertion while the popup is loading.
            try waitFor("Tab picker") {
                self.matches(CGPoint(x: frame.maxX - 110, y: frame.minY + 56.5), [218, 220, 224])
            }
        }
        try openPicker()
        at(frame.width - 110, 87).tap()
        try waitFor("New tab") { !input.exists && self.matches(sample, [253, 254, 254]) }
        try openPicker()
        at(frame.width - 110, 131).tap()
        try waitFor("Restored scrolled tab") { self.matches(sample, [23, 74, 219]) }
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        try waitFor("Rotated surface") {
            let bounds = surface.frame
            return bounds.width > bounds.height &&
                self.matches(CGPoint(x: bounds.midX, y: bounds.midY), [23, 74, 219])
        }
    }
}
