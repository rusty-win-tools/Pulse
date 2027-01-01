using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using System.Text.Json;
using Windows.ApplicationModel.DataTransfer;
using Windows.Graphics;
using Windows.Storage;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private bool _pulseInteraction;
    private Window? _floating;
    private Action? _refreshFloating;
    private bool _dashboardHidden;
    private NotificationIcon? _tray;
    private readonly TextBlock _powerTarget = Note("");
    private Grid? _powerTools;
    private readonly Button _releaseRequest = new() { Content = "Turn off", Visibility = Visibility.Collapsed };
    private Action<string?>? _updatePowerPanel;
    private object? _watch;
    private Action<JsonElement>? _paintInspector;

    private async Task PulseAction(Func<Task> action)
    {
        if (_pulseInteraction || _pulseClosed) return;
        _pulseInteraction = true;
        try { await action(); }
        finally { _pulseInteraction = false; }
    }

    private void UpdateBackgroundSetting()
    {
        _keepRunning.IsChecked = hostAppearance.KeepRunning;
        if (!hostAppearance.KeepRunning)
        {
            _tray?.Dispose();
            _tray = null;
            return;
        }
        _tray ??= new NotificationIcon(Hwnd, command => DispatcherQueue.TryEnqueue(async () =>
        {
            if (hostClosing || _pulseClosed) return;
            if (command == NotificationIcon.Command.Exit)
            {
                await RequestCloseAsync(exit: true);
                return;
            }
            ShowDashboard();
            if (command == NotificationIcon.Command.Unavailable)
                Notify("The system tray is unavailable. Pulse reopened so you can still reach it.", InfoBarSeverity.Warning);
        }));
        if (!_tray.Install())
            Notify("The system tray is unavailable. Pulse will exit when its last window closes.", InfoBarSeverity.Warning);
    }

    private async Task<bool> CloseDashboard(bool exit)
    {
        if (exit) return true;
        if (_dashboardHidden) return false;
        if (_releaseRequest.Visibility == Visibility.Visible)
        {
            await CallAsync(new { op = "task", action = "off" });
            PowerIndicator(null);
        }
        if (_tray?.Install() != true && _floating is null) return true;
        _floating?.Activate();
        AppWindow.Hide();
        _dashboardHidden = true;
        return false;
    }

    internal void ShowDashboard()
    {
        if (hostClosing || _pulseClosed) return;
        if (_dashboardHidden)
        {
            AppWindow.Show();
            _dashboardHidden = false;
            _redrawDashboard?.Invoke();
        }
        if (AppWindow.Presenter is OverlappedPresenter view && view.State == OverlappedPresenterState.Minimized)
            view.Restore();
        Activate();
        NotificationIcon.SetForegroundWindow(Hwnd);
    }

    private static (Grid body, Action<JsonElement> update) MonitorReadings()
    {
        var body = new Grid { Padding = new Thickness(14, 4, 14, 4), ColumnSpacing = 12 };
        body.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        body.ColumnDefinitions.Add(new ColumnDefinition());
        body.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto, MinWidth = 94 });
        CompactTrace Add(string title, string glyph, Brush color, string unit = "%")
        {
            int row = body.RowDefinitions.Count;
            body.RowDefinitions.Add(new RowDefinition { MinHeight = 27 });
            var trace = new CompactTrace(title, color, 23, unit);
            var name = Actions(new FontIcon { Glyph = glyph, FontSize = 15, Width = 17, Foreground = color }, trace.Name);
            name.VerticalAlignment = VerticalAlignment.Center;
            trace.Value.TextAlignment = TextAlignment.Right;
            Grid.SetRow(name, row);
            Grid.SetRow(trace.Chart, row);
            Grid.SetRow(trace.Value, row);
            Grid.SetColumn(trace.Chart, 1);
            Grid.SetColumn(trace.Value, 2);
            body.Children.Add(name);
            body.Children.Add(trace.Chart);
            body.Children.Add(trace.Value);
            return trace;
        }
        var cpu = Add("CPU", "\uE950", Ink.Cpu);
        var memory = Add("Memory", "\uE964", Ink.Memory);
        var gpu = Add("GPU", "\uE7F4", Ink.Gpu);
        var disk = Add("Disk", "\uEDA2", Ink.Disk);
        var divider = new Border { Height = 1, Background = Ink.Grid, Margin = new Thickness(0, 4, 0, 4) };
        Grid.SetRow(divider, body.RowDefinitions.Count);
        Grid.SetColumnSpan(divider, 3);
        body.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        body.Children.Add(divider);
        var download = Add("Download", "\uE74B", Ink.Network, "rate");
        var upload = Add("Upload", "\uE74A", Ink.Gpu, "rate");

        void Update(JsonElement data)
        {
            var trend = data.GetProperty("trend");
            cpu.Update(Series(trend, 0), 100);
            memory.Update(Series(trend, 1), 100);
            gpu.Update(Series(trend, 3), 100);
            disk.Update(Series(trend, 2), 100);
            var hardware = data.GetProperty("hardware");
            var down = Series(hardware, "network", 0);
            var up = Series(hardware, "network", 1);
            double peak = down.Concat(up).Max() ?? 0;
            download.Update(down, peak);
            upload.Update(up, peak);
        }
        return (body, Update);
    }

    private Task ShowFloating()
    {
        if (_floating is null)
        {
            var window = new Window { Title = "Pulse  •  Live monitor", ExtendsContentIntoTitleBar = true };
            var logo = new Image { Width = 22, Height = 22, Source = new BitmapImage(new Uri("ms-appx:///Logo.png")) };
            var status = Caption(_monitorState);
            var dot = Dot(LiveDot.Fill);
            var badge = Inset(Actions(dot, status));
            badge.Padding = new Thickness(8, 2, 8, 2);
            badge.CornerRadius = new CornerRadius(10);
            var title = Actions(logo, Heading("Pulse"), badge);
            var drag = new Grid
            {
                MinHeight = 38, Padding = new Thickness(14, 0, 138, 0),
                Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent), Children = { title }
            };
            var readings = MonitorReadings();
            var scroll = new ScrollViewer
            {
                Content = readings.body, VerticalContentAlignment = VerticalAlignment.Stretch,
                BorderBrush = Ink.Grid, BorderThickness = new Thickness(0, 1, 0, 1)
            };
            var updated = Caption("Waiting for a reading…");
            updated.VerticalAlignment = VerticalAlignment.Center;
            Microsoft.UI.Xaml.Documents.Typography.SetNumeralAlignment(updated, FontNumeralAlignment.Tabular);
            var footer = Between(updated, PageLink("Show dashboard", ShowDashboard));
            footer.Padding = new Thickness(14, 3, 6, 3);
            var body = new Grid();
            body.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            body.RowDefinitions.Add(new RowDefinition());
            body.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            Grid.SetRow(scroll, 1);
            Grid.SetRow(footer, 2);
            body.Children.Add(drag);
            body.Children.Add(scroll);
            body.Children.Add(footer);
            var surface = Card(body);
            surface.CornerRadius = new CornerRadius(0);
            surface.BorderThickness = surface.Padding = new Thickness(0);
            surface.RequestedTheme = Root.ActualTheme;
            window.Content = surface;
            window.SetTitleBar(drag);
            ThemeTitleBar(window);
            window.AppWindow.SetIcon(System.IO.Path.Combine(AppContext.BaseDirectory, "App.ico"));
            var scale = Root.XamlRoot.RasterizationScale;
            if (window.AppWindow.Presenter is OverlappedPresenter presenter)
            {
                presenter.IsAlwaysOnTop = true;
                presenter.PreferredMinimumWidth = (int)(332 * scale);
                presenter.PreferredMinimumHeight = (int)(210 * scale);
            }
            window.AppWindow.ResizeClient(new SizeInt32((int)(364 * scale), (int)(270 * scale)));
            window.Closed += async (_, _) =>
            {
                _refreshFloating = null;
                _floating = null;
                if (_dashboardHidden && !hostClosing && _tray?.Available != true)
                {
                    await RequestCloseAsync(exit: true);
                    if (!hostClosing) ShowDashboard();
                }
            };
            _refreshFloating = () =>
            {
                surface.RequestedTheme = Root.ActualTheme;
                status.Text = _monitorState;
                dot.Fill = LiveDot.Fill;
                if (_current.ValueKind != JsonValueKind.Object) return;
                readings.update(_current);
                var at = _current.GetProperty("sample").GetProperty("at");
                updated.Text = $"Updated {DateTimeOffset.FromUnixTimeSeconds(at.GetInt64()).ToLocalTime():HH:mm:ss}";
                ToolTipService.SetToolTip(updated, Stamp(at));
            };
            _floating = window;
        }
        _refreshFloating?.Invoke();
        _floating.Activate();
        return Task.CompletedTask;
    }

    private void PowerIndicator(string? name)
    {
        _powerTarget.Text = name is null ? "Inspect a running job to keep the PC awake until it exits." :
            $"Keep awake: {name}. Stops on job exit or dashboard close.";
        _releaseRequest.Visibility = ShowIf(name is not null);
        if (_powerTools != null) _powerTools.Visibility = _releaseRequest.Visibility;
        _refreshJobIndicator?.Invoke();
        if (name == null || _pulseClosed) _jobTimer.Stop();
        else if (!_jobTimer.IsEnabled) _jobTimer.Start();
        _updatePowerPanel?.Invoke(name);
    }

    private Task ReleaseJob() => PulseAction(async () =>
    {
        await CallAsync(new { op = "task", action = "off" });
        PowerIndicator(null);
        Notify("Power request released. The job is not stopped.");
    });

    private static Task CopyValue(string value)
    {
        var data = new DataPackage();
        data.SetText(value);
        Clipboard.SetContent(data);
        return Task.CompletedTask;
    }

    private Task<JsonElement> ProcessCommand(JsonElement row, string action, bool confirmed = false) =>
        CallAsync(new
        {
            op = "task", action, name = row.GetProperty("name").ToString(), pid = row.GetProperty("pid").GetUInt32(),
            started = row.GetProperty("started").GetUInt64(), confirmed
        });

    private async Task OpenLocation(JsonElement row)
    {
        var result = await ProcessCommand(row, "location");
        string folder = result.GetString() ?? throw new InvalidOperationException("The image has no local folder.");
        if (!await Launcher.LaunchFolderAsync(await StorageFolder.GetFolderFromPathAsync(folder)))
            Notify("Windows could not open this local folder.", InfoBarSeverity.Warning);
    }

    private async Task RunJob(JsonElement task, string action)
    {
        var name = task.GetProperty("name").ToString();
        var pid = task.GetProperty("pid").GetUInt32();
        if (task.GetProperty(action + "_reason").GetString() is string reason) throw new InvalidOperationException(reason);
        if (LiveTask(task).ValueKind != JsonValueKind.Object) throw new InvalidOperationException("This process has exited or changed.");
        string label = action == "end" ? "End task" : "Keep awake until exit";
        string warning = action == "end" ?
            "The process will stop immediately. Unsaved changes will be lost. Its children may keep running." :
            "Ask Windows to prevent idle sleep until this process exits, you turn it off, or Pulse closes. The display can turn off. This does not change your power plan or follow child processes.";
        if (!await ConfirmAsync($"{label}?", $"{name}   •   PID {pid}   •   Started {Metric(task, "started")}\n{task.GetProperty("path")}\n\n{warning}", label)) return;
        var result = await ProcessCommand(task, action, true);
        if (action == "awake") PowerIndicator(result.GetString());
        Notify(action == "end" ? $"End requested for {name} ({pid})." : $"Keeping awake for {name} ({pid}).", InfoBarSeverity.Success);
    }

    private async Task InspectFile(ProcessTable table, JsonElement row)
    {
        if (_pulseClosed || hostClosing || hostDialog) return;
        _watch = null;
        _paintInspector = null;
        var current = LiveTask(row);
        bool running = current.ValueKind == JsonValueKind.Object;
        var task = running ? current : row;
        var name = task.GetProperty("name").ToString();
        var pid = task.GetProperty("pid").GetUInt32();
        var started = task.GetProperty("started").GetUInt64();
        var path = task.GetProperty("path").ToString();
        var status = Hint(running ? task.GetProperty("state").ToString() : "Exited or changed   •   Last selected reading");
        var copy = IconButton("\uE8C8", "Copy PID");
        copy.Click += async (_, _) => await GuardAsync(() => CopyValue(pid.ToString()));
        var body = PulsePanel(Row(Figure($"PID {pid}", 14), status, copy));
        Button JobButton(string label, string key)
        {
            var button = ActionButton(label, () => PulseAction(() => RunJob(task, key)));
            if (task.GetProperty(key + "_reason").GetString() is string reason)
            {
                button.IsEnabled = false;
                ToolTipService.SetToolTip(button, reason);
                AutomationProperties.SetHelpText(button, reason);
            }
            return button;
        }
        var folder = ActionButton("Open folder", () => PulseAction(() => OpenLocation(task)));
        folder.IsEnabled = running;
        var links = PulsePanel();
        var charts = new Border();
        var version = PulsePanel();
        var awake = JobButton("Keep awake until exit…", "awake");
        var end = JobButton("End task…", "end");
        if (running) body.Children.Add(Actions(awake, end));
        var metrics = new Dictionary<string, TextBlock>();
        Border Group(string title, Microsoft.UI.Xaml.Media.Brush tint, params string[] keys)
        {
            var group = PulsePanel(Line(Dot(tint), Heading(title)));
            group.Spacing = 6;
            foreach (var key in keys)
            {
                var value = Figure(Metric(task, key), 13);
                metrics.Add(key, value);
                group.Children.Add(Fact(TaskMetrics.First(m => m.key == key).label, value));
            }
            return Inset(group);
        }
        body.Children.Add(charts);
        body.Children.Add(Group("Process", Ink.Cpu, "started", "session", "parent", "priority", "threads", "handles"));
        body.Children.Add(Heading("File"));
        body.Children.Add(Note(path.Length > 0 ? path : "File location unavailable"));
        if (path.Length > 0)
            body.Children.Add(Actions(ActionButton("Copy path", () => CopyValue(path)), folder));
        body.Children.Add(version);
        body.Children.Add(Note(task.GetProperty("hint").ToString()));
        body.Children.Add(Hint("Name-based hint, not a verified publisher identity."));
        var session = task.GetProperty("session");
        var user = ProviderRows("users").FirstOrDefault(s => session.ValueKind == JsonValueKind.Number && Reading(s.GetProperty("session")) == Reading(session));
        if (user.ValueKind == JsonValueKind.Object) body.Children.Add(Fact("Session at last read", user.GetProperty("name").ToString()));
        var services = ProviderRows("services").Where(s => Reading(s.GetProperty("pid")) == pid &&
            s.GetProperty("started").ValueKind == JsonValueKind.Number && s.GetProperty("started").GetUInt64() == started && started > 0)
            .Select(s => s.GetProperty("name").ToString()).ToArray();
        if (services.Length > 0) body.Children.Add(Fact("Hosted services at last read", string.Join("\n", services)));
        body.Children.Add(Group("Processor", Ink.Cpu, "cpu", "avg_cpu", "kernel", "cpu_ms"));
        body.Children.Add(Group("Memory", Ink.Memory, "ram", "private", "peak", "commit", "faults"));
        body.Children.Add(Group("I/O", Ink.Disk, "io", "read_rate", "write_rate", "read", "written"));
        body.Children.Add(Group("Graphics", Ink.Gpu, "gpu", "avg_gpu", "engine", "dedicated", "shared", "gpu_commit"));
        body.Children.Add(Hint("I/O includes non-disk traffic. Averages cover up to 60 observations of this process."));
        body.Children.Add(links);
        ShowDetails(table, name, body);
        if (!running) return;
        string? relatives = null;
        void Update(JsonElement watch)
        {
            var live = LiveTask(row);
            if (watch.ValueKind != JsonValueKind.Object || live.ValueKind != JsonValueKind.Object)
            {
                status.Text = "Exited or changed   •   Last selected reading";
                awake.IsEnabled = end.IsEnabled = folder.IsEnabled = false;
                _watch = null;
                return;
            }
            status.Text = $"{live.GetProperty("state")}   •   {Stamp(_current.GetProperty("sample").GetProperty("at"))}";
            foreach (var (key, field) in metrics) field.Text = Metric(live, key);
            var trend = watch.GetProperty("trend");
            charts.Child = PulsePanel(
                Across(Trace("CPU", Series(trend, 0), height: 42), Trace("Memory", Series(trend, 1), "bytes", height: 42, color: Ink.Memory)),
                Across(Trace("I/O", Series(trend, 2), "rate", height: 42, color: Ink.Disk), Trace("GPU", Series(trend, 3), height: 42, color: Ink.Gpu)));
            var family = watch.GetProperty("links");
            if (relatives == family.GetRawText()) return;
            relatives = family.GetRawText();
            links.Children.Clear();
            void Link(JsonElement item, string relation)
            {
                var label = $"{relation}   •   {item.GetProperty("name")}   •   PID {item.GetProperty("pid")}";
                links.Children.Add(TileButton(label, NoteLine(label), () => FocusProcess(item)));
            }
            if (family.GetProperty("parent").ValueKind == JsonValueKind.Object) Link(family.GetProperty("parent"), "Parent");
            foreach (var child in family.GetProperty("children").EnumerateArray()) Link(child, "Child");
            if (links.Children.Count > 0) links.Children.Insert(0, Heading("Related processes"));
        }
        var request = new { name, pid, started };
        _watch = request;
        _paintInspector = Update;
        try
        {
            var result = await ProcessCommand(task, "properties");
            if (!ReferenceEquals(request, _watch) || _pulseClosed) return;
            var text = new[] { "description", "company", "version" }.Select(k => result.GetProperty(k).ToString()).Where(v => v.Length != 0).ToArray();
            version.Children.Add(Hint(text.Length == 0 ? "No local version information was available." : string.Join("\n", text)));
            Update(result.GetProperty("watch"));
        }
        catch (PreviewException error)
        {
            if (!ReferenceEquals(request, _watch)) return;
            Update(default);
            version.Children.Add(Hint(error.Message));
        }
    }
}
