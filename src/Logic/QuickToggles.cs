using System.Runtime.InteropServices;
using Microsoft.Win32;

namespace HeMiDock;

/// <summary>
/// Night light switched right from the control center (idea from WinRust, MIT/Apache-2.0). Windows keeps its state in a
/// CloudStore blob with no documented API: byte 18 is 0x15 while on and 0x13 while off, "on" carries two more bytes
/// (10 00) at 23, and the timestamp at 10 must change so Windows applies it. Any other layout (e.g. a PC where night
/// light was never used, or a later Windows) is left alone: the tile then opens Settings as before.
/// </summary>
static class NightLight
{
    const string Key = @"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";

    static byte[] Read()
    {
        try { using var k = Registry.CurrentUser.OpenSubKey(Key); return k?.GetValue("Data") as byte[]; }
        catch { return null; }
    }

    /// <summary>On / off, null when the state is not in a layout known here.</summary>
    public static bool? IsOn => StateOf(Read());

    internal static bool? StateOf(byte[] d) => d == null || d.Length < 25 ? null : d[18] switch { 0x15 => true, 0x13 => false, _ => null };

    /// <summary>The blob switched to <paramref name="on"/>; null when it is so already or the layout is unknown.</summary>
    internal static byte[] Switched(byte[] d, bool on)
    {
        if (StateOf(d) is not bool now || now == on) return null;
        var v = new List<byte>(d);
        v[18] = (byte)(on ? 0x15 : 0x13);
        if (on) v.InsertRange(23, new byte[] { 0x10, 0x00 });
        else v.RemoveRange(23, 2);
        // the timestamp is a varint: its first byte that can grow without touching the continuation bit moves on by one
        for (int i = 10; i < 15; i++)
            if ((v[i] & 0x7F) != 0x7F) { v[i]++; break; }
        return v.ToArray();
    }

    /// <summary>Switches night light; false when the state could not be read or written (the caller opens Settings).</summary>
    public static bool Set(bool on)
    {
        try
        {
            if (Switched(Read(), on) is not { } v) return false;
            using var k = Registry.CurrentUser.OpenSubKey(Key, true);
            if (k == null) return false;
            k.SetValue("Data", v, RegistryValueKind.Binary);
            Diag.Write("NightLight", on ? "on" : "off");
            return true;
        }
        catch (Exception ex) { Log.Write("Night light", ex); return false; }
    }
}

/// <summary>Sticky keys and filter keys of Windows (accessibility), switched like the quick buttons of WinRust.</summary>
static class AccessKeys
{
    [StructLayout(LayoutKind.Sequential)] struct StickyKeys { public uint Size, Flags; }
    [StructLayout(LayoutKind.Sequential)] struct FilterKeys { public uint Size, Flags, Wait, Delay, Repeat, Bounce; }
    [DllImport("user32.dll")] static extern bool SystemParametersInfo(uint action, uint param, ref StickyKeys v, uint ini);
    [DllImport("user32.dll")] static extern bool SystemParametersInfo(uint action, uint param, ref FilterKeys v, uint ini);
    const uint GetSticky = 0x3A, SetSticky = 0x3B, GetFilter = 0x32, SetFilter = 0x33, FeatureOn = 1, Save = 1 | 2;

    public static bool Sticky
    {
        get { var k = new StickyKeys { Size = 8 }; return SystemParametersInfo(GetSticky, 8, ref k, 0) && (k.Flags & FeatureOn) != 0; }
        set
        {
            var k = new StickyKeys { Size = 8 };
            if (!SystemParametersInfo(GetSticky, 8, ref k, 0)) return;
            k.Flags = value ? k.Flags | FeatureOn : k.Flags & ~FeatureOn;
            SystemParametersInfo(SetSticky, 8, ref k, Save);
        }
    }

    public static bool Filter
    {
        get { var k = new FilterKeys { Size = 24 }; return SystemParametersInfo(GetFilter, 24, ref k, 0) && (k.Flags & FeatureOn) != 0; }
        set
        {
            var k = new FilterKeys { Size = 24 };
            if (!SystemParametersInfo(GetFilter, 24, ref k, 0)) return;
            k.Flags = value ? k.Flags | FeatureOn : k.Flags & ~FeatureOn;
            SystemParametersInfo(SetFilter, 24, ref k, Save);
        }
    }
}

/// <summary>The touch keyboard of Windows: shown or hidden like its button on the taskbar; without it the on-screen keyboard.</summary>
static class TouchKeyboard
{
    [ComImport, Guid("37c994e7-432b-4834-a2f7-dce1f13b834b"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ITipInvocation { void Toggle(IntPtr desktop); }
    [DllImport("user32.dll")] static extern IntPtr GetDesktopWindow();

    static string TabTip => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonProgramFiles), @"microsoft shared\ink\TabTip.exe");

    public static void Toggle()
    {
        Task.Run(async () =>
        {
            if (TryToggle()) return;
            if (File.Exists(TabTip))
            {
                Fg.Open(TabTip);                                     // not running yet: started, then asked again
                for (int i = 0; i < 10; i++) { await Task.Delay(200); if (TryToggle()) return; }
            }
            Fg.Open("osk.exe");
        });
    }

    static bool TryToggle()
    {
        try
        {
            var tip = (ITipInvocation)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("4ce576fa-83dc-4f88-951c-9d0782b4e376")));
            tip.Toggle(GetDesktopWindow());
            Marshal.ReleaseComObject(tip);
            return true;
        }
        catch { return false; }
    }
}
