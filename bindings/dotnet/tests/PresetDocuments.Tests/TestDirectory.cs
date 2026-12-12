internal sealed class TestDirectory(string prefix) : IDisposable
{
    internal DirectoryInfo Directory { get; } = System.IO.Directory.CreateTempSubdirectory(prefix);

    public void Dispose() => Directory.Delete(recursive: true);
}
