# PresetDocuments

Versioned JSON preset documents for Rust and C.

- [Install for Rust or C](#packages).
- [Read and publish preset files](#optional-file-io).
- [Build and verify the SDK](#development-and-acceptance).

Existing users can pin
[`191711aef4b9a94fefa65a5a59db612d1afcbef1`](https://github.com/naviapps/preset-documents/tree/191711aef4b9a94fefa65a5a59db612d1afcbef1)
for the previous [SwiftPM package](https://github.com/naviapps/preset-documents/blob/191711aef4b9a94fefa65a5a59db612d1afcbef1/README.md#swift)
and [.NET library](https://github.com/naviapps/preset-documents/blob/191711aef4b9a94fefa65a5a59db612d1afcbef1/bindings/dotnet/README.md).

## Boundaries

Rust owns document envelopes, format identity/version checks, metadata validation,
Unicode decoding, input/output budgets, document/depth limits and typed errors.
Payload JSON remains opaque and retains its original number spelling and precision.
Hosts own payload schemas and migrations, action/platform compatibility, import
selection/conflicts, storage policy, UI, file selection and clipboard operations.
The optional file adapter owns bounded reads and atomic file publication. Rust callers
can depend on the core codec without the file adapter's filesystem dependencies.

The document envelope uses `formatVersion`, optional `metadata`, and `payload`.
Envelopes, `formatVersion` and non-null `metadata` must be JSON objects; positional
array representations are rejected. Payloads may contain any valid JSON, including arrays.
Format identifiers contain nonempty dot-separated ASCII alphanumeric, hyphen or
underscore segments, at most 1024 UTF-8 bytes in total. Accepted versions are an
explicit positive inclusive range. Metadata has optional `id`, `title`, `createdAt`
(RFC3339) and `producerVersion`; IDs have no storage or synchronization semantics.
Unknown envelope/metadata fields are ignored. Known duplicate fields, malformed
Unicode/JSON and invalid timestamps are rejected. Payload validation belongs to
the host; its decoder failures must not masquerade as native or format errors.
Rust uses the same timestamp rules for authored and saved documents. The
timestamp projection exposes normalized RFC3339 text, nanosecond fractions
and offsets. Rust hosts can convert their own epoch-relative seconds to UTC
metadata with `metadata_timestamp_from_epoch_seconds`. Conversion rounds to
nanoseconds before shifting the epoch.

JSON output is UTF-8. Saved UTF-8 (including BOM), UTF-16 and UTF-32 documents are
read strictly. Original input and normalized output have separate byte checks;
the supported budget is 1 byte through 64 MiB and nesting is at most 128 levels.
The nesting limit includes the document envelope and the outer array for collections.
Hosts may impose smaller limits. Single documents and document arrays are explicit
operations. The codec does not guess input roots or repair corrupt input. Default limits are 16 MiB, 65,536 documents and depth 128.
The Rust encoder stops retaining output once the byte limit is exceeded. It
continues counting to report the full encoded size in `outputTooLarge`.
The C preflight operation validates limits and an optional document count
before host serialization. The Rust codec validates the serialized document
independently. Typed writes use compact UTF-8 string escapes before measuring
input. Numbers, whitespace and property order in payload JSON are retained.
The serializer transport has a separate 64 MiB ceiling. Envelope normalization
measures saved input as supplied and retains its payload string escapes.
Rust callers building envelopes can pass borrowed payloads to
`encode_typed_collection` to compact the collection as it is written.

Collection reads enforce the document count while parsing: the first excess
element is rejected before its envelope and opaque payload are materialized. The
`tooManyDocuments` error's `documentCount` is the first detected excess count
(`maximumDocumentCount + 1`), not the full array length. Later elements are not
validated, so a count error can precede a malformed excess envelope or payload.
Original byte, Unicode/string and depth checks still inspect the whole input
first, including decoding strings; this does not provide streaming file I/O.
Rust `encode` already receives a document slice and reports that slice's full
length for a count error. C read and write operations both parse their input
with the bounded collection reader.

## Optional file I/O

Rust callers use `read` and `write_new` in the
`preset-documents-file-io` crate. The C dispatcher uses operations 5 and 7
with explicit absolute UTF-8 paths. Reads accept regular files, including
symbolic links to regular files, and inspect the opened handle.
Mounted network volumes remain accessible through their explicit local file paths.
On Unix, opening a FIFO does not wait for a writer before rejecting its file type.
Reads enforce their budget on the actual stream, including growth after metadata
inspection. A file write exceeding its configured byte budget reports
`outputTooLarge` with the submitted size and that budget. Writes stage a temporary
file beside the destination and sync its contents before publication.
`write_new` uses an atomic operation that never replaces an existing destination,
including a directory or symbolic link.
An occupied name reports `destinationAlreadyExists`. If the platform or volume
does not support atomic creation without replacement, it reports
`atomicNewUnsupported`; this includes exFAT on the verified macOS build.
Parent directories are never created. Success reports a
committed file, not guaranteed power-loss durability. A cancellation before
dispatch prevents work; a late read result is discarded, while a committed write
keeps its actual result. Hosts retain file dialogs, security-scoped access and
product import/export decisions. Errors expose an I/O kind without paths/content.

On local macOS APFS, use `capture_replacement` before asking the user to
replace a regular file. After approval, pass that observation to
`replace_approved`. The observation supplies the destination path. C callers
capture with operation 8 and pass the observation bytes unchanged to
`preset_documents_replace_approved`.
The native adapter binds the observed parent and file revision to the path,
checks again before and after staging, and exchanges entries without creating
a missing destination. A detected change reports `destinationChanged`; other
platforms and volumes report `approvedReplacementUnsupported`. An application
can offer a new confirmation or save a separate copy.

The replacement preserves the approved file's readable Finder tag attribute
(up to 1 MiB) on volumes reporting native extended attributes. Other attributes
stay with the displaced file. Missing or unreadable tags due to permissions or
lack of attribute support permit the replacement. A tag transfer failure aborts
before the exchange.

An exchange is not an atomic comparison of revisions. An uncoordinated change
can happen after the last check. Every committed exchange leaves the displaced
entry at `displaced-preset` inside a private sibling recovery directory, even if
its file identity matches the approval. A matching identity does not mean the
file's bytes remained unchanged. An uncertain commit also retains recovery and
reports its last observed directory location. Reveal the recovery directory to
the user; do not automatically open, remove or restore the displaced item.
The retained entry is not an immutable copy, and these results do not promise
power-loss durability.

## Packages

### Rust

Rust consumers install `preset-documents` from the public Git repository.
Add `preset-documents-file-io` for file APIs. Pin both packages to the same commit:

```toml
[dependencies]
preset-documents = { git = "https://github.com/naviapps/preset-documents.git", rev = "FULL_40_CHARACTER_PUBLISHED_COMMIT_ID" }
preset-documents-file-io = { git = "https://github.com/naviapps/preset-documents.git", rev = "FULL_40_CHARACTER_PUBLISHED_COMMIT_ID" }
```

The client owns its `Cargo.lock` and resolves its registry dependencies. See the
[independent Rust client](fixtures/consumers/rust/src/main.rs) for codec and file
operations.

### C

`preset-documents-ffi` supplies the owned C ABI. A macOS C client uses the paired
`CPresetDocuments.framework`, including its shipped `Headers`, native library,
resources and notices. [Build the selected SDK revision](#development-and-acceptance)
and copy the generated framework from the `macos-arm64_x86_64` slice under
`Artifacts/CPresetDocuments.xcframework`.

Include `<CPresetDocuments/preset_documents.h>` and link with
`-F /absolute/installed/framework/directory -framework CPresetDocuments`.
Set a runtime search path to the installed directory and keep the SDK's
bundled `Resources/ThirdPartyNotices.txt` with the library.
The [independent C client](fixtures/consumers/c/main.c) uses the installed
framework and header.

The [Windows C build](#windows-c-build-and-acceptance) uses the generated
`preset_documents.h` and an x64 DLL from the same source revision.

### C ABI

Operation 12 validates and exchanges a UTF-8 format object with `identifier`,
`minimumSupportedVersion` and `currentVersion`. The Rust codec requires all
three fields and rejects duplicate or unknown fields.

Rust's `normalize_document_envelopes` and C operation 2 take an explicit root.
Normalization retains payload number spelling, string escapes and internal
whitespace. Operation 15 returns empty success bytes when decoding can reuse
its byte-identical input.

Use the header generated from the same revision as the library. Copy a
borrowed result view before freeing its owner. Keep inputs readable and
unchanged for their full lengths until the call completes. See the
[C ABI documentation](crates/ffi/src/lib.rs) for arguments and result ownership.

## Development and acceptance

Use the [pinned Rust toolchain](rust-toolchain.toml) for source checks. Fetch
locked Cargo dependencies before offline checks on a new checkout or after a
lockfile change. Review [mise.toml](mise.toml) before trusting it. The source
task runs Rust formatting, Clippy and tests using Cargo.

```sh
mise trust mise.toml
cargo fetch --locked
mise run --skip-tools check-source
```

Native C checks use macOS 26 or later and full Xcode for the native ARM64 and
x64 builds.

```sh
mise install
mise exec -- rustup target add aarch64-apple-darwin x86_64-apple-darwin
mise exec -- cargo fetch --locked
mise run check-bindings
```

`mise run check-bindings` runs repository-wide lint and C ABI tests, including
recovery, against the source-matched universal C framework. Mise and uv select
the public SDK Tooling revision declared by the checkout. Use
`mise run prepare-native` to prepare the framework alone. Run
`mise run sdk-tooling -- quality check` for repository-wide lint or use
`quality format` with the same task to format.

The [SDK workflow](.github/workflows/check.yml) checks Rust on macOS and
Windows x64 and checks the native C ABI on macOS.

### Fuzz the Rust codec

The optional `documents` target exercises single and collection envelope
normalization on arbitrary bytes. Its seeds cover saved UTF-16 and UTF-32,
deeply nested JSON and exact numeric payloads. Successful normalization must
preserve payload lexemes, stay within the output budget and be idempotent.
Use the separate fuzz workspace on macOS or Linux for a bounded local run.

```sh
toolchain=nightly-2026-11-23
rustup toolchain install "$toolchain" --profile minimal
cargo install cargo-fuzz --locked --version 0.13.2 --root fuzz/target/tools
cargo "+$toolchain" fetch --locked --manifest-path fuzz/Cargo.toml
mkdir -p fuzz/corpus/documents
PATH="$PWD/fuzz/target/tools/bin:$PATH" cargo "+$toolchain" fuzz run documents \
  fuzz/corpus/documents fuzz/seeds/documents -- -max_len=4096 -max_total_time=30
```

The fuzzer writes new inputs to the ignored `fuzz/corpus/documents/` directory.
Add a focused stable Rust test when an input exposes a regression.

### Distribution checks

From a clean, committed checkout, run `mise run check-distribution`.
The distribution gate runs the Rust and native checks and exercises independent
Rust and C clients.

The `[native]` declaration in [`sdk-tooling.toml`](sdk-tooling.toml) defines the
build and its receipt inputs. The build generates the ignored
`crates/ffi/include/preset_documents.h` and `crates/ffi/module.modulemap` files.

The public SDK Tooling repository runs the commands under `[distribution]` in
[`sdk-tooling.toml`](sdk-tooling.toml) on macOS and Windows x64. Dispatch the
workflow with the full SDK commit SHA on `main`:

```sh
gh workflow run check-sdk-distribution.yml -R naviapps/sdk-tooling \
  -f sdk=preset-documents -f "revision=$(git rev-parse HEAD)"
```

The macOS job tests the built C framework and independent clients. The Windows
job runs the Rust workspace tests and checks the x64 library with an independent
C client.

After `mise run prepare-native`, `mise run sdk-tooling -- rust-c-consumers`
checks UInt64/Unicode round-trips, typed document errors and create-only
collisions in temporary Rust and C clients. The Rust client uses the clean
producer's exact revision with its own lockfile. The C client uses a copy of the
prepared public framework, header and notices. Supply a complete verified
repository or bundle for a shallow checkout:

```sh
mise run sdk-tooling -- rust-c-consumers --revision FULL_40_CHARACTER_CURRENT_COMMIT_ID \
  --git-source /absolute/verified/preset-documents.git \
  --evidence /absolute/owned-artifacts/preset-installed-consumers.json
```

The external Rust client needs registry access for its initial fetch; the
producer's Cargo cache does not fill the client's fresh cache. Choose a new
`--evidence` path outside the checkout. `--language rust` or `--language c`
selects one boundary. This is local-mirror installation evidence and does not
test remote authentication or GitHub reachability. The maintainer's macOS
distribution job requests full history to run this gate.

The pinned SDK Tooling reads registry notices from the Cargo archives verified
against `Cargo.lock`. It combines them with the retained upstream and Rust text
notices and `COPYRIGHT-library.html` from the pinned compiler. The macOS
framework carries the combined text in `Resources/ThirdPartyNotices.txt`.
The Windows build retains the original notice files under its output's
`ThirdParty/` directory.

#### Windows C build and acceptance

Use a clean checkout on Windows 11 with the [pinned Rust toolchain](rust-toolchain.toml)
and Visual Studio Build Tools with x64 C++ support. On Windows ARM64, install
both ARM64 and x64 C++ components. Review [mise.toml](mise.toml) before trusting
it, then run these commands from the SDK root.

```powershell
mise trust mise.toml
mise install python uv
mise exec -- rustup target add x86_64-pc-windows-msvc
mise run sdk-tooling -- windows accept
```

SDK Tooling prepares the pinned cbindgen, checks and tests the Rust workspace,
builds the x64 DLL and verifies its exports against the generated header. It
runs the C fixture declared in `[checks.bindings]` against the verified DLL.
The native build is retained in `.native-build/windows/win-x64`. For C
integration, use its DLL and MSVC import library with
`crates/ffi/include/preset_documents.h` from that build. Keep the runtime notices
and build receipt with the distributed library.

## License

This project is available under the [MIT License](LICENSE). [ThirdParty](ThirdParty)
contains retained upstream and Rust runtime notices and their provenance. See
[distribution checks](#distribution-checks) for the notices shipped with native libraries.
