using NaviApps.PresetDocuments;

var format = new PresetFormat("com.example.presets", minimumSupportedVersion: 2, currentVersion: 3);
const string timestamp = "2026-10-30T12:34:56.123456789+09:00";
var document = format.MakeDocument(ulong.MaxValue, new PresetMetadata { CreatedAtRfc3339 = timestamp });
var data = PresetJsonCodec.Encode(document);
var restored = PresetJsonCodec.DecodeDocument<ulong>(data, format);
if (restored.Payload != ulong.MaxValue || restored.Metadata.CreatedAtRfc3339 != timestamp)
    throw new InvalidDataException("The installed codec changed the payload or timestamp.");

var directory = Directory.CreateTempSubdirectory("preset-consumer-");
try
{
    var destination = Path.Combine(directory.FullName, "日本語.preset");
    try
    {
        await PresetDocumentFiles.WriteNewAsync(data, destination, maximumByteCount: data.Length - 1);
        throw new InvalidDataException("The installed file adapter allowed an oversized write.");
    }
    catch (PresetDocumentException error) when (error.Code == PresetDocumentErrorCode.OutputTooLarge) { }
    if (File.Exists(destination)) throw new InvalidDataException("A refused write created a file.");

    await PresetDocumentFiles.WriteNewAsync(data, destination);
    try
    {
        await PresetDocumentFiles.WriteNewAsync([], destination);
        throw new InvalidDataException("Create-only write replaced an existing file.");
    }
    catch (PresetDocumentException error) when (error.Code == PresetDocumentErrorCode.DestinationAlreadyExists) { }
    var saved = await PresetDocumentFiles.ReadAsync(destination);
    if (!saved.SequenceEqual(data))
        throw new InvalidDataException("The installed file adapter changed the bytes.");

    var atomicDestination = Path.Combine(directory.FullName, "atomic.preset");
    await PresetDocumentFiles.WriteAtomicallyAsync(data, atomicDestination);
    if (!(await PresetDocumentFiles.ReadAsync(atomicDestination)).SequenceEqual(data)
        || directory.GetFileSystemInfos().Length != 2)
        throw new InvalidDataException("Atomic creation changed the encoded bytes or left staged files.");

    Console.WriteLine("Typed JSON and file creation passed in the clean NuGet consumer.");
}
finally { directory.Delete(recursive: true); }
