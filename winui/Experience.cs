using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly DispatcherTimer _pulseTimer = new() { Interval = TimeSpan.FromSeconds(2) };
    private readonly DispatcherTimer _jobTimer = new() { Interval = TimeSpan.FromSeconds(2) };
    private bool _pulseClosed, _hideOldUsage;
    private JsonElement _current;
    private Action<string, uint?, uint?, ulong?>? _openProcesses;

    partial void OnPreviewClosed()
    {
        _pulseClosed = true;
        _pulseTimer.Stop();
        _jobTimer.Stop();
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

    private static void PutRows(ListView list, string[] labels, int selected)
    {
        while (list.Items.Count > labels.Length) list.Items.RemoveAt(list.Items.Count - 1);
        for (int i = 0; i < labels.Length; i++)
        {
            if (i == list.Items.Count) list.Items.Add(labels[i]);
            else if (list.Items[i] as string != labels[i]) list.Items[i] = labels[i];
        }
        list.SelectedIndex = labels.Length == 0 ? -1 : Math.Max(selected, 0);
    }

    private static Grid Inspector(string name, ListView list, StackPanel detail)
    {
        AutomationProperties.SetName(list, name);
        var panes = Across(list, new ScrollViewer { Content = Card(detail) });
        panes.ColumnDefinitions[0].Width = new GridLength(1.35, GridUnitType.Star);
        return panes;
    }

    private static Button TileButton(string title, FrameworkElement body, Action activate)
    {
        var button = new Button
        {
            Style = StyleFor("SubtleButtonStyle"), Padding = new Thickness(0), Content = body,
            HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch
        };
        AutomationProperties.SetName(button, title);
        ToolTipService.SetToolTip(button, title);
        button.Click += (_, _) => activate();
        return button;
    }

    private void FocusProcess(JsonElement task) =>
        _openProcesses?.Invoke(task.GetProperty("name").ToString(), task.GetProperty("pid").GetUInt32(),
            null, task.GetProperty("started").GetUInt64());

    private StackPanel ProcessLeaders(JsonElement data, string metric, int limit)
    {
        var leaders = PulsePanel();
        var rows = data.GetProperty("tasks").EnumerateArray()
            .Where(t => Reading(t.GetProperty(metric)) > 0)
            .OrderByDescending(t => Reading(t.GetProperty(metric))).Take(limit);
        foreach (var row in rows)
        {
            string suffix = metric == "avg_cpu" ? $"   •   GPU {Unit(row.GetProperty("avg_gpu"), "%")}   •   {row.GetProperty("observed")} samples"
                : metric == "ram" ? $"   •   CPU {Unit(row.GetProperty("cpu"), "%")}" : $"   •   {Bytes(row.GetProperty("ram"))}";
            var label = $"{row.GetProperty("name")}   •   PID {row.GetProperty("pid")}   •   {Metric(row, metric)}{suffix}";
            leaders.Children.Add(TileButton(label, NoteLine(label), () => FocusProcess(row)));
        }
        if (leaders.Children.Count == 0) leaders.Children.Add(Note("No activity attributed to processes in this sample."));
        return leaders;
    }

    private static TextBlock NoteLine(string text) => new()
    {
        Text = text, TextTrimming = TextTrimming.CharacterEllipsis, Margin = new Thickness(5, 3, 5, 3)
    };

    private void BuildPages()
    {
        var devices = BuildDevices();
        var activity = BuildActivity();
        void ShowApp(string name) { activity.find(name); GoTo(3); }
        var processes = BuildProcesses(ShowApp);
        _openProcesses = processes.find;
        var history = BuildRewind(ShowApp);
        var windows = BuildWindows();
        var calls = BuildCalls();
        var usage = BuildUsage();
        ReceivePathsAsync = inputs => _pulseInteraction
            ? throw new InvalidOperationException("Finish the current action before reviewing a usage file.")
            : usage.review(inputs);

        void Hardware(int section, string? id = null) { GoTo(2); devices.select(section, id); }
        var gauges = new[]
        {
            Gauge("CPU", 0, "cpu", () => Hardware(0)),
            Gauge("Memory", 1, "memory", () => Hardware(1)),
            Gauge("Disk activity", 2, "disk", () => Hardware(2)),
            Gauge("GPU", 3, "gpu", () => Hardware(3))
        };
        var status = Note("Taking two readings to calculate activity…");
        var summary = Heading("Checking demand");
        var guidance = Note("");
        var transfer = Note("");
        var heat = PulsePanel();
        var top = PulsePanel();
        var traffic = PulsePanel();
        var power = ActionButton("Keep awake", () => { Hardware(5); return Task.CompletedTask; });
        power.Visibility = Visibility.Collapsed;
        var overviewBody = PulsePanel(
            Row(power, status, ActionButton("Float monitor", ShowFloating)),
            Across(gauges[0].card, gauges[1].card), Across(gauges[2].card, gauges[3].card),
            Card(PulsePanel(summary, guidance, Caption("Load indicators are not proof of a cause."))),
            TileButton("Inspect logical processors", Card(heat), () => Hardware(0)),
            Across(Card(PulsePanel(Heading("Highest CPU use"), top, ActionButton("All processes", () =>
            {
                processes.find("", null, null, null);
                return Task.CompletedTask;
            }))), Card(PulsePanel(Heading("Throughput"), transfer, traffic,
                ActionButton("Inspect network", () => { Hardware(4); return Task.CompletedTask; })))));
        var overview = new ScrollViewer { Content = overviewBody };
        bool sampling = false, toggling = false;
        CanClosePreviewAsync = async () =>
        {
            if (toggling || _pulseInteraction)
            {
                Notify("Finish the current action before closing.");
                return false;
            }
            if (await CloseDashboard()) return true;
            Render();
            return false;
        };
        var control = new Button { Content = "Pause monitoring" };
        PowerIndicator(null);
        _releaseRequest.Click += async (_, _) => await GuardAsync(ReleaseJob);
        _jobTimer.Tick += async (_, _) =>
        {
            if (_pulseTimer.IsEnabled || _pulseInteraction || _pulseClosed) return;
            await GuardAsync(async () => PowerIndicator((await CallAsync(new { op = "power_request" })).GetString()));
        };

        void Render()
        {
            if (_current.ValueKind != JsonValueKind.Object || _pulseClosed) return;
            var live = _current.GetProperty("sample");
            var hw = _current.GetProperty("hardware");
            string time = $"{(_pulseTimer.IsEnabled ? "Live" : "Paused")}   •   {Stamp(live.GetProperty("at"))}";
            _refreshFloating?.Invoke();
            if (_dashboardHidden != null) return;
            _refreshPanel?.Invoke();
            power.Visibility = _releaseRequest.Visibility;
            if (_activeView == overview)
            {
                var diagnosis = _current.GetProperty("diagnosis");
                status.Text = $"{time}   •   {_current.GetProperty("tasks").GetArrayLength()} processes   •   Up {SpanText(hw.GetProperty("uptime").GetDouble())}";
                if (_current.GetProperty("archive_error").GetString() is string error) status.Text += "\n" + error;
                if (power.Visibility == Visibility.Visible) status.Text += "\n" + _powerTarget.Text;
                foreach (var gauge in gauges) gauge.update(_current);
                summary.Text = diagnosis[0].ToString();
                guidance.Text = diagnosis[1].ToString();
                HeatStrip(heat, hw);
                top.Children.Clear();
                top.Children.Add(ProcessLeaders(_current, "cpu", 5));
                transfer.Text = $"Read   {Bytes(live.GetProperty("disk_read"), true)}   •   Write   {Bytes(live.GetProperty("disk_write"), true)}\nDownload   {Bytes(live.GetProperty("rx"), true)}   •   Upload   {Bytes(live.GetProperty("tx"), true)}";
                traffic.Children.Clear();
                var network = hw.GetProperty("traces").GetProperty("network");
                traffic.Children.Add(Trace("Combined adapters", network.EnumerateArray().Select(p => Reading(p[0]) + Reading(p[1])), "rate"));
            }
            if (_activeView == processes.content) processes.update(_current);
            if (_activeView == devices.content) devices.update(_current);
            if (_activeView == activity.content) activity.update(_hideOldUsage ?
                JsonSerializer.SerializeToElement(new { usage = Array.Empty<object>() }) : _current);
        }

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
                    control.Content = "Retry monitoring";
                    status.Text = "Monitoring stopped. Retry to collect a fresh reading.";
                    _refreshFloating?.Invoke();
                    throw;
                }
                if (_pulseClosed || !_pulseTimer.IsEnabled) return;
                if (!reading.GetProperty("ready").GetBoolean())
                {
                    status.Text = "Taking two readings to calculate activity…";
                    return;
                }
                _current = reading;
                _hideOldUsage = false;
                PowerIndicator(reading.GetProperty("awake").GetString());
                Render();
                if (_dashboardHidden != null) return;
                if (watch != null && ReferenceEquals(watch, _watch)) _paintInspector?.Invoke(reading.GetProperty("watch"));
                if (_activeView == calls.content) await calls.refresh();
                if (_activeView == devices.content) await devices.tick();
                if (_activeView == windows.content) await windows.tick();
                if (_activeView == usage.content) await usage.tick();
                if (_activeView == history.content) await history.tick(reading.GetProperty("sample").GetProperty("at").GetInt64());
            }
            finally { sampling = false; }
        }

        async Task Toggle()
        {
            if (_pulseTimer.IsEnabled)
            {
                _pulseTimer.Stop();
                control.Content = "Resume monitoring";
                Render();
                await CallAsync(new { op = "pause" });
            }
            else
            {
                _pulseTimer.Start();
                control.Content = "Pause monitoring";
                await Sample();
            }
        }

        control.Click += async (_, _) =>
        {
            toggling = true;
            control.IsEnabled = false;
            try { await GuardAsync(Toggle); }
            finally { toggling = false; control.IsEnabled = true; }
        };
        _pulseTimer.Tick += async (_, _) => await GuardAsync(Sample);
        Task ShowCurrent() { Render(); return Task.CompletedTask; }
        bool started = false;
        AddPulsePage("Overview", "\uE9D9", overview, async () =>
        {
            if (started) { Render(); return; }
            started = true;
            _pulseTimer.Start();
            await Sample();
        }, Hardware, control);
        AddPulsePage("Processes", "\uE8FD", processes.content, ShowCurrent, Hardware);
        AddPulsePage("Hardware", "\uE950", devices.content, ShowCurrent, Hardware);
        AddPulsePage("App history", "\uE9D2", activity.content, ShowCurrent, Hardware);
        AddPulsePage("History", "\uE81C", history.content, history.load, Hardware);
        AddPulsePage("Windows", "\uE7F8", windows.content, () => { windows.refresh(); return Task.CompletedTask; }, Hardware);
        AddPulsePage("Wi-Fi & calls", "\uE701", calls.content, calls.refresh, Hardware);
        AddPulsePage("AI usage", "\uE8F1", usage.content, usage.refresh, Hardware);
    }
}
