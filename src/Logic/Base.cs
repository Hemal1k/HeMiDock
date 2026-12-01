global using System.IO;

namespace HeMiDock;

/// <summary>
/// The data folder %AppData%\HeMi\HeMiDock – all HeMi apps keep their settings under %AppData%\HeMi (since 1.7.0). The
/// folder of the older versions (%AppData%\HeMiDock, before 1.0 %AppData%\HeMiDock.WinUI) is moved there at the first
/// start. When the move cannot be done (a file in use), the old place is used until the next start.
/// </summary>
static class DataFolder
{
    static string Roaming => Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);

    public static string Resolve()
    {
        string folder = Path.Combine(Roaming, "HeMi", "HeMiDock");
        var olds = new[] { Path.Combine(Roaming, "HeMiDock"), Path.Combine(Roaming, "HeMiDock.WinUI") };
        if (!Directory.Exists(folder))
            foreach (var old in olds)
            {
                if (!Directory.Exists(old)) continue;
                try
                {
                    Directory.CreateDirectory(Path.Combine(Roaming, "HeMi"));
                    Directory.Move(old, folder);
                    break;
                }
                catch { return old; }
            }
        FixPaths(folder, olds.Select(o => (o, folder)).ToList());
        return folder;
    }

    /// <summary>
    /// The folder Config in the data folder (since 1.15.0, the user's wish: the app and its settings apart). What older
    /// versions kept in the data folder itself is moved into it once – everything but the files of the app, Assets and
    /// Logs – and the full paths in the settings pointing to the moved things are fixed.
    /// </summary>
    public static string Config(string folder)
    {
        string config = Path.Combine(folder, "Config");
        try
        {
            Directory.CreateDirectory(config);
            var moved = new List<(string From, string To)>();
            foreach (var file in Directory.GetFiles(folder))
            {
                string name = Path.GetFileName(file), ext = Path.GetExtension(name).ToLowerInvariant();
                if (ext is ".dll" or ".exe" or ".pdb" or ".pri" || name.StartsWith("HeMiDock.", StringComparison.OrdinalIgnoreCase)
                    || name.StartsWith("unins", StringComparison.OrdinalIgnoreCase)) continue;
                string to = Path.Combine(config, name);
                if (File.Exists(to)) continue;
                try { File.Move(file, to); moved.Add((file, to)); } catch { }
            }
            foreach (var dir in Directory.GetDirectories(folder))
            {
                string name = Path.GetFileName(dir), to = Path.Combine(config, name);
                if (name is "Assets" or "Logs" or "Config" or "Backup" || Directory.Exists(to)) continue;
                if (Directory.EnumerateFiles(dir, "*.dll").Any() || Directory.EnumerateFiles(dir, "*.mui").Any()) continue;   // the app's
                try { Directory.Move(dir, to); moved.Add((dir, to)); } catch { }
            }
            if (moved.Count > 0) FixPaths(config, moved);
        }
        catch { }
        return config;
    }

    /// <summary>
    /// The settings hold full paths into the data folder (the shortcuts of the dock in Pinned, own icons …): after the move
    /// they point to the new place (checked at every start – a few small files).
    /// </summary>
    static void FixPaths(string folder, List<(string From, string To)> olds)
    {
        try
        {
            if (!Directory.Exists(folder)) return;
            foreach (var file in Directory.GetFiles(folder, "*.json"))
            {
                string text = File.ReadAllText(file), fixedText = text;
                foreach (var (from, to) in olds)
                {
                    // a folder with its separator (HeMiDock is not HeMiDock.WinUI), a file as it is
                    string sep = Directory.Exists(to) ? @"\" : "", old = from + sep, now = to + sep;
                    // as JSON writes it (\\) and as it is
                    fixedText = fixedText.Replace(old.Replace(@"\", @"\\"), now.Replace(@"\", @"\\"), StringComparison.OrdinalIgnoreCase)
                                         .Replace(old, now, StringComparison.OrdinalIgnoreCase);
                }
                if (fixedText != text) File.WriteAllText(file, fixedText);
            }
        }
        catch { }
    }
}

/// <summary>
/// The thread of the user interface for the logic: set once by the app (its synchronization context), so the logic can
/// hand work back to it without knowing the UI framework.
/// </summary>
static class Ui
{
    public static SynchronizationContext Context { get; set; }

    public static void Post(Action action)
    {
        if (Context == null) action();
        else Context.Post(_ => Run(action.Method, action), null);
    }

    /// <summary>
    /// What the thread of the interface runs right now (the method of the posted work or of the timer tick), null when it is
    /// not in one – the freeze watch writes it, so a frozen dock in the debug log says what it was doing.
    /// </summary>
    public static volatile string Doing;

    internal static void Run(System.Reflection.MethodInfo method, Action action)
    {
        var was = Doing;
        Doing = $"{method?.DeclaringType?.Name}.{method?.Name}";
        try { action(); }
        finally { Doing = was; }
    }
}

/// <summary>A timer whose ticks come on the thread of the user interface.</summary>
sealed class DispatcherTimer
{
    Timer _timer;

    public DispatcherTimer() { }
    public DispatcherTimer(object priority) { }

    public TimeSpan Interval { get; set; } = TimeSpan.FromSeconds(1);
    public event EventHandler Tick;

    public bool IsEnabled
    {
        get => _timer != null;
        set { if (value) Start(); else Stop(); }
    }

    public void Start()
    {
        Stop();
        // the tick named by its handler (not by this lambda) for the freeze watch
        _timer = new Timer(_ => Ui.Post(() =>
        {
            if (_timer != null && Tick is { } tick) Ui.Run(tick.Method, () => tick(this, EventArgs.Empty));
        }), null, Interval, Interval);
    }

    public void Stop()
    {
        _timer?.Dispose();
        _timer = null;
    }
}

/// <summary>A rectangle (device-independent units or pixels, as the caller uses it).</summary>
readonly record struct Rect(double X, double Y, double Width, double Height)
{
    public double Left => X;
    public double Top => Y;
    public double Right => X + Width;
    public double Bottom => Y + Height;
    public bool Contains(Point p) => p.X >= X && p.X < Right && p.Y >= Y && p.Y < Bottom;
}

readonly record struct Point(double X, double Y);

readonly record struct Size(double Width, double Height);

/// <summary>A picture as BGRA pixels (premultiplied, top row first); the app turns it into an image of its UI framework.</summary>
sealed record IconImage(byte[] Pixels, int Width, int Height);
