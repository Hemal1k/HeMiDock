using System.Runtime.InteropServices;

namespace HeMiDock;

/// <summary>
/// Whether an app is full screen on a monitor (the dock and the top bar step away), with what games do on the way in and out
/// (ideas from WinRust, MIT/Apache-2.0): a borderless game that keeps the caption style while sized to the monitor (SDL,
/// GLFW, Dota 2; Minecraft is one pixel wider than the monitor) is full screen, a framed maximized window is not; a game
/// brought back with Alt+Tab is still minimized when it gets the foreground; and a game switching into full screen leaves the
/// screen without a foreground window for a moment, again and again – coming back then would knock it out of full screen.
/// </summary>
sealed class FullScreen
{
    [DllImport("shell32.dll")] static extern int SHQueryUserNotificationState(out int state);
    [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, System.Text.StringBuilder name, int max);

    const int WS_CAPTION = 0x00C00000, WS_EX_TOOLWINDOW = 0x80;
    static readonly TimeSpan Settle = TimeSpan.FromSeconds(1.5);

    IntPtr _window;                 // the window that was full screen last
    bool _on;
    DateTime _offSince;

    /// <summary>
    /// A pop-up of the dock was opened (Start by the Win key over a game): what comes after it starts afresh – closed by
    /// launching another app the bar comes back at once, not after the settling; back in the game it steps away again at once.
    /// </summary>
    public void Forget() { _on = false; _offSince = default; }

    /// <summary>Full screen on <paramref name="mon"/> now, after the settling (call it on every check).</summary>
    public bool Check(MonInfo mon)
    {
        bool? raw = Raw(mon);
        if (raw == null) return _on && (_offSince == default || DateTime.UtcNow - _offSince < Settle);   // an overlay for a moment: as it was
        bool now = raw.Value;
        if (now) { _on = true; _offSince = default; return true; }
        if (!_on) return false;
        // the bar comes back only once full screen has been gone for 1.5 s without a break
        if (_offSince == default) _offSince = DateTime.UtcNow;
        if (DateTime.UtcNow - _offSince < Settle) return true;
        _on = false;
        _window = IntPtr.Zero;
        return false;
    }

    /// <summary>Full screen now (null = an overlay is in front for a moment: nothing changes).</summary>
    bool? Raw(MonInfo mon)
    {
        var fg = Native.GetForegroundWindow();
        if (fg == IntPtr.Zero || Native.MonitorFromWindow(fg, 2) != mon.Handle || IsShellOrOwn(fg)) return false;
        switch (KindOf(fg))
        {
            case Kind.Overlay: return null;
            case Kind.Start: Forget(); return false;                 // Start, search or Win+Tab of Windows over a game: the bar with it, at once
        }
        if (SHQueryUserNotificationState(out int state) == 0 && state is 3 or 4) return true;   // D3D full screen, presentation
        if (Native.IsIconic(fg)) return fg == _window;               // the full-screen game on its way back (Alt+Tab)
        if (!Native.GetWindowRect(fg, out var r)) return false;
        bool caption = (Native.GetWindowLong(fg, -16) & WS_CAPTION) == WS_CAPTION;
        bool full = Covers(r, mon.Bounds, caption, IsZoomed(fg));
        if (full) _window = fg;
        return full;
    }

    /// <summary>The window covers the monitor as a full-screen app does.</summary>
    internal static bool Covers(Native.RECT r, Native.RECT m, bool caption, bool zoomed)
    {
        if (caption && zoomed) return false;                                            // a framed maximized window
        if (caption && (r.Left < m.Left - 1 || r.Top < m.Top - 1)) return false;        // its border overhangs: framed, sized like maximized
        return r.Left <= m.Left && r.Top <= m.Top && r.Right >= m.Right && r.Bottom >= m.Bottom;
    }

    enum Kind { App, Overlay, Start }

    /// <summary>
    /// Overlay: not an app but something over the screen for a moment – a tool window (the overlay of the Snipping Tool after
    /// PrtScn is one, as large as the monitor: the dock vanished for 2 s with every screenshot and the notification "snip
    /// saved" went to the corner meanwhile), notifications, the lock screen; the dock neither comes nor goes for it.
    /// Start: the Start, search and Win+Tab of Windows, which the taskbar of Windows comes up with too.
    /// </summary>
    static Kind KindOf(IntPtr h)
    {
        var cls = new System.Text.StringBuilder(64);
        GetClassName(h, cls, cls.Capacity);
        if (cls.ToString() is "XamlExplorerHostIslandWindow" or "MultitaskingViewFrame") return Kind.Start;
        Native.GetWindowThreadProcessId(h, out uint pid);
        if (!Kinds.TryGetValue(pid, out var kind))
        {
            kind = Kind.App;
            try
            {
                using var p = System.Diagnostics.Process.GetProcessById((int)pid);
                kind = StartApps.Contains(p.ProcessName) ? Kind.Start : OverlayApps.Contains(p.ProcessName) ? Kind.Overlay : Kind.App;
            }
            catch { }
            if (Kinds.Count > 200) Kinds.Clear();
            Kinds[pid] = kind;
        }
        if (kind == Kind.App && (Native.GetWindowLong(h, -20) & WS_EX_TOOLWINDOW) != 0) return Kind.Overlay;
        return kind;
    }

    static readonly HashSet<string> OverlayApps = new(StringComparer.OrdinalIgnoreCase) { "SnippingTool", "ScreenClippingHost", "ShellExperienceHost", "ShellHost", "LockApp" };
    static readonly HashSet<string> StartApps = new(StringComparer.OrdinalIgnoreCase) { "StartMenuExperienceHost", "SearchHost", "SearchApp" };
    static readonly Dictionary<uint, Kind> Kinds = new();         // process → its kind (asked once; ids are reused rarely)

    static bool IsShellOrOwn(IntPtr h)
    {
        Native.GetWindowThreadProcessId(h, out uint pid);
        if (pid == Environment.ProcessId) return true;
        var cls = new System.Text.StringBuilder(64);
        GetClassName(h, cls, cls.Capacity);
        return cls.ToString() is "Progman" or "WorkerW" or "Shell_TrayWnd" or "Shell_SecondaryTrayWnd" or "ForegroundStaging";
    }
}
