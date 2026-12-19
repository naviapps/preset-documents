# PresetDocuments

Versioned JSON preset documents for Rust.

- [Install the Rust packages](#packages).
- [Read and publish preset files](#optional-file-io).
- [Build and verify the SDK](#development-and-acceptance).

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
Rust decodes `createdAt` into `Metadata::created_at` as an `OffsetDateTime` with
nanosecond precision and the stored offset. Encoding writes normalized RFC3339
text. Rust hosts can convert their own epoch-relative seconds to UTC metadata
with `metadata_timestamp_from_epoch_seconds`. Conversion rounds to nanoseconds
before shifting the epoch.

JSON output is UTF-8. Saved UTF-8 (including BOM), UTF-16 and UTF-32 documents are
read strictly. Original input and normalized output have separate byte checks;
the supported budget is 1 byte through 64 MiB and nesting is at most 128 levels.
The nesting limit includes the document envelope and the outer array for collections.
Hosts may impose smaller limits. Single documents and document arrays are explicit
operations. The codec does not guess input roots or repair corrupt input. Default limits are 16 MiB, 65,536 documents and depth 128.
The Rust encoder stops retaining output once the byte limit is exceeded. It
continues counting to report the full encoded size in `outputTooLarge`.
`decode` measures the original input bytes. `encode` normalizes the envelopes
while preserving numbers, whitespace, property order and string escapes in
payload JSON. `encode_reusing_input` borrows the original bytes when the result
matches them exactly. Callers building a collection can pass borrowed JSON
payloads to `encode_typed_collection`, which compacts payload string escapes
before measuring its output.
Use `validate_encoding` to check an edited collection or document against the
same output limits without allocating encoded bytes.

Collection reads enforce the document count while parsing: the first excess
element is rejected before its envelope and opaque payload are materialized. The
`tooManyDocuments` error's `documentCount` is the first detected excess count
(`maximumDocumentCount + 1`), not the full array length. Later elements are not
validated, so a count error can precede a malformed excess envelope or payload.
Original byte, Unicode/string and depth checks still inspect the whole input
first, including decoding strings; this does not provide streaming file I/O.
`encode` receives a document slice and reports that slice's full length for
a count error.

## Optional file I/O

Use `read` and `write_new` in `preset-documents-file-io`. Reads accept regular files, including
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
committed file, not guaranteed power-loss durability. Hosts retain file dialogs,
security-scoped access, cancellation and product import/export decisions. Errors
expose an I/O kind without paths or content.

On local macOS APFS, use `capture_replacement` before asking the user to
replace a regular file. After approval, pass that observation to
`replace_approved`. The observation supplies the destination path.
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

To migrate from `encode_document_envelopes`, `normalize_document_envelopes` or
`normalize_document_envelopes_for_decode`, use `decode` followed by `encode` or
`encode_reusing_input`. Replace `encode_typed_documents` by building a collection
of envelopes with borrowed payloads and passing it to `encode_typed_collection`.
If the source is already serialized, apply its input budget when decoding it.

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

The [SDK workflow](.github/workflows/check.yml) checks Rust on macOS and Windows
x64. `mise run sdk-tooling -- quality check` runs repository-wide lint through
the pinned SDK Tooling revision.

### Fuzz the Rust codec

The optional `documents` target exercises decoding and re-encoding single
documents and collections on arbitrary bytes. Its seeds cover saved UTF-16
and UTF-32, deeply nested JSON and exact numeric payloads. Successful
normalization must preserve payload lexemes, stay within the output budget
and be idempotent.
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

Use the SDK workflow for workspace tests at the candidate commit. From a clean,
committed checkout, run `mise run check-distribution` on macOS or Windows x64.
The [distribution plan](sdk-tooling.toml) runs repository-wide lint on macOS
and an independent Rust client on both platforms. The client resolves the exact
SDK Git commit with its own lockfile and checks UInt64, Unicode and timestamp
round-trips, typed document errors and create-only collisions. Its fresh Cargo
cache needs registry access.

Run the same plan on public hosted runners by dispatching the SDK Tooling
workflow with the full SDK commit SHA on `main`:

```sh
gh workflow run check-sdk-distribution.yml -R naviapps/sdk-tooling \
  -f sdk=preset-documents -f "revision=$(git rev-parse HEAD)"
```

Before running the consumer directly, prepare the [pinned registry helper's
locked dependencies](https://github.com/naviapps/sdk-tooling/blob/main/docs/REFERENCE.md#git-and-registry-rust-packages)
in the producer Cargo home. Use a complete, verified repository or bundle when
the SDK checkout is shallow. Choose a new `--evidence` path outside the checkout:

```sh
mise run sdk-tooling -- rust-consumers --revision FULL_40_CHARACTER_CURRENT_COMMIT_ID \
  --git-source /absolute/verified/preset-documents.git \
  --evidence /absolute/owned-artifacts/preset-installed-consumers.json
```

The report records installation from the local Git mirror. On Windows, pass
`--windows-architecture x64` when running this consumer command directly.

## License

This project is available under the [MIT License](LICENSE). The legacy fixture
retains the [PresetKit license](ThirdParty/preset-kit/LICENSE).
