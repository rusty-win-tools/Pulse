using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using System.Text.Json;

namespace RustyPreview;

public sealed record ResultEntry(string Title, string Subtitle, string Value, Brush Tint)
{
    public string Description => $"{Title}   {Subtitle}   {Value}".Trim();
}

public sealed partial class MainWindow
{
    private readonly Microsoft.UI.Dispatching.DispatcherQueueTimer _pulseTimer =
        Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread().CreateTimer();
    private readonly DispatcherTimer _jobTimer = new() { Interval = TimeSpan.FromSeconds(2) };
    private string _monitorState = "Connecting";
    private bool _pulseClosed, _hideOldUsage;
    private JsonElement _current;
    private Action<string, uint?, uint?, ulong?>? _openProcesses;
    private Action? _redrawDashboard;
    private Action? _refreshSessionLeaders;

    partial void OnPreviewClosed()
    {
        _pulseClosed = true;
        _pulseTimer.Stop();
        _jobTimer.Stop();
        foreach (var provider in _providers.Values) provider.Pending?.Cancel();
        _tray?.Dispose();
        _floating?.Close();
    }

    private static StackPanel PulsePanel(params UIElement[] controls)
    {
        var box = new StackPanel { Spacing = 10 };
        foreach (var control in controls) box.Children.Add(control);
        return box;
    }

    private static TextBlock Note(string text) => new()
    {
        Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true
    };

    private static Grid Across(params FrameworkElement[] children)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        foreach (var child in children)
        {
            Grid.SetColumn(child, grid.ColumnDefinitions.Count);
            grid.ColumnDefinitions.Add(new ColumnDefinition());
            grid.Children.Add(child);
        }
        return grid;
    }

    private static Grid WithTools(UIElement tools, FrameworkElement content)
    {
        var grid = new Grid { RowSpacing = 12 };
        grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        grid.RowDefinitions.Add(new RowDefinition());
        Grid.SetRow(content, 1);
        grid.Children.Add(tools);
        grid.Children.Add(content);
        return grid;
    }

    private static ComboBox Choices(string title, params string[] options) => new()
    {
        Header = title, ItemsSource = options, SelectedIndex = options.Length == 0 ? -1 : 0, HorizontalAlignment = HorizontalAlignment.Stretch
    };

    private static double? Reading(JsonElement number) =>
        number.ValueKind == JsonValueKind.Number ? number.GetDouble() : null;

    private static string Unit(JsonElement number, string suffix) =>
        Reading(number) is double value ? $"{value:N1}{suffix}" : "N/A";

    private static string Bytes(JsonElement number, bool rate = false) => Size(Reading(number), rate);

    private static string Size(double? amount, bool rate = false)
    {
        if (amount is not double value) return "N/A";
        string[] units = ["B", "KiB", "MiB", "GiB", "TiB"];
        int i = 0;
        while (value >= 1024 && i < units.Length - 1) { value /= 1024; i++; }
        return $"{value:N1} {units[i]}{(rate ? "/s" : "")}";
    }

    private static string Stamp(JsonElement seconds) =>
        seconds.ValueKind == JsonValueKind.Number && seconds.TryGetInt64(out var value) &&
        value >= DateTimeOffset.MinValue.ToUnixTimeSeconds() && value <= DateTimeOffset.MaxValue.ToUnixTimeSeconds()
            ? DateTimeOffset.FromUnixTimeSeconds(value).ToLocalTime().ToString("MMM d, HH:mm:ss") : "N/A";

    private static string SpanText(double seconds) =>
        $"{(long)seconds / 3600:N0}h {(int)(seconds / 60 % 60):D2}m {seconds % 60:00.0}s";

    private Grid Inspector(string name, ListView list, StackPanel detail)
    {
        AutomationProperties.SetName(list, name);
        list.ItemContainerTransitions = new();
        list.ItemContainerStyle = StyleFor("ResultItem");
        list.ItemTemplate = (DataTemplate)Root.Resources["ResultTemplate"];
        var items = Card(list);
        items.Padding = new Thickness(5);
        detail.Padding = new Thickness(16, 14, 20, 14);
        detail.Spacing = 12;
        var scroll = new ScrollViewer { Content = detail };
        var pane = Card(scroll);
        pane.Padding = new Thickness(0, 5, 0, 5);
        var panes = Across(items, pane);
        panes.ColumnDefinitions[0].Width = new GridLength(.65, GridUnitType.Star);
        int previous = -1;
        list.SelectionChanged += (_, _) =>
        {
            if (list.SelectedIndex < 0 || list.SelectedIndex == previous) return;
            previous = list.SelectedIndex;
            scroll.ChangeView(null, 0, null, true);
        };
        return panes;
    }

    private static Button TileButton(string title, FrameworkElement body, Action? activate, Brush? tint = null)
    {
        var button = new Button
        {
            Style = StyleFor("SubtleButtonStyle"), Padding = new Thickness(0), Content = body,
            HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch,
            CornerRadius = body is Border ? (CornerRadius)Application.Current.Resources["PanelRadius"] : new CornerRadius(6),
            BorderThickness = new Thickness(0)
        };
        AutomationProperties.SetName(button, title);
        ToolTipService.SetToolTip(button, title);
        if (body is Border panel)
        {
            button.PointerEntered += (_, _) => panel.BorderBrush = tint ?? Ink.Cpu;
            button.PointerExited += (_, _) => panel.ClearValue(Border.BorderBrushProperty);
        }
        if (activate != null) button.Click += (_, _) => activate();
        return button;
    }

    private void FocusProcess(JsonElement task) =>
        _openProcesses?.Invoke(task.GetProperty("name").ToString(), task.GetProperty("pid").GetUInt32(),
            null, task.GetProperty("started").GetUInt64());

    private static TextBlock NoteLine(string text) => new()
    {
        Text = text, TextTrimming = TextTrimming.CharacterEllipsis, Margin = new Thickness(5, 3, 5, 3)
    };

    private void BuildPages()
    {
        var devices = BuildDevices();
        var processor = BuildProcessor();
        var activity = BuildActivity();
        void ShowApp(string name) { GoTo(PageId.AppHistory); activity.find(name); }
        var processes = BuildProcesses(ShowApp);
        var details = BuildProcesses(ShowApp, details: true);
        _openProcesses = processes.find;
        var history = BuildRewind(ShowApp);
        var providers = new Dictionary<FrameworkElement, Action>();
        var calls = BuildCalls();
        var usage = BuildUsage();
        ReceivePathsAsync = inputs => _pulseInteraction
            ? throw new InvalidOperationException("Finish the current action before reviewing a usage file.")
            : usage.review(inputs);

        PageId[] resources = [PageId.Cpu, PageId.Memory, PageId.Storage, PageId.Gpu, PageId.Network, PageId.Power];
        void Hardware(int section, string? id)
        {
            GoTo(resources[section]);
            if (id != null) devices.select(section, id);
        }
        var overview = BuildOverview();
        BuildLivePanel(Hardware);
        bool sampling = false, toggling = false;
        string? lastArchiveError = null;
        CanClosePreviewAsync = async exit =>
        {
            if (toggling || _pulseInteraction)
            {
                Notify("Finish the current action before closing.");
                return false;
            }
            return await CloseDashboard(exit);
        };
        void MonitoringState(string action)
        {
            var label = $"{action} monitoring";
            MonitoringGlyph.Glyph = action switch { "Pause" => "\uE769", "Retry" => "\uE72C", _ => "\uE768" };
            AutomationProperties.SetName(Monitoring, label);
            ToolTipService.SetToolTip(Monitoring, label);
            LiveDot.Fill = _pulseTimer.IsRunning ? Ink.Cpu : Ink.Disk;
            _monitorState = action switch { "Retry" => "Offline", "Resume" => "Paused", _ => "Connecting" };
            LiveStatus.Text = _monitorState;
            _refreshFloating?.Invoke();
        }
        PowerIndicator(null);
        _releaseRequest.Click += async (_, _) => await GuardAsync(ReleaseJob);
        _jobTimer.Tick += async (_, _) =>
        {
            if (_pulseTimer.IsRunning || _pulseInteraction || _pulseClosed) return;
            await GuardAsync(async () => PowerIndicator((await CallAsync(new { op = "power_request" })).GetString()));
        };

        void Render()
        {
            if (_current.ValueKind != JsonValueKind.Object || _pulseClosed) return;
            var live = _current.GetProperty("sample");
            var time = DateTimeOffset.FromUnixTimeSeconds(live.GetProperty("at").GetInt64()).ToLocalTime();
            _monitorState = _pulseTimer.IsRunning ? "Live" : "Paused";
            LiveStatus.Text = $"{_monitorState}   {time:HH:mm:ss}";
            _refreshFloating?.Invoke();
            if (_dashboardHidden) return;
            var error = _current.GetProperty("archive_error").GetString();
            if (error != null && error != lastArchiveError) Notify(error, InfoBarSeverity.Warning);
            lastArchiveError = error;
            RefreshRail(live);
            _refreshPanel?.Invoke();
            if (_activeView == overview.content) overview.update(_current);
            if (_activeView == processor.content) processor.update(_current);
            if (_activeView == processes.content) processes.update(_current);
            if (_activeView == details.content) details.update(_current);
            if (_activeView == devices.content) devices.update(_current);
            if (_activeView == activity.content) activity.update(_hideOldUsage ?
                JsonSerializer.SerializeToElement(new { usage = Array.Empty<object>() }) : _current);
        }
        _redrawDashboard = () =>
        {
            Render();
            if (_activeView is { } view && providers.TryGetValue(view, out var refresh)) refresh();
        };

        async Task Sample()
        {
            if (sampling || _pulseClosed) return;
            sampling = true;
            try
            {
                JsonElement reading;
                var watch = _watch;
                try { reading = await CallAsync(new { op = "sample", watch }); }
                catch
                {
                    _pulseTimer.Stop();
                    MonitoringState("Retry");
                    overview.status.Text = "Monitoring stopped. Retry to collect a fresh reading.";
                    throw;
                }
                if (_pulseClosed || !_pulseTimer.IsRunning) return;
                if (!reading.GetProperty("ready").GetBoolean())
                {
                    overview.status.Text = "Taking two readings to calculate activity…";
                    return;
                }
                _current = reading;
                _hideOldUsage = false;
                PowerIndicator(reading.GetProperty("awake").GetString());
                Render();
                if (_dashboardHidden) return;
                if (watch != null && ReferenceEquals(watch, _watch)) _paintInspector?.Invoke(reading.GetProperty("watch"));
                if (_activeView == calls.content) await calls.refresh();
                if (activePage?.Id == PageId.Users) _refreshSessionLeaders?.Invoke();
                if (_activeView == usage.content) await usage.tick();
                if (_activeView == history.content) await history.tick(reading.GetProperty("sample").GetProperty("at").GetInt64());
            }
            finally { sampling = false; }
        }

        async Task Monitor()
        {
            await Sample();
            // A slow inventory scan must not hold the live sampler's reentrancy guard.
            if (_pulseTimer.IsRunning && !_pulseClosed) await RefreshProviders();
        }

        async Task Toggle()
        {
            if (_pulseTimer.IsRunning)
            {
                _pulseTimer.Stop();
                MonitoringState("Resume");
                _redrawDashboard();
                await CallAsync(new { op = "pause" });
            }
            else
            {
                _pulseTimer.Start();
                MonitoringState("Pause");
                await Sample();
            }
        }

        Monitoring.Click += async (_, _) =>
        {
            toggling = true;
            Monitoring.IsEnabled = false;
            try { await GuardAsync(Toggle); }
            finally { toggling = false; Monitoring.IsEnabled = true; }
        };
        _pulseTimer.Interval = TimeSpan.FromSeconds(2);
        _pulseTimer.Tick += async (_, _) => await GuardAsync(Monitor);
        Task ShowCurrent() { Render(); return Task.CompletedTask; }
        void WindowsPage(PageId id, string title, string glyph, string provider, int shortcut = 0)
        {
            var view = BuildWindows(id, provider);
            providers.Add(view.content, view.refresh);
            AddPage(id, title, glyph, view.content, () => { view.refresh(); return Task.CompletedTask; }, shortcut);
        }
        void Device(int index, string title, string glyph, Brush? color = null)
        {
            AddPage(resources[index], title, glyph, devices.content, () =>
            {
                devices.select(index, null);
                return ShowCurrent();
            }, color: color);
        }
        RailSection("Monitor");
        bool started = false;
        AddPage(PageId.Overview, "Overview", "\uE80F", overview.content, async () =>
        {
            if (started) { Render(); return; }
            started = true;
            _pulseTimer.Start();
            await Monitor();
        }, 1);
        AddPage(PageId.Processes, "Processes", "\uE9D9", processes.content, ShowCurrent, 2);
        AddPage(PageId.Details, "Details", "\uE9D5", details.content, ShowCurrent, 9);
        AddPage(PageId.History, "History", "\uE81C", history.content, history.load, 5);
        AddPage(PageId.AppHistory, "App history", "\uE823", activity.content, ShowCurrent, 4);
        AddPage(PageId.Usage, "AI usage", "\uE8EF", usage.content, usage.refresh, 8);
        RailSection("Windows");
        WindowsPage(PageId.Startup, "Startup", "\uE7E8", "startup");
        WindowsPage(PageId.Users, "Users", "\uE716", "users", 6);
        WindowsPage(PageId.Services, "Services", "\uE713", "services");
        RailSection("Hardware");
        AddPage(PageId.Cpu, "CPU cores", "\uE950", processor.content, ShowCurrent, 3, Ink.Cpu);
        Device(1, "Memory", "\uE964", Ink.Memory);
        Device(3, "GPU", "\uE7F4", Ink.Gpu);
        Device(2, "Storage", "\uEDA2", Ink.Disk);
        Device(4, "Network", "\uE968", Ink.Network);
        Device(5, "Power", "\uE945");
        AddPage(PageId.Calls, "Wi-Fi & calls", "\uE701", calls.content, calls.refresh, 7);
        WindowsPage(PageId.Inventory, "Inventory", "\uE977", "inventory");
        BuildFooter();
    }
}
