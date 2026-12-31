using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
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
    private TaskCompletionSource<bool>? _dashboardHidden;
    private readonly TextBlock _powerTarget = Note("");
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

    private async Task<bool> CloseDashboard()
    {
        if (_floating is null) return true;
        if (_releaseRequest.Visibility == Visibility.Visible)
        {
            await CallAsync(new { op = "task", action = "off" });
            PowerIndicator(null);
        }
        if (_floating is null) return true;
        // Let the host finish its normal shutdown when the last window closes.
        var hidden = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        _dashboardHidden = hidden;
        try
        {
            _floating.Activate();
            AppWindow.Hide();
            return await hidden.Task;
        }
        finally { _dashboardHidden = null; }
    }

    private Task ShowFloating()
    {
        if (_floating is null)
        {
            var window = new Window { Title = "Pulse  •  Live monitor" };
            string[] resources = ["CPU", "Memory", "Disk", "GPU"];
            string[] keys = ["cpu", "memory", "disk", "gpu"];
            var levels = resources.Select(s => Meter(s, 0)).ToArray();
            var values = resources.Select(_ => NoteLine("N/A")).ToArray();
            var body = PulsePanel();
            body.Spacing = 3;
            for (int i = 0; i < levels.Length; i++)
            {
                var label = NoteLine(resources[i]);
                label.Width = 66;
                values[i].Width = 78;
                values[i].TextAlignment = TextAlignment.Right;
                body.Children.Add(Row(label, levels[i], values[i]));
            }
            var status = Caption("Waiting for a reading…");
            var traffic = NoteLine("");
            body.Children.Add(traffic);
            body.Children.Add(Row(status, new StackPanel(), ActionButton("Show dashboard", () =>
            {
                if (_dashboardHidden is { } hidden)
                {
                    AppWindow.Show();
                    hidden.TrySetResult(false);
                }
                if (AppWindow.Presenter is OverlappedPresenter view && view.State == OverlappedPresenterState.Minimized)
                    view.Restore();
                Activate();
                return Task.CompletedTask;
            })));
            body.Margin = new Thickness(12);
            window.Content = new ScrollViewer { Content = body };
            window.AppWindow.SetIcon(System.IO.Path.Combine(AppContext.BaseDirectory, "App.ico"));
            if (window.AppWindow.Presenter is OverlappedPresenter presenter) presenter.IsAlwaysOnTop = true;
            var scale = Root.XamlRoot.RasterizationScale;
            window.AppWindow.Resize(new SizeInt32((int)(395 * scale), (int)(265 * scale)));
            window.Closed += (_, _) =>
            {
                _refreshFloating = null;
                _floating = null;
                _dashboardHidden?.TrySetResult(true);
            };
            _refreshFloating = () =>
            {
                body.RequestedTheme = Root.RequestedTheme;
                if (_current.ValueKind != JsonValueKind.Object) return;
                var live = _current.GetProperty("sample");
                for (int i = 0; i < levels.Length; i++)
                {
                    var value = live.GetProperty(keys[i]);
                    values[i].Text = Unit(value, "%");
                    levels[i].Value = Math.Clamp(Reading(value) ?? 0, 0, 100);
                    levels[i].Visibility = ShowIf(Reading(value).HasValue);
                }
                traffic.Text = $"↓ {Bytes(live.GetProperty("rx"), true)}    •    ↑ {Bytes(live.GetProperty("tx"), true)}";
                status.Text = $"{(_pulseTimer.IsEnabled ? "Live" : "Paused")}   •   {Stamp(live.GetProperty("at"))}";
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

    private Task InspectFile(JsonElement row) => PulseAction(async () =>
    {
        var current = LiveTask(row);
        bool running = current.ValueKind == JsonValueKind.Object;
        var task = running ? current : row;
        var name = task.GetProperty("name").ToString();
        var pid = task.GetProperty("pid").GetUInt32();
        var started = task.GetProperty("started").GetUInt64();
        var path = task.GetProperty("path").ToString();
        var status = Note("Exited or changed   •   Last selected reading");
        var body = PulsePanel(status, Note(path.Length > 0 ? path : "File location unavailable"),
            Note(task.GetProperty("hint").ToString()), Caption("Name-based hint, not a verified publisher identity."));
        var prompt = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = $"{name}   •   PID {pid}",
            CloseButtonText = "Close", Content = new ScrollViewer { Content = body, MaxHeight = 460 }
        };
        string? action = null;
        JsonElement relative = default;
        Button JobButton(string label, string key)
        {
            var button = new Button { Content = label };
            button.Click += (_, _) => { action = key; prompt.Hide(); };
            if (task.GetProperty(key + "_reason").GetString() is string reason)
            {
                button.IsEnabled = false;
                ToolTipService.SetToolTip(button, reason);
                AutomationProperties.SetHelpText(button, reason);
            }
            return button;
        }
        var copy = ActionButton("Copy PID", () => CopyValue(pid.ToString()));
        var folder = new Button { Content = "Open folder", IsEnabled = running };
        if (path.Length > 0)
        {
            folder.Click += (_, _) => { action = "location"; prompt.Hide(); };
            body.Children.Add(Across(copy, ActionButton("Copy path", () => CopyValue(path)), folder));
        }
        else body.Children.Add(copy);
        var links = PulsePanel();
        var charts = PulsePanel();
        var awake = JobButton("Keep awake until exit…", "awake");
        var end = JobButton("End task…", "end");
        var metrics = Note("");
        string Describe(JsonElement t) => string.Join("\n", TaskMetrics.Where(m => m.key is not ("name" or "pid" or "count"))
            .Select(m => $"{m.label}    {Metric(t, m.key)}"));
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
            status.Text = $"{live.GetProperty("state")}   •   Started {Metric(live, "started")}\n" +
                $"{(_pulseTimer.IsEnabled ? "Last reading" : "Paused")}   •   {Stamp(_current.GetProperty("sample").GetProperty("at"))}";
            metrics.Text = Describe(live);
            var trend = watch.GetProperty("trend");
            charts.Children.Clear();
            charts.Children.Add(Across(Trace("CPU", Series(trend, 0)), Trace("Memory", Series(trend, 1), "bytes")));
            charts.Children.Add(Across(Trace("I/O", Series(trend, 2), "rate"), Trace("GPU", Series(trend, 3))));
            links.Children.Clear();
            var family = watch.GetProperty("links");
            void Link(JsonElement item, string relation)
            {
                var label = $"{relation}   •   {item.GetProperty("name")}   •   PID {item.GetProperty("pid")}";
                links.Children.Add(TileButton(label, NoteLine(label), () => { relative = item; prompt.Hide(); }));
            }
            if (family.GetProperty("parent").ValueKind == JsonValueKind.Object) Link(family.GetProperty("parent"), "Parent");
            foreach (var child in family.GetProperty("children").EnumerateArray()) Link(child, "Child");
            if (links.Children.Count > 0) links.Children.Insert(0, Heading("Related processes"));
        }
        JsonElement initial = default;
        if (running)
        {
            var result = await ProcessCommand(task, "properties");
            var text = new[] { "description", "company", "version" }.Select(k => result.GetProperty(k).ToString()).Where(v => v.Length != 0).ToArray();
            body.Children.Add(Note(text.Length == 0 ? "No local version information was available." : string.Join("\n", text)));
            body.Children.Add(Across(awake, end));
            body.Children.Add(Heading("Recent activity"));
            body.Children.Add(charts);
            initial = result.GetProperty("watch");
        }
        body.Children.Add(Heading("Process details"));
        var session = task.GetProperty("session");
        var user = ProviderRows("users").FirstOrDefault(s => session.ValueKind == JsonValueKind.Number && Reading(s.GetProperty("session")) == Reading(session));
        if (user.ValueKind == JsonValueKind.Object) body.Children.Add(Note($"Session at last read   •   {user.GetProperty("name")}"));
        var services = ProviderRows("services").Where(s => Reading(s.GetProperty("pid")) == pid &&
            s.GetProperty("started").ValueKind == JsonValueKind.Number && s.GetProperty("started").GetUInt64() == started && started > 0)
            .Select(s => s.GetProperty("name").ToString()).ToArray();
        if (services.Length > 0) body.Children.Add(Note($"Hosted services at last read\n{string.Join("\n", services)}"));
        metrics.Text = Describe(task);
        body.Children.Add(metrics);
        body.Children.Add(Note("I/O includes non-disk traffic. Averages cover up to 60 observations of this process."));
        body.Children.Add(links);
        try
        {
            if (running)
            {
                _watch = new { name, pid, started };
                _paintInspector = Update;
                Update(initial);
            }
            await prompt.ShowAsync();
        }
        finally { _watch = null; _paintInspector = null; }
        if (relative.ValueKind == JsonValueKind.Object) FocusProcess(relative);
        else if (action == "location") await OpenLocation(task);
        else if (action != null) await RunJob(task, action);
    });
}
