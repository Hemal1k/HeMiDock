using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;

namespace HeMiDock;

/// <summary>What the status icons show, read at one moment.</summary>
sealed record StatusSnapshot(
    List<string> Mic, List<string> Cam, List<string> Place, bool Dnd, string Vpn, bool MicMuted, IntPtr[] Layouts, IntPtr Layout, int Removable,
    (string Glyph, bool Connected, string Tip, bool Both) Net, (float Level, bool Mute, string Name)? Audio,
    (int Percent, bool Plugged, bool Charging, bool Saver, int SecondsLeft)? Battery, bool EnergySaving, bool MaximumPerformance, bool UpdateRestart, bool Security);

/// <summary>
/// The state of the status icons, read in the background: it took 65 ms on the thread of the interface every few seconds
/// (network adapters, the microphone and the camera in the registry, the sound devices), which made every window of the app
/// stop for a moment – the highlight in the settings stuck, the animations jerked. The dock and the top bar asking at the
/// same time share one reading.
/// </summary>
static class StatusData
{
    static Task<StatusSnapshot> _reading;

    /// <summary>The last reading (null before the first one).</summary>
    public static StatusSnapshot Last { get; private set; }

    public static async Task<StatusSnapshot> ReadAsync()
    {
        if (_reading is not { IsCompleted: false }) _reading = Task.Run(Read);
        try { return Last = await _reading; }
        catch (Exception ex) { Log.Write("Status", ex); return Last; }
    }

    static StatusSnapshot Read()
    {
        var s = DockSettings.Current;
        var battery = StatusInfo.Battery();
        bool plugged = battery?.Plugged ?? true;
        return new StatusSnapshot(
            s.ShowPrivacy ? Privacy.InUse("microphone") : new List<string>(),
            s.ShowCameraUse ? Privacy.InUse("webcam") : new List<string>(),
            s.ShowLocationUse ? Privacy.InUse("location") : new List<string>(),
            Dnd.IsOn, Vpn.Active(), AudioControl.MicNow() is { Mute: true },
            InputLanguage.Layouts(), InputLanguage.Current,
            s.ShowRemovable ? RemovableDrives.Now().Count : 0,
            StatusInfo.Network(), AudioControl.Now(), battery,
            SystemPower.EnergySaving(plugged) || battery is { Saver: true },
            SystemPower.MaximumPerformance(plugged), s.ShowStatusSigns && SystemPower.UpdatePending,
            s.ShowSecurity && SecurityStatus.Refresh());
    }
}

/// <summary>
/// Bluetooth for the status icons and the control center: is there a radio, is it on, which devices are connected.
/// Watched once for the whole app.
/// </summary>
static class BluetoothWatch
{
    static RadioSwitch _radio;
    static bool _started, _checking, _again;

    public static bool Present => _radio != null;
    public static bool On { get; private set; }
    /// <summary>Names of the connected devices.</summary>
    public static List<string> Connected { get; private set; } = new();
    /// <summary>The charge of the connected devices that tell it, by name.</summary>
    public static Dictionary<string, int> Battery { get; private set; } = new();
    public static event Action Changed;

    /// <summary>"Mi Silent Mouse 80 %" – the name with the charge when the device tells it.</summary>
    public static string WithBattery(string name) => Battery.TryGetValue(name, out int p) ? $"{name} {p} %" : name;

    public const string ContainerKey = "System.Devices.Aep.ContainerId";
    const string BatteryKey = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";   // the battery level Windows shows in its Bluetooth settings

    /// <summary>
    /// The charge of a connected device as Windows shows it (headphones, mice …): it is kept by the device nodes of the
    /// device (its container), not by the Bluetooth endpoint; null when the device does not tell it.
    /// </summary>
    public static async Task<int?> BatteryOf(Windows.Devices.Enumeration.DeviceInformation endpoint)
    {
        try
        {
            if (!endpoint.Properties.TryGetValue(ContainerKey, out var c) || c is not Guid container || container == Guid.Empty) return null;
            var nodes = await Windows.Devices.Enumeration.DeviceInformation.FindAllAsync($"System.Devices.ContainerId:=\"{{{container}}}\"",
                new[] { BatteryKey }, Windows.Devices.Enumeration.DeviceInformationKind.Device);
            foreach (var n in nodes)
                if (n.Properties.TryGetValue(BatteryKey, out var v) && v != null && Convert.ToInt32(v) is >= 0 and <= 100 and var p) return p;
        }
        catch (Exception ex) { Log.Write("Bluetooth battery", ex); }
        return null;
    }

    public static async void Start()
    {
        if (_started) return;
        _started = true;
        try
        {
            _radio = await RadioSwitch.FindAsync(Windows.Devices.Radios.RadioKind.Bluetooth);
            if (_radio != null) _radio.StateChanged += () => Ui.Post(() => _ = CheckAsync());
        }
        catch (Exception ex) { Log.Write("Bluetooth", ex); }
        await CheckAsync();
    }

    static long _checkedAt;

    /// <summary>
    /// With the reading of the status icons (every 5 seconds): the connected devices listed again, so a device connected or
    /// disconnected shows within 5 seconds; once for the dock and the top bar together (they read at the same moment). The
    /// radio switched on or off comes at once by its own event.
    /// </summary>
    public static Task RecheckAsync()
    {
        if (Environment.TickCount64 - _checkedAt < 1_500) return Task.CompletedTask;
        return CheckAsync();
    }

    public static async Task CheckAsync()
    {
        if (_checking) { _again = true; return; }
        _checking = true;
        _checkedAt = Environment.TickCount64;
        try
        {
            var names = new List<string>();
            var battery = new Dictionary<string, int>();
            bool on = _radio?.State == Windows.Devices.Radios.RadioState.On;
#if DEBUG
            if (Simulation.Bluetooth) { if (on) foreach (var d in Simulation.BluetoothDevices.Where(d => d.Connected)) { names.Add(d.Name); battery[d.Name] = 80; } }
            else
#endif
            if (on)
                foreach (var selector in new[]
                {
                    Windows.Devices.Bluetooth.BluetoothDevice.GetDeviceSelectorFromConnectionStatus(Windows.Devices.Bluetooth.BluetoothConnectionStatus.Connected),
                    Windows.Devices.Bluetooth.BluetoothLEDevice.GetDeviceSelectorFromConnectionStatus(Windows.Devices.Bluetooth.BluetoothConnectionStatus.Connected)
                })
                    foreach (var d in await Windows.Devices.Enumeration.DeviceInformation.FindAllAsync(selector, new[] { ContainerKey }, Windows.Devices.Enumeration.DeviceInformationKind.AssociationEndpoint))
                    {
                        if (string.IsNullOrWhiteSpace(d.Name) || names.Contains(d.Name)) continue;
                        names.Add(d.Name);
                        if (await BatteryOf(d) is int p) battery[d.Name] = p;
                    }
            bool changed = on != On || !names.SequenceEqual(Connected) || battery.Count != Battery.Count || battery.Any(b => !Battery.TryGetValue(b.Key, out int was) || was != b.Value);
            On = on;
            Connected = names;
            Battery = battery;
            if (changed) Changed?.Invoke();
        }
        // E_ABORT: Windows broke off the listing (sleep, the radio switched off meanwhile) – the next poll retries without treating it as a fault.
        catch (System.Runtime.InteropServices.COMException ex) when (ex.HResult == unchecked((int)0x80004004)) { Diag.Write("Bluetooth", "listing broken off by Windows"); }
        catch (Exception ex) { Log.Write("Bluetooth devices", ex); }
        finally
        {
            _checking = false;
            // A connection change that arrived while Windows was still listing devices must not be lost.
            if (_again)
            {
                _again = false;
                _checkedAt = 0;
                Ui.Post(() => _ = CheckAsync());
            }
        }
    }
}

/// <summary>
/// The status icons as one button (a click opens the control center): privacy, Do not disturb, VPN, muted microphone,
/// weather, network, Bluetooth, volume and battery – each by its setting. The one implementation for the top bar (its own
/// button) and the dock (inside its status button): they were written twice and every fix had to be made on both.
/// </summary>
sealed class StatusParts
{
    public Button Button { get; }
    readonly StackPanel _icons = new() { Orientation = Orientation.Horizontal, Spacing = 10, VerticalAlignment = VerticalAlignment.Center };
    readonly FontIcon _privacy = Glyph(""), _dnd = Glyph(""), _vpn = Glyph(""), _micMute = Glyph(""), _weather = Glyph(""), _net = Glyph(""), _bt = Glyph(""), _vol = Glyph("");
    /// <summary>The small Wi-Fi sign on the cable icon while Wi-Fi and a cable are connected at once.</summary>
    readonly FontIcon _netCable = new() { Glyph = "", HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Bottom, Visibility = Visibility.Collapsed };
    Grid _netBox;
    readonly BatteryIcon _bat = new();
    readonly Path _powerSaver = PowerIcon("M13.8,2.2 C7.2,1.6 2.1,4.7 2.1,9.2 C2.1,12.1 4.3,14 7.1,14 C11.5,14 14.2,9.4 13.8,2.2 Z M3.4,12.8 C5.8,10.1 8.4,7.7 12.1,4.3");
    readonly Path _powerPerformance = PowerIcon("M2,12 A6,6 0 1 1 14,12 M8,8 L11.5,4.5 M3,12 H13");
    readonly TextBlock _weatherText = Text(), _volText = Text(), _batText = Text();
    readonly Grid _btIcon = new() { VerticalAlignment = VerticalAlignment.Center };
    readonly Line _btOff;
    // a device connected: the "connected" Bluetooth sign, a dot on each side of the rune (the brighter icon alone was hardly
    // seen, a dot under it looked like the mark of a running app)
    readonly Ellipse _btLeft = BtDot(HorizontalAlignment.Left), _btRight = BtDot(HorizontalAlignment.Right);
    readonly TextBlock _btText = Text();
    // updates of Windows wait for a restart: a circular arrow with a dot of the accent colour (the icon of Windows for it is
    // drawn by its own taskbar only, never given to another one)
    readonly FontIcon _update = Glyph("");
    // a new version of a HeMi app: an "H" with a small arrow down in the accent colour (not the plain arrow of Downloads);
    // a click opens HeMi Launcher (without it: the menu to install HeMiDock)
    readonly Grid _appUpdate = new() { VerticalAlignment = VerticalAlignment.Center, Visibility = Visibility.Collapsed, Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent) };
    // drawn as the icon of HeMi Launcher's website button: a rounded square with "H" and the dot, beside it a small arrow down
    readonly Viewbox _appUpdateIcon = new() { IsHitTestVisible = false, VerticalAlignment = VerticalAlignment.Center };
    // an app uses the location: its own orange pin beside the one of the microphone / camera (as Windows shows it)
    readonly FontIcon _place = Glyph("");
    // Windows Security: a shield with a dot of the state (yellow: an action recommended, red: needed); its own clicks
    readonly FontIcon _shield = Glyph("");
    // a check in the shield while all is well (as the icon of Windows Security); the shield with "!" when it wants something
    readonly FontIcon _shieldCheck = new() { Glyph = "", FontSize = 8, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 1, 0, 0), IsHitTestVisible = false };
    // the check while all is well: drawn, with the line of the shield and in its optical middle (above the geometric one – the
    // shield ends in a point); the check of the font was thinner than the shield and sat low
    readonly Polyline _shieldTick = new() { StrokeThickness = 1.1, StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round, StrokeLineJoin = PenLineJoin.Round, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, IsHitTestVisible = false, Visibility = Visibility.Collapsed };
    readonly Ellipse _shieldDot = new() { Width = 6, Height = 6, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(0, 0, -2, -1), IsHitTestVisible = false, Visibility = Visibility.Collapsed };
    readonly Grid _security = new() { VerticalAlignment = VerticalAlignment.Center, Visibility = Visibility.Collapsed, Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent) };
    readonly Grid _updateIcon = new() { VerticalAlignment = VerticalAlignment.Center, Visibility = Visibility.Collapsed, Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent) };
    readonly bool _topBar;

    /// <summary>
    /// Do not disturb at the clock: the moon left of the time and date (the bar puts it into its clock) instead of the one
    /// among the status icons – that one only while the clock is not shown (<see cref="ClockShown"/>).
    /// </summary>
    public Viewbox ClockMoon { get; } = new()
    {
        Width = 14, Height = 14, VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center,
        Margin = new Thickness(0, 0, 4, 0), Visibility = Visibility.Collapsed, Child = MoonDrawing()
    };

    /// <summary>The moon of Do not disturb on a 16 × 16 canvas: an outlined crescent like the other status icons (the user's choice).</summary>
    static Canvas MoonDrawing()
    {
        var canvas = new Canvas { Width = 16, Height = 16 };
        canvas.Children.Add(new Microsoft.UI.Xaml.Shapes.Path
        {
            Data = (Geometry)Microsoft.UI.Xaml.Markup.XamlBindingHelper.ConvertValue(typeof(Geometry), "M9.3,1.6 A6.5,6.5 0 1 0 14.6,10.9 A5.3,5.3 0 0 1 9.3,1.6 Z"),
            Stroke = ThemeBrush.Get("TextFillColorPrimaryBrush"), StrokeThickness = 1.3, StrokeLineJoin = PenLineJoin.Round
        });
        return canvas;
    }

    /// <summary>Is the clock of the bar shown (then Do not disturb is the moon at it).</summary>
    public Func<bool> ClockShown { get; set; }

    bool _dndOn;

    /// <summary>The moon of Do not disturb at the clock or among the icons (also when the clock is shown or hidden).</summary>
    public void ShowDnd()
    {
        bool on = S.ShowStatusSigns && _dndOn;
        bool atClock = on && ClockShown?.Invoke() == true;
        _dnd.Visibility = V(on && !atClock);
        ClockMoon.Visibility = V(atClock);
    }

    static Ellipse BtDot(HorizontalAlignment side) => new()
    {
        Width = 3, Height = 3, HorizontalAlignment = side, VerticalAlignment = VerticalAlignment.Center, Visibility = Visibility.Collapsed,
        IsHitTestVisible = false, Fill = ThemeBrush.Get("TextFillColorPrimaryBrush")
    };
    readonly StackPanel _batPanel = new() { Orientation = Orientation.Horizontal, Spacing = 5 };
    readonly StackPanel _btPanel = new() { Orientation = Orientation.Horizontal, Spacing = 4 };
    readonly StackPanel _volPanel = new() { Orientation = Orientation.Horizontal, Spacing = 4 };

    static DockSettings S => DockSettings.Current;

    static FontIcon Glyph(string g) => new() { Glyph = g, FontSize = 15, VerticalAlignment = VerticalAlignment.Center };
    static Path PowerIcon(string geometry) => new()
    {
        Data = (Geometry)Microsoft.UI.Xaml.Markup.XamlBindingHelper.ConvertValue(typeof(Geometry), geometry),
        Width = 16, Height = 16, Stretch = Stretch.Uniform, Stroke = ThemeBrush.Get("TextFillColorPrimaryBrush"),
        StrokeThickness = 1.35, StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round,
        StrokeLineJoin = PenLineJoin.Round, VerticalAlignment = VerticalAlignment.Center, Visibility = Visibility.Collapsed,
        IsHitTestVisible = false
    };
    // cut to the height of the letters (as the keyboard language): with the room of the line the numbers sat higher than the icons
    static TextBlock Text() => new() { FontSize = 12, VerticalAlignment = VerticalAlignment.Center, TextLineBounds = TextLineBounds.Tight };

    public StatusParts(Button host = null)
    {
        _privacy.Foreground = _place.Foreground = ThemeBrush.Get("SystemFillColorCautionBrush");
        ToolTipService.SetToolTip(ClockMoon, L.T("Do not disturb"));
        _netBox = new Grid { VerticalAlignment = VerticalAlignment.Center, Children = { _net, _netCable } };
        _btOff = new Line { X1 = 0, Y1 = 0, X2 = 1, Y2 = 1, Stretch = Stretch.Fill, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, StrokeThickness = 1.4, IsHitTestVisible = false, Stroke = ThemeBrush.Get("TextFillColorPrimaryBrush") };
        _btIcon.Children.Add(_bt);
        _btIcon.Children.Add(_btOff);
        _btIcon.Children.Add(_btLeft);
        _btIcon.Children.Add(_btRight);
        _btPanel.Children.Add(_btIcon);
        _btPanel.Children.Add(_btText);
        _topBar = host == null;
        _volPanel.Children.Add(_vol);
        _volPanel.Children.Add(_volText);
        _batPanel.Children.Add(_bat);
        _batPanel.Children.Add(_batText);
        _updateIcon.Children.Add(_update);
        _updateIcon.Children.Add(new Ellipse
        {
            Width = 5, Height = 5, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Bottom,
            Margin = new Thickness(0, 0, -1, -1), IsHitTestVisible = false, Fill = ThemeBrush.Get("AccentFillColorDefaultBrush")
        });
        _security.Children.Add(_shield);
        _security.Children.Add(_shieldCheck);
        _security.Children.Add(_shieldTick);
        _security.Children.Add(_shieldDot);
        // left: the control center like the other status icons; right: the menu of Windows Security (not the control center,
        // which the right button of the status icons opens otherwise)
        _security.RightTapped += (_, e) => { e.Handled = true; TrayView.SecurityMenu(_security); };
        // the sign of updates waiting: left the control center, right a menu to finish them
        _updateIcon.RightTapped += (_, e) => { e.Handled = true; UpdateMenu(_updateIcon); };
        _appUpdateIcon.Child = AppUpdateDrawing();
        _appUpdate.Children.Add(_appUpdateIcon);
        _appUpdate.Tapped += (_, e) => { e.Handled = true; AppUpdateMenu(_appUpdate); };
        _appUpdate.RightTapped += (_, e) => { e.Handled = true; AppUpdateMenu(_appUpdate); };
        foreach (var e in new UIElement[] { _appUpdate, _updateIcon, _security, _privacy, _place, _dnd, _vpn, _micMute, _weather, _weatherText, _netBox, _btPanel, _volPanel, _powerSaver, _powerPerformance, _batPanel }) _icons.Children.Add(e);
        if (host != null) { Button = host; host.Content = _icons; }      // the dock: its own button (its place, click and wheel)
        else
        {
            Button = new Button { Style = (Style)Application.Current.Resources["DockButton"], Padding = new Thickness(8, 0, 8, 0), Content = _icons, VerticalAlignment = VerticalAlignment.Stretch };
            Button.PointerWheelChanged += (_, e) => { e.Handled = true; Wheel(e, Button); Update(); };
        }
        // Bluetooth and the volume at once when Windows tells a change (not with the next reading of all icons); while shown
        Action bluetooth = () => Ui.Post(ShowBluetooth);
        Action volume = () => { if (_volumePosted) return; _volumePosted = true; Ui.Post(() => { _volumePosted = false; ShowVolumeNow(); }); };
        Action update = ShowAppUpdate;
        // everything else by the one StatusHub of the app (the dock and the top bar share its readings)
        Action<StatusSnapshot> fresh = Show;
        _icons.Loaded += (_, _) => { BluetoothWatch.Changed += bluetooth; AudioControl.Changed += volume; Updater.Changed += update; StatusHub.Changed += fresh; ShowAppUpdate(); Update(); };
        _icons.Unloaded += (_, _) => { BluetoothWatch.Changed -= bluetooth; AudioControl.Changed -= volume; Updater.Changed -= update; StatusHub.Changed -= fresh; };
    }

    /// <summary>Along the bar (the dock at a side edge: one under another).</summary>
    public Orientation Orientation { set => _icons.Orientation = value; }

    volatile bool _volumePosted;

    /// <summary>Like iOS: the icon is bright only with a device connected, dim without one, not shown while off.</summary>
    public void ShowBluetooth()
    {
        _btPanel.Visibility = V(BluetoothWatch.Present && BluetoothWatch.On && S.ShowBluetooth);   // turned off: no icon at all
        bool linked = BluetoothWatch.On && BluetoothWatch.Connected.Count > 0;
        _bt.Opacity = !BluetoothWatch.On ? 0.5 : linked ? 1 : 0.6;
        _btOff.Visibility = V(!BluetoothWatch.On);
        _btLeft.Visibility = _btRight.Visibility = V(linked);
        // the top bar can show the charge of the connected devices next to the icon
        var charges = linked && _topBar && S.ShowBluetoothBattery
            ? BluetoothWatch.Connected.Where(BluetoothWatch.Battery.ContainsKey).Select(n => BluetoothWatch.Battery[n] + " %").ToList() : new List<string>();
        _btText.Text = string.Join(" · ", charges);
        _btText.Visibility = V(charges.Count > 0);
    }

    public void ShowVolumeNow()
    {
        if (AudioControl.Now() is not { } v) return;
        _vol.Glyph = AudioControl.Glyph(v.Level, v.Mute);
        _volText.Text = ((int)Math.Round(v.Level * 100)).ToString();
    }

    /// <summary>The wheel over the status icons sets the volume (by 2 %).</summary>
    public static void Wheel(PointerRoutedEventArgs e, UIElement on)
    {
        if (AudioControl.Now() is not { } v) return;
        AudioControl.SetLevel(Math.Clamp(v.Level + (e.GetCurrentPoint(on).Properties.MouseWheelDelta > 0 ? 0.02f : -0.02f), 0f, 1f));
    }

    static Visibility V(bool on) => on ? Visibility.Visible : Visibility.Collapsed;

    /// <summary>
    /// The icon of new versions on a 21 × 16 canvas: the square with "H" and the dot of the HeMi website (as the web button
    /// of HeMi Launcher draws it, in the colour of the text) and a small arrow down on its right.
    /// </summary>
    static Canvas AppUpdateDrawing()
    {
        Brush ink = ThemeBrush.Get("TextFillColorPrimaryBrush");
        Microsoft.UI.Xaml.Shapes.Path Stroke(string data, double width) => new()
        {
            Data = (Geometry)Microsoft.UI.Xaml.Markup.XamlBindingHelper.ConvertValue(typeof(Geometry), data),
            Stroke = ink, StrokeThickness = width, StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round, StrokeLineJoin = PenLineJoin.Round
        };
        var canvas = new Canvas { Width = 21, Height = 16 };
        canvas.Children.Add(Stroke("M4.5,0.7 L11.5,0.7 A3.8,3.8 0 0 1 15.3,4.5 L15.3,11.5 A3.8,3.8 0 0 1 11.5,15.3 L4.5,15.3 A3.8,3.8 0 0 1 0.7,11.5 L0.7,4.5 A3.8,3.8 0 0 1 4.5,0.7 Z", 1.3));
        canvas.Children.Add(Stroke("M5.25,4.25 L5.25,11.75 M10.75,4.25 L10.75,11.75 M5.25,8 L10.75,8", 1.7));
        var dot = new Ellipse { Width = 2.4, Height = 2.4, Fill = ink };
        Canvas.SetLeft(dot, 11.55);
        Canvas.SetTop(dot, 2.05);
        canvas.Children.Add(dot);
        canvas.Children.Add(Stroke("M18.6,7 L18.6,14.6 M16.6,12.6 L18.6,14.6 L20.6,12.6", 1.4));
        return canvas;
    }

    /// <summary>The sign of a new version of HeMiDock (found on GitHub) with its tooltip.</summary>
    void ShowAppUpdate()
    {
        double size = S.StatusIconSize;
        _appUpdateIcon.Height = size;
        _appUpdateIcon.Width = Math.Round(size * 21 / 16);
        if (HeMiLauncher.Present)
        {
            // what HeMi Launcher found for all HeMi apps
            var found = HeMiLauncher.Updates;
            _appUpdate.Visibility = V(found.Count > 0);
            if (found.Count > 0) ToolTipService.SetToolTip(_appUpdate, L.T("New versions in HeMi Launcher:") + "\n" + string.Join("\n", found) + "\n" + L.T("Click: open HeMi Launcher"));
            return;
        }
        var release = Updater.Available;
        _appUpdate.Visibility = V(release != null || Updater.Busy != null);
        // while it downloads / installs: how far it is
        if (Updater.Busy is { } busy) ToolTipService.SetToolTip(_appUpdate, busy);
        else if (release != null) ToolTipService.SetToolTip(_appUpdate, L.T("HeMiDock {0} is available.", release.Version.ToString(3)) + "\n" + L.T("Click: install"));
    }

    /// <summary>The menu of the sign of a new version: install it (or download it, portable), see what is new, skip it.</summary>
    static void AppUpdateMenu(FrameworkElement at)
    {
        if (HeMiLauncher.Present) { HeMiLauncher.Open(); return; }               // HeMi Launcher shows and installs them
        if (Updater.Busy != null) return;                                      // downloading or installing already
        if (Updater.Available is not { } release) return;
        var menu = new MenuFlyout();
        void Add(string text, Action click, bool bold = false)
        {
            var item = new MenuFlyoutItem { Text = text, FontWeight = bold ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal };
            item.Click += (_, _) => click();
            menu.Items.Add(item);
        }
        string v = release.Version.ToString(3);
        Add(L.T(Updater.Installed ? "Install HeMiDock {0}" : "Download HeMiDock {0}", v), () => _ = Updater.InstallAsync(release), bold: true);
        Add(L.T("What's new"), () => Fg.Open(release.Page));
        menu.Items.Add(new MenuFlyoutSeparator());
        Add(L.T("Skip this version"), Updater.Skip);
        menu.ShowAt(at, new Microsoft.UI.Xaml.Controls.Primitives.FlyoutShowOptions { Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.Auto });
    }

    /// <summary>The menu of the sign of waiting updates: finish them with a restart or a shutdown, or open Windows Update.</summary>
    static void UpdateMenu(FrameworkElement at)
    {
        var menu = new MenuFlyout();
        void Add(string text, Action click, bool bold = false)
        {
            var item = new MenuFlyoutItem { Text = L.T(text), FontWeight = bold ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal };
            item.Click += (_, _) => click();
            menu.Items.Add(item);
        }
        Add(SystemPower.UpdateRestart, SystemPower.UpdateAndRestart, bold: true);
        Add(SystemPower.UpdateShutDown, () => SystemPower.ShutDown(restart: false, update: true));
        menu.Items.Add(new MenuFlyoutSeparator());
        Add("Open Windows Update", () => Fg.Open("ms-settings:windowsupdate"));
        menu.ShowAt(at, new Microsoft.UI.Xaml.Controls.Primitives.FlyoutShowOptions { Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.Auto });
    }

    /// <summary>
    /// The shield while Defender is on (and the switch is on): the state and the tooltip of the icon of Windows Security,
    /// which is left out of the notification area then.
    /// </summary>
    void ShowSecurity(bool on)
    {
        var item = on ? ShellHost.SecurityIcon() : null;
        _security.Visibility = V(item != null);
        if (item == null) return;
        // 0 all is well, 1 an action recommended, 2 an action needed (a threat found…), 3 no antivirus on at all
        int state = SecurityStatus.NoAntivirus ? 3 : SecurityStatus.StateOf(item.Picture);
        _shield.Glyph = state is 1 or 2 ? "\uE730" : "\uEA18";          // the shield with "!" / the shield
        _shieldCheck.Glyph = state == 3 ? "\uE711" : "\uE73E";           // inside: × / a check
        _shieldCheck.Visibility = V(state == 3);                         // × when no antivirus is on
        _shieldTick.Visibility = V(state == 0);                          // the drawn check when all is well
        _shieldDot.Visibility = Visibility.Collapsed;
        foreach (var g in new[] { _shield, _shieldCheck })
        {
            if (state == 0) g.ClearValue(IconElement.ForegroundProperty);
            else g.Foreground = ThemeBrush.Get(state == 1 ? "SystemFillColorCautionBrush" : "SystemFillColorCriticalBrush");
        }
        // the check in the colour of the shield (that of the dock or of the top bar, light or dark)
        if (state == 0) _shieldTick.SetBinding(Shape.StrokeProperty, new Microsoft.UI.Xaml.Data.Binding { Source = _shield, Path = new PropertyPath("Foreground") });
        string tip = state == 3 ? L.T("No antivirus is on – the PC is not protected.") : item.Title;
        ToolTipService.SetToolTip(_security, tip);
    }

    /// <summary>At once with what is known; the fresh state comes from <see cref="StatusHub"/> (one reading for every bar).</summary>
    public void Update()
    {
        if (StatusData.Last is { } last) Show(last);
        StatusHub.Refresh();
    }

    public void Show(StatusSnapshot d)
    {
        foreach (var g in new[] { _privacy, _place, _dnd, _vpn, _micMute, _weather, _update, _shield }) g.FontSize = S.StatusIconSize;
        _shieldCheck.FontSize = Math.Round(S.StatusIconSize * 0.6);
        {
            // the check in a square of the icon: half its size, half a pixel above the middle
            double s = S.StatusIconSize, w = s * 0.5, cx = s / 2, cy = s / 2 - 0.5;
            _shieldTick.Width = _shieldTick.Height = s;
            _shieldTick.StrokeThickness = Math.Max(1, s * 0.075);
            _shieldTick.Points = new PointCollection
            {
                new Windows.Foundation.Point(cx - w * 0.45, cy + w * 0.02),
                new Windows.Foundation.Point(cx - w * 0.12, cy + w * 0.33),
                new Windows.Foundation.Point(cx + w * 0.45, cy - w * 0.30),
            };
        }
        ShowSecurity(d.Security);
        _place.Visibility = V(d.Place.Count > 0);
        _updateIcon.Visibility = V(d.UpdateRestart);
        // the symbols of Wi-Fi, Bluetooth and the volume fill less of their square than the battery: a little larger, so they look
        // as big as the icons of the apps next to them; the cable network (a full monitor) at its size (larger, it outgrew them)
        var (glyph, connected, tip, _) = d.Net;
        bool wifi = tip?.StartsWith("Wi-Fi", StringComparison.OrdinalIgnoreCase) == true;
        _net.FontSize = Math.Round(S.StatusIconSize * (wifi && !d.Net.Both ? 1.1 : 1.0));
        _bt.FontSize = Math.Round(S.StatusIconSize * 1.1);
        _vol.FontSize = Math.Round(S.StatusIconSize * 1.1);
        _bat.Size = S.StatusIconSize + 1;
        _powerSaver.Width = _powerSaver.Height = _powerPerformance.Width = _powerPerformance.Height = S.StatusIconSize;
        bool saving = d.EnergySaving || d.Battery is { Saver: true };
        bool performance = !saving && d.MaximumPerformance;
        _powerSaver.Visibility = V(saving);
        _powerPerformance.Visibility = V(performance);
        if (saving) ToolTipService.SetToolTip(_powerSaver, L.T("Battery saver"));
        if (performance) ToolTipService.SetToolTip(_powerPerformance, L.T("Best performance"));
        _btOff.Width = _btOff.Height = Math.Round(S.StatusIconSize * 0.85);   // as big as the icon, not the whole bar
        var (mic, cam) = (d.Mic, d.Cam);
        _privacy.Visibility = V(mic.Count + cam.Count > 0);
        _privacy.Glyph = mic.Count > 0 ? "" : "";
        _dndOn = d.Dnd;
        ShowDnd();
        _vpn.Visibility = V(S.ShowStatusSigns && d.Vpn != null);
        _micMute.Visibility = V(S.ShowStatusSigns && d.MicMuted);
        // Wi-Fi and a cable at once: the cable (it carries the traffic) big, the Wi-Fi small at its lower right corner (the
        // user's choice)
        _net.Glyph = d.Net.Both ? "" : glyph;
        _net.Opacity = connected ? 1 : 0.4;
        _netCable.Glyph = glyph;
        _netCable.Visibility = V(d.Net.Both);
        _netCable.FontSize = Math.Round(S.StatusIconSize * 0.6);
        _net.Margin = d.Net.Both ? new Thickness(0, 0, Math.Round(S.StatusIconSize * 0.45), 0) : new Thickness(0);
        _netBox.Visibility = V(S.ShowWifi && (connected || !StatusHub.WifiOff));   // Wi-Fi turned off and no cable: no icon at all
        _ = BluetoothWatch.RecheckAsync();
        ShowBluetooth();
        var tips = new List<string> { tip };
        if (d.UpdateRestart) tips.Insert(0, L.T("Updates of Windows: restart to finish them"));
        if (mic.Count > 0) tips.Add(L.T("Microphone") + ": " + string.Join(", ", mic.Distinct()));
        if (cam.Count > 0) tips.Add(L.T("Camera") + ": " + string.Join(", ", cam.Distinct()));
        if (d.Place.Count > 0) tips.Add(L.T("Location") + ": " + string.Join(", ", d.Place.Distinct()));
        if (BluetoothWatch.Connected.Count > 0) tips.Add("Bluetooth: " + string.Join(", ", BluetoothWatch.Connected.Select(BluetoothWatch.WithBattery)));
        ToolTipService.SetToolTip(Button, string.Join("\n", tips.Where(t => !string.IsNullOrEmpty(t))));
        if (d.Audio is { } v)
        {
            _vol.Glyph = AudioControl.Glyph(v.Level, v.Mute);
            _volPanel.Visibility = V(S.ShowVolume);
            _volText.Visibility = V(S.ShowVolumePercent);
            _volText.Text = ((int)Math.Round(v.Level * 100)).ToString();
        }
        if (d.Battery is { } b && S.ShowBattery)
        {
            _batPanel.Visibility = Visibility.Visible;
            _bat.Show(b.Percent, b.Plugged, b.Charging);
            _batText.Text = S.ShowBatteryPercent ? b.Percent + " %" : "";
            string batteryState = b.Charging ? "Cargando" : b.Plugged ? "Conectado a la corriente" : "Con batería";
            string batteryTip = $"{batteryState} · {b.Percent} %";
            if (b.SecondsLeft > 0 && !b.Charging)
            {
                var remaining = TimeSpan.FromSeconds(b.SecondsLeft);
                batteryTip += $" · {remaining.Hours} h {remaining.Minutes} min restantes";
            }
            ToolTipService.SetToolTip(_batPanel, batteryTip);
        }
        else _batPanel.Visibility = Visibility.Collapsed;
        bool weather = S.WeatherOn && Weather.Text.Length > 0;
        _weather.Visibility = _weatherText.Visibility = V(weather);
        if (weather) { _weather.Glyph = Weather.Glyph; _weatherText.Text = Weather.Text; }
    }
}
