import Foundation
import XCTest

extension XCTestCase {
  func makeTemporaryDirectory(in parent: URL = FileManager.default.temporaryDirectory) throws -> URL
  {
    let root = parent.appendingPathComponent(UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(
      at: root, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
    addTeardownBlock {
      do {
        try FileManager.default.removeItem(at: root)
      } catch let error as CocoaError where error.code == .fileNoSuchFile {
        // Ownership tests deliberately remove their directory before checking the retained bytes.
      }
    }
    return root
  }
}
