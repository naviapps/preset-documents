import Foundation
import PresetDocuments
import PresetDocumentsFileIO
import XCTest

final class PresetDocumentFilesTests: XCTestCase {
  func testWriteNewRoundTripsAnOpaquePresetAtAUnicodePathAndMapsCollision() async throws {
    let root = try makeTemporaryDirectory()
    let file = root.appendingPathComponent("日本語.preset")
    let original = Data([0, 42, 255])
    try await PresetDocumentFiles.writeNew(original, to: file, maximumByteCount: original.count)

    do {
      try await PresetDocumentFiles.writeNew(Data("competing preset".utf8), to: file)
      XCTFail("Expected destination collision")
    } catch let error as PresetDocumentError {
      XCTAssertEqual(error, .destinationAlreadyExists)
    }
    let actual = try await PresetDocumentFiles.read(from: file, maximumByteCount: original.count)
    XCTAssertEqual(actual, original)
  }

  func testWriteNewRejectsBudgetAndCancellationWithoutCreatingTheDestination() async throws {
    let root = try makeTemporaryDirectory()
    let file = root.appendingPathComponent("new.preset")
    let data = Data("new".utf8)
    do {
      try await PresetDocumentFiles.writeNew(data, to: file, maximumByteCount: 2)
      XCTFail("Expected output budget rejection")
    } catch let error as PresetDocumentError {
      XCTAssertEqual(error, .outputTooLarge(byteCount: data.count, maximumByteCount: 2))
    }
    try await assertPreDispatchCancellation {
      try await PresetDocumentFiles.writeNew(data, to: file)
    }
    XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path), [])
  }

  func testReadEnforcesTheByteLimitAndHonorsCancellation() async throws {
    let root = try makeTemporaryDirectory()
    let file = root.appendingPathComponent("bounded.preset")
    try Data("old".utf8).write(to: file)
    do {
      _ = try await PresetDocumentFiles.read(from: file, maximumByteCount: 2)
      XCTFail("Expected bounded read rejection")
    } catch let error as PresetDocumentError {
      XCTAssertEqual(error, .inputTooLarge(byteCount: 3, maximumByteCount: 2))
    }
    try await assertPreDispatchCancellation {
      try await PresetDocumentFiles.read(from: file, maximumByteCount: 3)
    }
  }
}
