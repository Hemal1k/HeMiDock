using System.Diagnostics;
using System.Runtime.InteropServices;
using NAudio.CoreAudioApi;

namespace HeMiDock;

/// <summary>
/// Sound devices for the control center: switching the default output / input (the same as choosing it in the Windows
/// volume flyout) and the apps playing sound right now with their own volume (volume mixer).
/// </summary>
static class AudioDevices
{
    /// <summary>
    /// The name of a device as shown: the sound of a monitor comes from Windows as "4 - Odyssey G95SC (AMD High Definition
    /// Audio Device)" – the number of its port on the graphics card and the driver; shown is only "Odyssey G95SC". Other
    /// names stay whole: "Speakers (Fractal Scape Dongle)" needs its brackets.
    /// </summary>
    public static string Shown(string name)
    {
        if (string.IsNullOrEmpty(name)) return name;
        var m = System.Text.RegularExpressions.Regex.Match(name, @"^\d+\s*-\s*(.+?)(\s*\([^()]*(\([^()]*\))?[^()]*\))?$");
        return m.Success && m.Groups[1].Value.Trim().Length > 0 ? m.Groups[1].Value.Trim() : name;
    }

    // Windows has no public API for the default device – every sound switcher uses this interface of Windows itself.
    // Only SetDefaultEndpoint is called; the methods before it just keep its place in the interface.
    [ComImport, Guid("f8679f50-850a-41cf-9c72-430f290290c8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPolicyConfig
    {
        [PreserveSig] int GetMixFormat();
        [PreserveSig] int GetDeviceFormat();
        [PreserveSig] int ResetDeviceFormat();
        [PreserveSig] int SetDeviceFormat();
        [PreserveSig] int GetProcessingPeriod();
        [PreserveSig] int SetProcessingPeriod();
        [PreserveSig] int GetShareMode();
        [PreserveSig] int SetShareMode();
        [PreserveSig] int GetPropertyValue();
        [PreserveSig] int SetPropertyValue();
        [PreserveSig] int SetDefaultEndpoint([MarshalAs(UnmanagedType.LPWStr)] string deviceId, Role role);
    }

    [ComImport, Guid("870af99c-171d-4f9e-af0d-e63df40c2bc9")]
    class PolicyConfigClient { }

    /// <summary>Makes the device the default one for everything (apps, communication).</summary>
    public static void SetDefault(string deviceId)
    {
        try
        {
            var policy = (IPolicyConfig)new PolicyConfigClient();
            foreach (var role in new[] { Role.Console, Role.Multimedia, Role.Communications })
                policy.SetDefaultEndpoint(deviceId, role);
            Marshal.ReleaseComObject(policy);
        }
        catch (Exception ex) { Log.Write("AudioDevices.SetDefault", ex); }
    }

    public static List<MMDevice> Active(MMDeviceEnumerator e, DataFlow flow)
    {
        try { return e.EnumerateAudioEndPoints(flow, DeviceState.Active).ToList(); }
        catch (Exception ex) { Log.Write("AudioDevices.Active", ex); return new(); }
    }

    /// <summary>One app in the volume mixer: all its sound sessions (a browser has several) under one name.</summary>
    public sealed class AppSound
    {
        public string Name { get; init; }
        public string IconPath { get; init; }
        public bool System { get; init; }
        public List<AudioSessionControl> Sessions { get; } = new();

        public float Volume
        {
            get => Sessions.Count > 0 ? Sessions.Max(s => s.SimpleAudioVolume.Volume) : 0;
            set { foreach (var s in Sessions) try { s.SimpleAudioVolume.Volume = value; } catch { } }
        }

        public bool Mute
        {
            get => Sessions.Count > 0 && Sessions.All(s => s.SimpleAudioVolume.Mute);
            set { foreach (var s in Sessions) try { s.SimpleAudioVolume.Mute = value; } catch { } }
        }
    }

    /// <summary>
    /// Apps with sound on all the outputs (system sounds first), each once: the mixer stays the same when another output is
    /// chosen (it showed the apps of the default output only, and they changed with it – the user, 2026-12-01); the volume of
    /// an app is set on all its outputs.
    /// </summary>
    public static List<AppSound> Apps(IEnumerable<MMDevice> devices)
    {
        var apps = new Dictionary<string, AppSound>(StringComparer.CurrentCultureIgnoreCase);
        foreach (var device in devices) AddApps(device, apps);
        return apps.Values.OrderByDescending(a => a.System).ThenBy(a => a.Name, StringComparer.CurrentCultureIgnoreCase).ToList();
    }

    static void AddApps(MMDevice device, Dictionary<string, AppSound> apps)
    {
        try
        {
            var manager = device.AudioSessionManager;
            manager.RefreshSessions();
            var sessions = manager.Sessions;
            for (int i = 0; i < sessions.Count; i++)
            {
                var s = sessions[i];
                if (s.State == NAudio.CoreAudioApi.Interfaces.AudioSessionState.AudioSessionStateExpired) continue;
                bool system = s.IsSystemSoundsSession;
                string path = null, name = null;
                if (!system)
                {
                    try
                    {
                        // the program by its path, also of a process with higher rights (VMware: its MainModule cannot be read,
                        // and the app was left out of the mixer)
                        uint pid = s.GetProcessID;
                        using var p = Process.GetProcessById((int)pid);
                        path = Win32.ProcessPath(pid);
                        try { if (path != null) name = FileVersionInfo.GetVersionInfo(path).FileDescription; } catch { }
                        if (string.IsNullOrWhiteSpace(name)) name = p.ProcessName;
                    }
                    catch { }
                    if (!string.IsNullOrWhiteSpace(s.DisplayName) && !s.DisplayName.StartsWith('@')) name = s.DisplayName;
                    if (string.IsNullOrWhiteSpace(name)) continue;                 // the app is gone already
                }
                else name = L.T("System sounds");

                if (!apps.TryGetValue(name, out var app))
                    apps[name] = app = new AppSound { Name = name, IconPath = path, System = system };
                app.Sessions.Add(s);
            }
        }
        catch (Exception ex) { Log.Write("AudioDevices.Apps", ex); }
    }
}
