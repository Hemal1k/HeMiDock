// Written for HeMiDock in place of the logging of ManagedShell (its observers, file log and event arguments): the code
// taken from ManagedShell calls ShellLogger as before, and everything goes to the debug log of the app (debug mode only,
// like the rest of the app; errors with an exception also to log.txt). Nothing was attached to the old logger, so its
// messages were lost.

using System;

namespace ManagedShell.Common.Logging
{
    public static class ShellLogger
    {
        public static void Debug(string message)
        {
            if (Noise(message)) return;
            HeMiDock.Diag.Write("ManagedShell", message);
        }

        // Lines that filled a debug log of a working day (2026-11-30: 13,000 of 16,000 lines) and say nothing about a fault: an
        // icon of the notification area changed (Outlook, an agent every second), the badge of a taskbar button, the AppBar
        // state forwarded to Explorer. "Hiding unwanted Windows taskbar" (Explorer shows it again after full screen…) once a minute.
        static long _hidingAt;
        static bool Noise(string m)
        {
            if (m.StartsWith("NotificationArea: Modified", StringComparison.Ordinal)
                || m.StartsWith("TasksService: ITaskbarList: SetOverlayIcon", StringComparison.Ordinal)
                || m.StartsWith("TasksService: Unknown ITaskbarList Msg", StringComparison.Ordinal)
                || m.StartsWith("TrayService: Forwarding AppBar message ABM_SETSTATE", StringComparison.Ordinal)
                || m.StartsWith("TasksService: Activated window", StringComparison.Ordinal))
                return true;
            if (m.StartsWith("ExplorerHelper: Hiding unwanted", StringComparison.Ordinal))
            {
                long now = Environment.TickCount64;
                if (now - _hidingAt < 60_000) return true;
                _hidingAt = now;
            }
            return false;
        }
        public static void Debug(string message, Exception exception) => HeMiDock.Diag.Write("ManagedShell", message + " " + exception?.Message);
        public static void DebugIf(bool condition, string message) { if (condition) Debug(message); }
        public static void DebugIf(bool condition, string message, Exception exception) { if (condition) Debug(message, exception); }
        public static void Info(string message) => Debug(message);
        public static void Info(string message, Exception exception) => Debug(message, exception);
        public static void Warning(string message) => Debug("warning: " + message);
        public static void Warning(string message, Exception exception) => Debug("warning: " + message, exception);
        public static void Error(string message) => Debug("error: " + message);
        public static void Error(string message, Exception exception) => HeMiDock.Log.Write("ManagedShell: " + message, exception);
        public static void Fatal(string message) => Error(message);
        public static void Fatal(string message, Exception exception) => Error(message, exception);
    }
}
