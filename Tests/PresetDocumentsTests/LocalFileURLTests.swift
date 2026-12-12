import Foundation
import PresetDocuments
import PresetDocumentsFileIO
import XCTest

@MainActor
final class LocalFileURLTests: XCTestCase {
  func testNonLocalAuthorityCannotReadReplaceOrApproveTheSameLocalFile() async throws {
    let root = try makeTemporaryDirectory()
    let local = root.appendingPathComponent("reviewed.preset")
    let original = Data("reviewed".utf8)
    try original.write(to: local)
    let remote = try withHost("storage.example.invalid", local)

    try await assertInvalidConfiguration {
      try await PresetDocumentFiles.read(from: remote)
    }
    try await assertInvalidConfiguration {
      try await PresetDocumentFiles.writeAtomically(Data("unaccepted".utf8), to: remote)
    }
    try await assertInvalidConfiguration {
      try await PresetDocumentFiles.captureReplacement(at: remote)
    }
    XCTAssertEqual(try Data(contentsOf: local), original)
  }

  func testNonLocalAuthorityCannotCreateTheSameLocalFile() async throws {
    let root = try makeTemporaryDirectory()
    let local = root.appendingPathComponent("absent.preset")
    try await assertInvalidConfiguration {
      try await PresetDocumentFiles.writeAtomically(
        Data("unaccepted".utf8), to: withHost("storage.example.invalid", local))
    }
    XCTAssertFalse(FileManager.default.fileExists(atPath: local.path))
  }

  func testLocalAndLocalhostAuthoritiesRemainCompatible() async throws {
    let root = try makeTemporaryDirectory()
    for host in [nil, "", "localhost", "LOCALHOST"] as [String?] {
      let local = root.appendingPathComponent(UUID().uuidString + ".preset")
      let selected = try withHost(host, local)
      let bytes = Data("accepted".utf8)
      try await PresetDocumentFiles.writeAtomically(bytes, to: selected)
      let read = try await PresetDocumentFiles.read(from: selected)
      XCTAssertEqual(read, bytes)
      XCTAssertEqual(try Data(contentsOf: local), bytes)
    }
  }

  func testUnsupportedLocalhostAuthorityCannotReplaceTheSameLocalFile() async throws {
    let root = try makeTemporaryDirectory()
    let local = root.appendingPathComponent("reviewed.preset")
    let original = Data("reviewed".utf8)
    try original.write(to: local)
    for userInfo in [false, true] {
      var components = try XCTUnwrap(URLComponents(url: local, resolvingAgainstBaseURL: false))
      components.host = "localhost"
      if userInfo { components.user = "fixture-user" } else { components.port = 12345 }
      try await assertInvalidConfiguration {
        try await PresetDocumentFiles.writeAtomically(
          Data("unaccepted".utf8), to: XCTUnwrap(components.url))
      }
      XCTAssertEqual(try Data(contentsOf: local), original)
    }
  }

  func testAmbiguousSpellingCannotSelectAFileForWriteOrApproval() async throws {
    let root = try makeTemporaryDirectory()
    let expected = Data("reviewed".utf8)
    for (name, spelling) in [
      ("reviewed.preset", "reviewed.preset/"),
      ("reviewed.preset", "reviewed.preset?unused"),
      ("reviewed.preset", "reviewed.preset#unused"),
      ("%00.preset", "%00.preset"),
      ("%2F.preset", "%2F.preset"),
    ] {
      let file = root.appendingPathComponent(name, isDirectory: false)
      try expected.write(to: file)
      let selected = try XCTUnwrap(URL(string: root.absoluteString + spelling))
      try await assertInvalidConfiguration {
        try await PresetDocumentFiles.writeAtomically(Data("unaccepted".utf8), to: selected)
      }
      try await assertInvalidConfiguration {
        try await PresetDocumentFiles.captureReplacement(at: selected)
      }
      let restored = try await PresetDocumentFiles.read(from: file)
      XCTAssertEqual(restored, expected)
    }
  }

  private func assertInvalidConfiguration<Value>(
    _ operation: @MainActor () async throws -> Value,
    file: StaticString = #filePath, line: UInt = #line
  ) async throws {
    do {
      _ = try await operation()
      XCTFail("Expected an invalid file URL configuration.", file: file, line: line)
    } catch let error as PresetDocumentError {
      XCTAssertEqual(error, .invalidConfiguration, file: file, line: line)
    }
  }

  private func withHost(_ host: String?, _ url: URL) throws -> URL {
    var components = try XCTUnwrap(URLComponents(url: url, resolvingAgainstBaseURL: false))
    components.host = host
    return try XCTUnwrap(components.url)
  }
}
