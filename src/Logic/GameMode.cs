using System.Runtime.InteropServices;

namespace HeMiDock;

/// <summary>
/// Game mode (idea from WinRust, MIT/Apache-2.0): while an app runs in full screen, programs in the background that keep the
/// processor busy (over half a core) get the efficiency mode of Windows – EcoQoS and the lowest priority, so Windows runs them
/// slowly on the efficient cores and leaves the fast ones to the game. The game, its helpers (programs in its folder), sound,
/// the screen, voice chat and recording are never touched. Half a minute after full screen ends (not on a quick Alt+Tab),
/// or when such a program comes to the front, it gets its speed and priority back. What was changed is kept in a file too:
/// after a crash of the dock the next start gives those programs their speed back.
/// </summary>
static class GameMode
{
    const uint QueryLimited = 0x1000, SetInformation = 0x200;
    const uint IdlePriority = 0x40, RealtimePriority = 0x100;
    const int ProcessPowerThrottling = 4;
    const uint ExecutionSpeed = 0x1;
    static readonly TimeSpan Tick = TimeSpan.FromSeconds(5), Grace = TimeSpan.FromSeconds(30);

    /// <summary>Never slowed down (names without .exe, lower case).</summary>
    static readonly HashSet<string> Keep = new(StringComparer.OrdinalIgnoreCase)
    {
        "system", "registry", "idle", "smss", "csrss", "wininit", "winlogon", "services", "lsass", "dwm", "audiodg",
        "fontdrvhost", "svchost", "msmpeng", "explorer", "hemidock", "taskmgr", "textinputhost", "ctfmon",
        "discord", "obs64", "obs32", "streamlabs obs", "teamspeak", "ts3client_win64", "mumble", "nvcontainer",
        "nvdisplay.container", "amdrsserv", "radeonsoftware", "gamebar", "gamebarftserver", "gamebarpresencewriter", "broadcastdlg",
    };

    [StructLayout(LayoutKind.Sequential)] struct Throttling { public uint Version, ControlMask, StateMask; }
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll")] static extern bool GetProcessTimes(IntPtr h, out long created, out long exited, out long kernel, out long user);
    [DllImport("kernel32.dll")] static extern uint GetPriorityClass(IntPtr h);
    [DllImport("kernel32.dll")] static extern bool SetPriorityClass(IntPtr h, uint priority);
    [DllImport("kernel32.dll")] static extern bool SetProcessInformation(IntPtr h, int infoClass, ref Throttling info, int size);
    [DllImport("kernel32.dll")] static extern bool GetProcessInformation(IntPtr h, int infoClass, ref Throttling info, int size);

    /// <summary>A program slowed down: its start time (a reused process id is left alone), its old priority and throttling.</summary>
    record Changed(uint Pid, long Born, uint Priority, uint ControlMask, uint StateMask);

    static readonly object Gate = new();
    static readonly Dictionary<uint, Changed> Slowed = new();
    static Dictionary<uint, long> _cpu = new();
    static readonly FullScreen Full = new();
    static Timer _timer;
    static DateTime _fullAt;
    static bool _leftoversDone;

    static string File => AppPaths.Of("gamemode.txt");

    /// <summary>
    /// Starts watching for full screen (also gives back what a crash left slowed down). Always on since 2026-12-02 (the user's
    /// choice): it does something only while an app is in full screen and undoes it after, so a switch in the settings was
    /// not needed.
    /// </summary>
    public static void Apply()
    {
        lock (Gate)
        {
            if (!_leftoversDone) { _leftoversDone = true; RestoreLeftovers(); }
            _timer ??= new Timer(_ => Check(), null, Tick, Tick);
        }
    }

    /// <summary>At the end of the dock: everything back to normal.</summary>
    public static void Stop()
    {
        lock (Gate) { _timer?.Dispose(); _timer = null; RestoreAll(); }
    }

    static void Check()
    {
        if (!Monitor.TryEnter(Gate)) return;
        try
        {
            var fg = Native.GetForegroundWindow();
            Native.GetWindowThreadProcessId(fg, out uint front);
            var mon = Monitors.All().FirstOrDefault(m => m.Handle == Native.MonitorFromWindow(fg, 2));
            bool full = mon != null && Full.Check(mon);
#if DEBUG
            full |= ForceFull;
#endif
            if (full) _fullAt = DateTime.UtcNow;
            if (DateTime.UtcNow - _fullAt > Grace)
            {
                if (Slowed.Count > 0) RestoreAll();
                _cpu.Clear();
                return;
            }
            if (Slowed.Remove(front, out var back)) { Restore(back); Save(); }     // brought to the front: full speed again
            string frontPath = Win32.ProcessPath(front), frontName = Path.GetFileNameWithoutExtension(frontPath ?? "");
            string frontDir = Path.GetDirectoryName(frontPath ?? "");
            uint me = (uint)Environment.ProcessId;
            var seen = new Dictionary<uint, long>();
            bool changed = false;
            foreach (var p in System.Diagnostics.Process.GetProcesses())
            {
                using (p)
                {
                    uint pid = (uint)p.Id;
                    if (pid <= 4 || pid == me || pid == front || Keep.Contains(p.ProcessName)
                        || string.Equals(p.ProcessName, frontName, StringComparison.OrdinalIgnoreCase)) continue;
                    IntPtr h = OpenProcess(QueryLimited | SetInformation, false, pid);
                    if (h == IntPtr.Zero) continue;                       // protected, or of another user
                    try
                    {
                        if (!GetProcessTimes(h, out long born, out _, out long kernel, out long user)) continue;
                        long total = kernel + user;
                        seen[pid] = total;
                        if (Slowed.ContainsKey(pid) || !_cpu.TryGetValue(pid, out long was) || !Hog(total - was)) continue;
                        // a helper of the game (a shader compiler, a crash reporter in its folder) works for the game
                        if (frontDir != null && Win32.ProcessPath(pid) is { } path && path.StartsWith(frontDir + "\\", StringComparison.OrdinalIgnoreCase)) continue;
                        uint priority = GetPriorityClass(h);
                        if (priority == 0 || priority == RealtimePriority) continue;
                        var old = new Throttling { Version = 1 };
                        GetProcessInformation(h, ProcessPowerThrottling, ref old, Marshal.SizeOf<Throttling>());
                        if ((old.StateMask & ExecutionSpeed) != 0 && priority == IdlePriority) continue;   // slowed down already
                        var eco = new Throttling { Version = 1, ControlMask = ExecutionSpeed, StateMask = ExecutionSpeed };
                        if (!SetProcessInformation(h, ProcessPowerThrottling, ref eco, Marshal.SizeOf<Throttling>())) continue;
                        SetPriorityClass(h, IdlePriority);
                        Slowed[pid] = new Changed(pid, born, priority, old.ControlMask, old.StateMask);
                        changed = true;
                        Diag.Write("GameMode", $"efficiency mode: {p.ProcessName}");
                    }
                    finally { CloseHandle(h); }
                }
            }
            foreach (var gone in Slowed.Keys.Where(k => !seen.ContainsKey(k)).ToList()) { Slowed.Remove(gone); changed = true; }
            _cpu = seen;
            if (changed) Save();
        }
        catch (Exception ex) { Log.Write("Game mode", ex); }
        finally { Monitor.Exit(Gate); }
    }

#if DEBUG
    /// <summary>Self test only: as if an app were in full screen.</summary>
    internal static bool ForceFull;
    internal static void CheckNow() => Check();
    internal static bool IsSlowed(uint pid) { lock (Gate) return Slowed.ContainsKey(pid); }
    internal static void RestoreNow() { lock (Gate) RestoreAll(); }
#endif

    /// <summary>Over half a core on average during the last tick (times in 100 ns).</summary>
    internal static bool Hog(long cpuDelta) => cpuDelta > Tick.Ticks / 2;

    static void Restore(Changed c)
    {
        IntPtr h = OpenProcess(QueryLimited | SetInformation, false, c.Pid);
        if (h == IntPtr.Zero) return;
        try
        {
            if (!GetProcessTimes(h, out long born, out _, out _, out _) || born != c.Born) return;   // another program got the id
            var old = new Throttling { Version = 1, ControlMask = c.ControlMask, StateMask = c.StateMask };
            SetProcessInformation(h, ProcessPowerThrottling, ref old, Marshal.SizeOf<Throttling>());
            SetPriorityClass(h, c.Priority);
        }
        finally { CloseHandle(h); }
    }

    static void RestoreAll()
    {
        foreach (var c in Slowed.Values) try { Restore(c); } catch { }
        Slowed.Clear();
        _cpu.Clear();
        Save();
    }

    static void RestoreLeftovers()
    {
        try
        {
            if (!System.IO.File.Exists(File)) return;
            foreach (var line in System.IO.File.ReadAllLines(File))
            {
                var v = line.Split(' ');
                if (v.Length == 5 && uint.TryParse(v[0], out uint pid) && long.TryParse(v[1], out long born) && uint.TryParse(v[2], out uint priority)
                    && uint.TryParse(v[3], out uint control) && uint.TryParse(v[4], out uint state))
                    try { Restore(new Changed(pid, born, priority, control, state)); } catch { }
            }
            System.IO.File.Delete(File);
        }
        catch (Exception ex) { Log.Write("Game mode leftovers", ex); }
    }

    static void Save()
    {
        try
        {
            if (Slowed.Count == 0) { if (System.IO.File.Exists(File)) System.IO.File.Delete(File); return; }
            System.IO.File.WriteAllLines(File, Slowed.Values.Select(c => $"{c.Pid} {c.Born} {c.Priority} {c.ControlMask} {c.StateMask}"));   // id, start, priority, throttling
        }
        catch (Exception ex) { Log.Write("Game mode save", ex); }
    }
}
