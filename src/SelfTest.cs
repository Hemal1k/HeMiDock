#if DEBUG
using System.Text.Json;

namespace HeMiDock;

/// <summary>
/// Debug only: HeMiDock.exe --selftest (with the dock stopped) checks the debug log and the export / import of the settings
/// with the pinned apps – exported, changed, imported back, exported again and compared. Every file it touches is put back
/// exactly as it was afterwards; the result goes to %TEMP%\hemidock-selftest.txt.
/// </summary>
static class SelfTest
{
    static readonly string[] Files = { "settings.json", "pinned.json", "startpins.json", "startpins-own.json", "tray.json" };

    public static void Run()
    {
        var report = new List<string> { "HeMiDock self test " + DateTime.Now };
        var saved = Files.ToDictionary(f => f, f => File.Exists(AppPaths.Of(f)) ? File.ReadAllBytes(AppPaths.Of(f)) : null);
        _ = SettingsBackup.Newest;                                          // old backups moved first: the test keeps them
        string backups = AppPaths.Backups, log = Diag.LogFile;
        var backupsBefore = Directory.Exists(backups) ? Directory.GetDirectories(backups).ToHashSet() : new HashSet<string>();
        byte[] logBefore = File.Exists(log) ? File.ReadAllBytes(log) : null;
        string a = Path.Combine(Path.GetTempPath(), "hemidock-selftest-a.json"), b = Path.Combine(Path.GetTempPath(), "hemidock-selftest-b.json");
        try
        {
            PinTransfer.Connect();
            var s = DockSettings.Current;

            // debug mode: a line written goes into the log of the day
            bool wasDebug = s.DebugMode;
            long before = File.Exists(log) ? new FileInfo(log).Length : 0;
            s.DebugMode = true;
            Diag.Apply();
            Diag.Write("SelfTest", "debug mode writes");
            long after = File.Exists(log) ? new FileInfo(log).Length : 0;
            report.Add($"Debug log: {(after > before ? "OK" : "FAILED")} ({before} → {after} bytes)");
            s.DebugMode = wasDebug;
            Diag.Apply();

            // export with the pins
            s.Export(a, pins: true);
            report.Add($"Export: {new FileInfo(a).Length} bytes, pins inside: {DockSettings.HasPins(a)}");

            // a setting changed, then the import has to bring it back
            var oldSize = s.IconSize;
            s.IconSize = oldSize + 2;
            bool ok = s.Import(a, pins: true);
            report.Add($"Import: {(ok ? "OK" : "FAILED")}, changed value back: {(s.IconSize == oldSize ? "yes" : "NO")}");

            // exported again: the same settings and pins as before
            s.Export(b, pins: true);
            var diff = Compare(a, b);
            report.Add(diff.Count == 0 ? "Export → import → export: identical" : "Differs after import: " + string.Join(", ", diff));

            Matching(report);
            FullScreenRules(report);
            QuickToggleChecks(report);
            SearchPaths(report);
            GameModeTest(report);
        }
        catch (Exception ex) { report.Add("ERROR " + ex); }
        finally
        {
            foreach (var (name, bytes) in saved)
            {
                try
                {
                    if (bytes != null) File.WriteAllBytes(AppPaths.Of(name), bytes);
                    else if (File.Exists(AppPaths.Of(name))) File.Delete(AppPaths.Of(name));
                }
                catch (Exception ex) { report.Add($"RESTORE FAILED {name}: {ex.Message}"); }
            }
            try
            {
                if (logBefore != null) File.WriteAllBytes(log, logBefore);
                else if (File.Exists(log)) File.Delete(log);
                if (Directory.Exists(backups))
                    foreach (var made in Directory.GetDirectories(backups).Where(d => !backupsBefore.Contains(d))) Directory.Delete(made, true);
                File.Delete(a);
                File.Delete(b);
            }
            catch (Exception ex) { report.Add("CLEANUP FAILED: " + ex.Message); }
            report.Add("Files restored: " + string.Join(", ", saved.Where(x => x.Value == null || File.Exists(AppPaths.Of(x.Key)) && File.ReadAllBytes(AppPaths.Of(x.Key)).SequenceEqual(x.Value)).Select(x => x.Key)));
        }
        File.WriteAllLines(Path.Combine(Path.GetTempPath(), "hemidock-selftest.txt"), report);
    }

    static void Matching(List<string> report)
    {
        string d = @"C:\Users\X\AppData\Local\Discord\";
        report.Add("Same program across versions: " + (DockModel.SameProgram(d + @"app-1.0.9187\Discord.exe", d + @"app-1.0.9200\Discord.exe") ? "OK" : "FAILED"));
        report.Add("Other programs differ: " + (!DockModel.SameProgram(d + @"app-1.0.9187\Discord.exe", d + @"app-1.0.9187\Updater.exe") ? "OK" : "FAILED"));
        string fake = Path.Combine(Path.GetTempPath(), "hemidock-squirrel");
        try
        {
            Directory.CreateDirectory(Path.Combine(fake, "app-1.2.3"));
            File.WriteAllText(Path.Combine(fake, "app-1.2.3", "Fake.exe"), "");
            string got = DockModel.SquirrelApp(Path.Combine(fake, "Update.exe"), "--processStart \"Fake.exe\"");
            report.Add("Squirrel shortcut → app: " + (got == Path.Combine(fake, "app-1.2.3", "Fake.exe") ? "OK" : "FAILED " + got));
        }
        finally { Directory.Delete(fake, true); }
        foreach (var pin in DockState.Load().Where(p => p.Path?.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase) == true))
        {
            var link = DockModel.ShortcutOf(pin.Path);
            report.Add($"Pin {Path.GetFileName(pin.Path)} → {link.Target} | AUMID {link.AppId ?? "-"}");
        }
        var windows = TaskWindows.List().Select(w => w with { AppId = ManagedShell.Common.Helpers.ShellHelper.GetAppUserModelIdPropertyForHandle(w.Handle) }).ToList();
        foreach (var e in DockModel.Build(DockState.Load(), windows).Where(e => e.IsRunning))
            report.Add($"Entry {e.Name} ({(e.Pin != null ? "pinned" : "running")}, AUMID {e.AppId ?? "-"}): {e.Windows.Count} window(s)");
    }

    static void GameModeTest(List<string> report)
    {
        report.Add("Hog rule: " + (GameMode.Hog(30_000_000) && !GameMode.Hog(20_000_000) ? "OK" : "FAILED"));
        // a program keeping a core busy in the background: slowed down while "full screen", back afterwards
        var busy = System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo("powershell.exe", "-NoProfile -Command while($true){}") { UseShellExecute = false, CreateNoWindow = true });
        try
        {
            GameMode.ForceFull = true;
            Thread.Sleep(1000);
            GameMode.CheckNow();
            Thread.Sleep(5000);
            GameMode.CheckNow();
            busy.Refresh();
            bool slowed = GameMode.IsSlowed((uint)busy.Id) && busy.PriorityClass == System.Diagnostics.ProcessPriorityClass.Idle;
            bool saved = File.Exists(AppPaths.Of("gamemode.txt"));
            GameMode.RestoreNow();
            busy.Refresh();
            bool back = busy.PriorityClass == System.Diagnostics.ProcessPriorityClass.Normal && !File.Exists(AppPaths.Of("gamemode.txt"));
            report.Add($"Game mode: slowed {(slowed ? "OK" : "FAILED")}, kept in file {(saved ? "OK" : "FAILED")}, back {(back ? "OK" : "FAILED")}");
        }
        finally { GameMode.ForceFull = false; try { busy.Kill(); } catch { } }
    }

    static void FullScreenRules(List<string> report)
    {
        var m = new Native.RECT { Left = 0, Top = 0, Right = 1920, Bottom = 1080 };
        bool ok = FullScreen.Covers(m, m, false, false)                                                            // borderless
            && FullScreen.Covers(new Native.RECT { Left = 0, Top = 0, Right = 1921, Bottom = 1080 }, m, true, false)   // SDL game with caption style
            && !FullScreen.Covers(new Native.RECT { Left = -8, Top = -8, Right = 1928, Bottom = 1088 }, m, true, false) // framed, sized like maximized
            && !FullScreen.Covers(m, m, true, true)                                                                // maximized window
            && !FullScreen.Covers(new Native.RECT { Left = 0, Top = 0, Right = 1000, Bottom = 800 }, m, false, false);
        report.Add("Full screen rules: " + (ok ? "OK" : "FAILED"));
    }

    static void QuickToggleChecks(List<string> report)
    {
        // the night-light blob of WinRust's test: off -> on -> off, nothing written to the registry
        var off = new byte[] { 0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06, 0x10, 0x20, 0x30, 0x40, 0x50, 0x00, 0x2A, 0x2B, 0x13, 0x10, 0x43, 0x42, 0x01, 0x00, 0xD0, 0x0A, 0x02, 0xC6, 0x14, 0x00, 0x00 };
        var on = NightLight.Switched(off, true);
        var back = on == null ? null : NightLight.Switched(on, false);
        bool night = NightLight.StateOf(off) == false && on != null && NightLight.StateOf(on) == true && on.Length == off.Length + 2 && on[23] == 0x10 && on[24] == 0x00
            && on[10] == 0x11 && NightLight.Switched(on, true) == null && back != null && NightLight.StateOf(back) == false && back.Length == off.Length && back[10] == 0x12
            && NightLight.StateOf(new byte[5]) == null;
        report.Add("Night light blob: " + (night ? "OK" : "FAILED") + $" (this PC: {(NightLight.IsOn is bool b ? (b ? "on" : "off") : "unknown layout, Settings")})");
        var s = DockSettings.Current;
        string tiles = s.QuickTiles, hidden = s.QuickHidden;
        try
        {
            s.QuickTiles = "net|dnd|night|cast|access|vpn|display|awake|bt|cell|airplane";
            s.QuickHidden = "vpn|display|awake|bt|cell|airplane";
            bool added = !QuickLayout.IsShown("keyboard") && !QuickLayout.IsShown("sticky") && !QuickLayout.IsShown("filter") && QuickLayout.IsShown("night")
                && QuickLayout.TileOrder.Contains("filter");
            QuickLayout.SetShown("sticky", true);
            added &= QuickLayout.IsShown("sticky") && !QuickLayout.IsShown("keyboard");
            report.Add("New quick buttons hidden on an older installation: " + (added ? "OK" : "FAILED"));
            bool sticky = AccessKeys.Sticky, filter = AccessKeys.Filter;
            AccessKeys.Sticky = !sticky; AccessKeys.Filter = !filter;
            bool switched = AccessKeys.Sticky != sticky && AccessKeys.Filter != filter;
            AccessKeys.Sticky = sticky; AccessKeys.Filter = filter;
            report.Add("Sticky / filter keys switch and back: " + (switched && AccessKeys.Sticky == sticky && AccessKeys.Filter == filter ? "OK" : "FAILED"));
        }
        finally { s.QuickTiles = tiles; s.QuickHidden = hidden; }
    }

    static void SearchPaths(List<string> report)
    {
        try
        {
            var files = SearchEngine.FilesAsync("a.txt", CancellationToken.None).Result;
            foreach (var f in files.Take(5))
                report.Add($"Search file {f.Name}: icon {f.IconKey} exists {File.Exists(f.IconKey) || Directory.Exists(f.IconKey)}, shown in {f.Subtitle}");
            if (files.Count == 0) report.Add("Search file: nothing found for a.txt");
        }
        catch (Exception ex) { report.Add("Search FAILED " + ex.Message); }
    }

    /// <summary>Top-level keys whose values differ (or are only in one file).</summary>
    static List<string> Compare(string first, string second)
    {
        using var x = JsonDocument.Parse(File.ReadAllText(first));
        using var y = JsonDocument.Parse(File.ReadAllText(second));
        var one = x.RootElement.EnumerateObject().ToDictionary(p => p.Name, p => p.Value.GetRawText());
        var two = y.RootElement.EnumerateObject().ToDictionary(p => p.Name, p => p.Value.GetRawText());
        return one.Keys.Union(two.Keys).Where(k => !one.TryGetValue(k, out var v1) || !two.TryGetValue(k, out var v2) || v1 != v2).ToList();
    }
}
#endif
