import XCTest
@testable import BLSWork

final class RuntimeTests:XCTestCase {
    @MainActor func testInitializeAndRoundTrip() async throws {
        let runtime=OpsRuntime()
        let dir=FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer{try? FileManager.default.removeItem(at:dir)}
        try await runtime.start(at:dir)
        async let servers=runtime.invoke("server_list",as:[Server].self)
        async let providers=runtime.invoke("ai_provider_list",as:[Provider].self)
        let results=try await (servers,providers)
        XCTAssertTrue(results.0.isEmpty)
        XCTAssertTrue(FileManager.default.fileExists(atPath:dir.appendingPathComponent("ops-workbench.sqlite3").path))
        let snapshot=try await runtime.invoke("aiAgentSnapshot",["taskId":"missing"],as:AgentSnapshot?.self)
        XCTAssertNil(snapshot)
        do {try await runtime.call("unregistered");XCTFail("Unknown method should fail")}catch{XCTAssertTrue(error.localizedDescription.contains("Unknown"))}
        await runtime.shutdown()
    }
    @MainActor func testFanoutAndBinaryData() async {
        let bus=OpsEventBus()
        var first=bus.stream().makeAsyncIterator()
        var second=bus.stream().makeAsyncIterator()
        let data=Data([0,1,255])
        bus.publish(.bytes("pty",data))
        bus.finish()
        guard case .bytes("pty",let a)=await first.next(),case .bytes("pty",let b)=await second.next() else{return XCTFail()}
        XCTAssertEqual(a,data);XCTAssertEqual(b,data)
    }
}
