import XCTest

func assertPreDispatchCancellation<Value: Sendable>(
  _ operation: @escaping @Sendable () async throws -> Value,
  file: StaticString = #filePath, line: UInt = #line
) async throws {
  let task = Task {
    withUnsafeCurrentTask { $0?.cancel() }
    return try await operation()
  }
  do {
    _ = try await task.value
    XCTFail("Expected pre-dispatch cancellation.", file: file, line: line)
  } catch is CancellationError {}
}
