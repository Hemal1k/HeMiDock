using Microsoft.Win32;

namespace HeMiDock;

/// <summary>
/// "Uninstall" of an app in Start, like the Start menu of Windows: a Store app is removed for this user (after a question in
/// the menu), a classic program runs its own uninstaller (found in the Uninstall keys of the registry by its folder or icon);
/// a program without one opens Installed apps of Settings.
/// </summary>
static class AppUninstall
{
    /// <summary>A Store app (an id with "!") that Windows lets remove: not a part of the system.</summary>
    public static bool IsRemovablePackage(string key)
    {
        if (Family(key) is not { } family) return false;
        try
        {
            var package = new Windows.Management.Deployment.PackageManager().FindPackagesForUser(string.Empty, family).FirstOrDefault();
            return package != null && package.SignatureKind != Windows.ApplicationModel.PackageSignatureKind.System && !package.IsFramework;
        }
        catch { return false; }
    }

    /// <summary>The package family of a Store app: shell:AppsFolder\Family!App → Family; null for other keys.</summary>
    static string Family(string key)
    {
        if (key == null || !AppShell.IsShellKey(key)) return null;
        string id = key[(key.LastIndexOf('\\') + 1)..];
        int bang = id.IndexOf('!');
        return bang > 0 && !id.StartsWith('{') ? id[..bang] : null;
    }

    /// <summary>Removes the Store app for this user (in the background; Windows shows no window).</summary>
    public static async Task RemovePackageAsync(string key, string name)
    {
        try
        {
            var manager = new Windows.Management.Deployment.PackageManager();
            var package = Family(key) is { } family ? manager.FindPackagesForUser(string.Empty, family).FirstOrDefault() : null;
            if (package == null) return;
            Log.Note("Uninstall", "removing the app " + name);
            var result = await manager.RemovePackageAsync(package.Id.FullName);
            if (result.ExtendedErrorCode != null) Log.Note("Uninstall", $"{name}: {result.ErrorText}");
        }
        catch (Exception ex) { Log.Write("Uninstall " + name, ex); }
    }

    /// <summary>Runs the uninstaller of a classic program, or opens Installed apps when none is found.</summary>
    public static void RunUninstaller(string exePath)
    {
        string command = exePath != null ? FindUninstaller(exePath) : null;
        if (command == null) { Fg.Open("ms-settings:appsfeatures"); return; }
        try
        {
            var (file, args) = Split(command);
            Log.Note("Uninstall", "running the uninstaller of " + Path.GetFileName(exePath));
            System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(file, args) { UseShellExecute = true });   // its manifest asks for UAC itself
        }
        catch (Exception ex)
        {
            Log.Write("Uninstall " + exePath, ex);
            Fg.Open("ms-settings:appsfeatures");
        }
    }

    /// <summary>The UninstallString of the program whose folder holds the file (the deepest folder wins) or whose icon is the file.</summary>
    static string FindUninstaller(string exePath)
    {
        string exe = Path.GetFullPath(exePath), best = null;
        int bestLength = 0;
        foreach (var (hive, view) in new[] { (RegistryHive.CurrentUser, RegistryView.Default), (RegistryHive.LocalMachine, RegistryView.Registry64), (RegistryHive.LocalMachine, RegistryView.Registry32) })
        {
            try
            {
                using var root = RegistryKey.OpenBaseKey(hive, view).OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall");
                if (root == null) continue;
                foreach (var name in root.GetSubKeyNames())
                {
                    using var app = root.OpenSubKey(name);
                    if (app?.GetValue("UninstallString") is not string command || string.IsNullOrWhiteSpace(command)) continue;
                    if (app.GetValue("SystemComponent") is int system && system == 1) continue;
                    string icon = (app.GetValue("DisplayIcon") as string)?.Split(',')[0].Trim('"', ' ');
                    if (icon != null && icon.Equals(exe, StringComparison.OrdinalIgnoreCase)) return command;
                    string folder = (app.GetValue("InstallLocation") as string)?.Trim('"', ' ').TrimEnd('\\');
                    if (string.IsNullOrEmpty(folder) || folder.Length <= 3) continue;                       // not a whole drive
                    if (exe.StartsWith(folder + "\\", StringComparison.OrdinalIgnoreCase) && folder.Length > bestLength) { best = command; bestLength = folder.Length; }
                }
            }
            catch { }
        }
        return best;
    }

    /// <summary>"C:\x\unins000.exe" /a, C:\x\uninstall.exe /a or MsiExec.exe /X{…}: the program and its arguments.</summary>
    internal static (string File, string Args) Split(string command)
    {
        command = command.Trim();
        if (command.StartsWith('"'))
        {
            int end = command.IndexOf('"', 1);
            if (end > 0) return (command[1..end], command[(end + 1)..].Trim());
        }
        int exe = command.IndexOf(".exe", StringComparison.OrdinalIgnoreCase);
        if (exe > 0) return (command[..(exe + 4)], command[(exe + 4)..].Trim());
        int space = command.IndexOf(' ');
        return space > 0 ? (command[..space], command[(space + 1)..]) : (command, "");
    }
}
