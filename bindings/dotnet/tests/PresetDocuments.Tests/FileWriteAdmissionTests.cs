using System.Diagnostics;
using NaviApps.PresetDocuments;

internal static class FileWriteAdmissionTests
{
    internal static async Task RunAsync()
    {
        using var fixture = new TestDirectory("preset-write-admission-");
        var directory = fixture.Directory;
        var existing = Path.Combine(directory.FullName, "existing.preset");
        var missing = Path.Combine(directory.FullName, "missing.preset");
        byte[] original = "keep this preset"u8.ToArray();
        await File.WriteAllBytesAsync(existing, original);
        var payload = new byte[8 * 1024 * 1024];

        using var cancellation = new CancellationTokenSource();
        cancellation.Cancel();
        var token = cancellation.Token;
        var requests = new List<(string Operation, Func<int, CancellationToken, Task> Start)>
        {
            ("create-only", (maximum, ct) => PresetDocumentFiles.WriteNewAsync(payload, missing, maximum, ct)),
            ("atomic replace", (maximum, ct) => PresetDocumentFiles.WriteAtomicallyAsync(payload, existing, maximum, ct)),
        };
        try
        {
            var approval = await PresetDocumentFiles.CaptureReplacementAsync(existing);
            requests.Add(("approved replace", (maximum, ct) => PresetDocumentFiles.ReplaceApprovedAsync(approval, payload, maximum, ct)));
        }
        catch (PresetDocumentException error) when (error.Code == PresetDocumentErrorCode.ApprovedReplacementUnsupported) { }

        foreach (var (scenario, maximum, expected) in new (string, int, PresetDocumentErrorCode?)[]
        {
            ("pre-cancelled", 3, null),
            ("invalid budget", 0, PresetDocumentErrorCode.InvalidConfiguration),
            ("exceeded budget", 3, PresetDocumentErrorCode.OutputTooLarge),
        })
        {
            var copying = new List<string>();
            long maximumAllocation = 0;
            foreach (var (operation, start) in requests)
            {
                long before = GC.GetAllocatedBytesForCurrentThread();
                Task write = start(maximum, expected is null ? token : default);
                long allocated = GC.GetAllocatedBytesForCurrentThread() - before;
                maximumAllocation = Math.Max(maximumAllocation, allocated);
                if (allocated >= payload.Length / 2)
                    copying.Add($"{operation} allocated {allocated} bytes");

                try
                {
                    await write;
                    throw new UnreachableException($"The {scenario} {operation} succeeded.");
                }
                catch (OperationCanceledException error) when (expected is null && error.CancellationToken == token) { }
                catch (PresetDocumentException error) when (error.Code == expected)
                {
                    if (expected == PresetDocumentErrorCode.OutputTooLarge
                        && (error.Details.GetProperty("byteCount").GetInt32() != payload.Length
                            || error.Details.GetProperty("maximumByteCount").GetInt32() != maximum))
                        throw new UnreachableException($"The {operation} reported the wrong write budget.");
                }
            }
            if (copying.Count > 0)
                throw new UnreachableException($"Rejected {scenario} writes copied an unneeded payload: {string.Join(", ", copying)}.");
            Console.WriteLine($"Rejected {scenario} writes avoided payload copies across {requests.Count} file operations. Largest request allocation was {maximumAllocation} bytes.");
        }
        if (File.Exists(missing) || !File.ReadAllBytes(existing).SequenceEqual(original)
            || directory.GetFileSystemInfos().Length != 1)
            throw new UnreachableException("A rejected write changed its destination or left a staged file.");
    }
}
