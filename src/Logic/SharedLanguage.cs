namespace HeMiDock;

/// <summary>
/// One language for all HeMi apps (idea from WinRust, MIT/Apache-2.0): %AppData%\HeMi\language.txt holds auto, en or cs.
/// A language picked in any HeMi app is written there, and the running apps switch to it at once, without a restart.
/// At the start the shared language wins over the dock's own setting; the file is made from it when there is none.
/// </summary>
static class SharedLanguage
{
    static readonly string File = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "HeMi", "language.txt");
    static readonly string[] Keys = { "auto", "en", "cs" };
    static DateTime _seen;
    static int _language;
    static Timer _timer;

    /// <summary>On the thread of the interface, before the texts are first used.</summary>
    public static void Start()
    {
        var s = DockSettings.Current;
        if (Read() is int shared) s.Language = shared;
        else Write(s.Language);
        _language = s.Language;
        s.PropertyChanged += (_, _) =>
        {
            if (DockSettings.Current.Language == _language) return;
            _language = DockSettings.Current.Language;
            L.Apply(_language);
            Write(_language);
        };
        // another app changed it: checked once a second (only the time of the file, the text when it changed)
        _timer = new Timer(_ =>
        {
            if (Changed() && Read() is int v && v != _language) Ui.Post(() => DockSettings.Current.Language = v);
        }, null, 1000, 1000);
    }

    static bool Changed()
    {
        try
        {
            var at = System.IO.File.Exists(File) ? System.IO.File.GetLastWriteTimeUtc(File) : default;
            if (at == _seen) return false;
            _seen = at;
            return true;
        }
        catch { return false; }
    }

    static int? Read()
    {
        try
        {
            if (!System.IO.File.Exists(File)) return null;
            _seen = System.IO.File.GetLastWriteTimeUtc(File);
            int i = Array.IndexOf(Keys, System.IO.File.ReadAllText(File).Trim().ToLowerInvariant());
            return i >= 0 ? i : null;
        }
        catch { return null; }
    }

    static void Write(int language)
    {
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(File));
            if (Read() == language) return;
            System.IO.File.WriteAllText(File, Keys[Math.Clamp(language, 0, 2)]);
            _seen = System.IO.File.GetLastWriteTimeUtc(File);
        }
        catch (Exception ex) { Log.Write("Shared language", ex); }
    }
}
