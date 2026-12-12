using System.Diagnostics;
using NaviApps.PresetDocuments;

internal static class TestAssertions
{
    internal static PresetDocumentException ExpectError(Action operation, PresetDocumentErrorCode code, string? failure = null)
    {
        try { operation(); }
        catch (PresetDocumentException error) when (error.Code == code) { return error; }
        throw new UnreachableException(failure ?? $"Expected {code}.");
    }
}
