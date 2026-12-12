# PresetDocuments for .NET

Read and write versioned preset documents through the shared Rust codec. Your
application owns the payload schema and migrations.

## Installation and first use

The combined package targets .NET 10 and contains `osx-arm64`, `osx-x64`, and
`win-x64` native assets. It runs on macOS 26 or later and Windows 11, including
x64 .NET on Windows ARM64. NuGet chooses the asset for the .NET process or the
runtime identifier selected at publish time.

Download the package and its `.nupkg.json` receipt from the
[SDK distribution run](https://github.com/naviapps/preset-documents/blob/main/README.md#distribution-checks)
for your intended full Git commit SHA. Check the workflow's selected SDK
revision and verify the package SHA-256 against its receipt.

If the workflow artifact has expired, check out that same published commit in
a clean clone and build a local feed for your platform:

- On macOS, follow the [development setup](https://github.com/naviapps/preset-documents/blob/main/README.md#development-and-acceptance)
  and run `mise exec -- make test-bindings`. Use `.native-build/packages` as the
  feed. The local package contains `osx-arm64` and `osx-x64`.
- On Windows, follow [Windows package acceptance](https://github.com/naviapps/preset-documents/blob/main/README.md#windows-package-acceptance)
  and use `.native-build/win-x64/<version>` as the feed. The local package
  contains `win-x64` and requires x64 .NET, including on Windows ARM64.

Pin the version of the selected package. Use a fresh package cache because
packages for different platforms or revisions can share a version. From a new
consumer directory, run:

```sh
dotnet new console --framework net10.0 --no-restore
dotnet package add NaviApps.PresetDocuments --version "[0.1.0]" --no-restore
dotnet restore --source "<package-directory>" --packages ./.packages
```

Set `<package-directory>` to the absolute path of the local feed. In an existing
project, configure the feed alongside the sources needed by its other
dependencies.

Replace `Program.cs` with this example and run `dotnet run --no-restore`:

```csharp
using NaviApps.PresetDocuments;

var format = new PresetFormat("com.example.presets");
var bytes = PresetJsonCodec.Encode(format.MakeDocument(42));
var restored = PresetJsonCodec.DecodeDocument<int>(bytes, format);
Console.WriteLine(restored.Payload);
```

The native codec ships with the package. See the
[shared format and validation rules](https://github.com/naviapps/preset-documents#boundaries)
for the supported encodings, version range and limits.

## Codec contract

Use `PresetFormat.ToJson()` and `PresetFormat.FromJson(data)` to save or exchange
format settings with Swift using the
[shared format object](https://github.com/naviapps/preset-documents#shared-native-contract).
The C# constructor offers defaults when creating a new format.

`PresetJsonCodec` applies `PresetDocumentLimits` using the
[shared validation order and budgets](https://github.com/naviapps/preset-documents#boundaries).
Keep input arrays unchanged until typed decoding completes.
Rust validates JSON written by custom converters. When serialization fails, a
Rust validation error takes precedence if one applies. A `JsonElement` payload
retains integer and decimal tokens. An unpaired UTF-16 surrogate in a string,
character, `Uri` or dictionary key reports `InvalidDocument`.

`PresetMetadata.CreatedAtRfc3339` exposes the creation time as RFC3339 text,
including nanosecond fractions and dates or offsets outside .NET's range.
The existing `DateTimeOffset? CreatedAt` returns a value when .NET can represent
the timestamp exactly, including directly assigned text with trailing zeros
beyond .NET's seven fractional digits. Both properties are `null` when the
timestamp is absent.
Use `CreatedAtRfc3339` to read or set timestamps outside the typed range.
The Rust codec validates the text for projection and validates metadata again
on encode. Assigning `CreatedAt` replaces or clears the stored timestamp,
including any text read from an existing document.

## Native AOT and reflection-disabled apps

The generic `Encode<T>`, `DecodeDocument<T>` and `DecodeDocuments<T>` helpers
require System.Text.Json runtime reflection. For Native AOT or when
`JsonSerializerIsReflectionEnabledByDefault` is disabled, use the format,
metadata and file APIs with envelope normalization and supply your own payload
codec, such as source-generated System.Text.Json metadata.

`PresetJsonCodec.NormalizeDocumentEnvelope(data, format, limits)` validates a
single document. Use `NormalizeDocumentEnvelopes` for a collection. Both return
UTF-8 JSON with normalized envelopes and preserve the payload's number spelling,
string escapes and internal whitespace. On writes, use your payload codec to
construct the document JSON, then normalize it before saving.

Save this preset as `example.preset` in the consumer directory:

```json
{
  "formatVersion": { "identifier": "com.example.presets", "version": 1 },
  "payload": { "name": "Example" }
}
```

Replace `Program.cs` with the following and run
`dotnet run --no-restore -p:JsonSerializerIsReflectionEnabledByDefault=false`.
It reads the preset using the application's source-generated metadata and prints
`Example`.

```csharp
using System.Text.Json;
using System.Text.Json.Serialization;
using NaviApps.PresetDocuments;

var format = new PresetFormat("com.example.presets");
var limits = new PresetDocumentLimits();
var bytes = await PresetDocumentFiles.ReadAsync(
    Path.GetFullPath("example.preset"), limits.MaximumByteCount);
var normalized = PresetJsonCodec.NormalizeDocumentEnvelope(bytes, format, limits);
using var envelope = JsonDocument.Parse(normalized,
    new JsonDocumentOptions { MaxDepth = limits.MaximumDepth });
var payloadJson = new PresetPayloadJson(new JsonSerializerOptions
{
    PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
    MaxDepth = limits.MaximumDepth,
});
var payload = envelope.RootElement.GetProperty("payload")
    .Deserialize(payloadJson.PresetPayload)
    ?? throw new JsonException("Expected an object payload.");
Console.WriteLine(payload.Name);

internal sealed record PresetPayload(string Name);

[JsonSerializable(typeof(PresetPayload))]
internal sealed partial class PresetPayloadJson : JsonSerializerContext;
```

## File I/O

Use `PresetDocumentFiles.ReadAsync(path, maximumByteCount, cancellationToken)` for
bounded reads and `WriteAtomicallyAsync(data, path, maximumByteCount,
cancellationToken)` for atomic replacement.
Use `WriteNewAsync` with the same arguments to create a new file without
overwriting. Pass absolute paths that can be encoded as UTF-8. The binding checks
cancellation and the Rust byte budget before capturing an accepted write's bytes
and returning its task. `FileAccess` exposes the native I/O kind in `Details`.

For a host confirmation to replace an existing revision, call
`CaptureReplacementAsync(path, cancellationToken)` before asking the user and
pass the returned observation to `ReplaceApprovedAsync(approval, data,
maximumByteCount, cancellationToken)` after confirmation. The operation requires
local macOS APFS. Capture reports `ApprovedReplacementUnsupported` on Windows
and on unsupported volumes. A committed exchange retains the previous item at
`DisplacedPresetPath`. Show `RecoveryDirectory` to the user and retain it when
publication cannot be verified.

See the [shared file contract](https://github.com/naviapps/preset-documents#optional-file-io)
for path rules, write conflicts, Finder tags, cancellation and recovery behavior.
