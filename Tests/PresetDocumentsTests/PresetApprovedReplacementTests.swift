import Darwin
import Foundation
import PresetDocuments
import XCTest

@testable import PresetDocumentsFileIO

@MainActor
final class PresetApprovedReplacementTests: XCTestCase {
  func testStaleApprovalPreservesBothFilesAndRenewedApprovalRetainsTheDisplacedFile() async throws {
    let root = try makeAPFSDirectory()
    let file = root.appendingPathComponent("承認済み \"export\".preset")
    let former = root.appendingPathComponent("former.preset")
    let original = Data("approved original".utf8)
    let competing = Data("changed destination".utf8)
    let replacement = Data("replacement".utf8)
    try original.write(to: file)

    let approval = try await PresetDocumentFiles.captureReplacement(at: file)
    try FileManager.default.moveItem(at: file, to: former)
    try competing.write(to: file)
    do {
      _ = try await PresetDocumentFiles.replaceApproved(approval, with: replacement)
      XCTFail("Approval must not carry over to a different file.")
    } catch let error as PresetDocumentError {
      XCTAssertEqual(error, .destinationChanged)
    }
    XCTAssertEqual(try Data(contentsOf: file), competing)
    XCTAssertEqual(try Data(contentsOf: former), original)

    let renewed = try await PresetDocumentFiles.captureReplacement(at: file)
    let outcome = try await PresetDocumentFiles.replaceApproved(
      renewed, with: replacement, maximumByteCount: replacement.count)
    guard case .committed(let recovery, .matchesApprovedFile) = outcome else {
      return XCTFail("Expected a committed exchange with the approved file retained.")
    }
    XCTAssertEqual(outcome.recoveryDirectory, recovery)
    XCTAssertEqual(recovery.deletingLastPathComponent().resolvingSymlinksInPath(), root)
    XCTAssertEqual(outcome.displacedPresetURL.lastPathComponent, "displaced-preset")
    XCTAssertEqual(try Data(contentsOf: file), replacement)
    XCTAssertEqual(try Data(contentsOf: outcome.displacedPresetURL), competing)
    XCTAssertEqual(try Data(contentsOf: former), original)
  }

  func testApprovedReplacementHonorsBudgetAndPreDispatchCancellation() async throws {
    let root = try makeAPFSDirectory()
    let file = root.appendingPathComponent("approved.preset")
    let original = Data("original".utf8)
    let replacement = Data("replacement".utf8)
    try original.write(to: file)
    try await assertPreDispatchCancellation {
      try await PresetDocumentFiles.captureReplacement(at: file)
    }

    let approval = try await PresetDocumentFiles.captureReplacement(at: file)
    for count in [replacement.count, 64 * 1024 * 1024 + 1] {
      do {
        _ = try await PresetDocumentFiles.replaceApproved(
          approval, with: Data(count: count), maximumByteCount: 1)
        XCTFail("Expected the replacement byte budget to be enforced.")
      } catch let error as PresetDocumentError {
        XCTAssertEqual(error, .outputTooLarge(byteCount: count, maximumByteCount: 1))
      }
    }
    try await assertPreDispatchCancellation {
      try await PresetDocumentFiles.replaceApproved(approval, with: replacement)
    }
    XCTAssertEqual(try Data(contentsOf: file), original)
    XCTAssertEqual(
      try FileManager.default.contentsOfDirectory(atPath: root.path), [file.lastPathComponent])
  }

  func testIncompleteReplacementReceiptRetainsOnlyAValidRecoveryPath() async throws {
    let directory = URL(fileURLWithPath: "/tmp/preset-recovery", isDirectory: true)
    for (state, identity) in [
      ("committed", #""newIdentity""#), ("committed", "17"), ("commitUncertain", "[]"),
    ] {
      let receipt =
        #"{"state":"\#(state)","recoveryDirectory":"/tmp/preset-recovery","displacedIdentity":\#(identity)}"#
      XCTAssertEqual(
        try PresetDocumentFiles.replacementOutcome(from: Data(receipt.utf8)),
        .commitUncertain(recoveryDirectory: directory), receipt)
    }
    for receipt in [
      #"{"state":"unknown","recoveryDirectory":"/tmp/preset-recovery"}"#,
      #"{"state":"committed","recoveryDirectory":"relative/path"}"#,
      #"{"state":"commitUncertain","recoveryDirectory":"/tmp/embedded\u0000nul"}"#,
    ] {
      XCTAssertThrowsError(try PresetDocumentFiles.replacementOutcome(from: Data(receipt.utf8))) {
        XCTAssertEqual($0 as? PresetDocumentError, .nativeFailure, receipt)
      }
    }
  }

  private func makeAPFSDirectory() throws -> URL {
    let temporary = FileManager.default.temporaryDirectory.resolvingSymlinksInPath()
    var info = statfs()
    let result = temporary.withUnsafeFileSystemRepresentation { path in
      guard let path else { return Int32(-1) }
      return statfs(path, &info)
    }
    guard result == 0 else {
      throw PresetDocumentError.fileAccess(kind: "CouldNotDetermineTestFilesystem")
    }
    let type = withUnsafeBytes(of: &info.f_fstypename) {
      String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self)
    }
    guard type == "apfs" else { throw XCTSkip("Approved replacement requires macOS APFS.") }
    return try makeTemporaryDirectory(in: temporary)
  }
}
