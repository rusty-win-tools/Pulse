using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using System.Text.Json;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed class WindowsReading(int intervalSeconds)
    {
        internal TimeSpan Interval { get; } = TimeSpan.FromSeconds(intervalSeconds);
        internal DateTime ReadAt { get; set; }
        internal long NextRead { get; set; }
        internal JsonElement[] Rows { get; set; } = [];
        internal CancellationTokenSource? Pending { get; set; }
        internal bool Automatic { get; set; } = true;
        internal string? Issue { get; set; }
        internal Action? Changed { get; set; }
    }

    private readonly Dictionary<string, WindowsReading> _providers = new()
    {
        ["users"] = new(10), ["services"] = new(10), ["volumes"] = new(15),
        ["startup"] = new(600), ["inventory"] = new(600)
    };
    private ulong? _preferredAdapter;

    private JsonElement[] ProviderRows(string section) => _providers[section].Rows;

    private Task RefreshProviders()
    {
        // User totals and service host identities need a real process sample first.
        var due = _providers.Where(pair => pair.Value.Automatic && pair.Value.Pending == null &&
            Environment.TickCount64 >= pair.Value.NextRead &&
            (pair.Key is not ("users" or "services") || _current.ValueKind == JsonValueKind.Object));
        return Task.WhenAll(due.Select(pair => ReadProvider(pair.Key)));
    }

    private static Brush StateTint(string state) => state switch
    {
        "Enabled" or "Running" or "Active" => Ink.Cpu,
        "Disabled" or "Stopped" or "Disconnected" => Ink.Muted,
        "Event 101" or "Storage" or "Paused" => Ink.Disk,
        "Memory" or "Page file" => Ink.Memory,
        "Network" => Ink.Network,
        "Battery" => Ink.Power,
        _ => Ink.Gpu
    };

    private static FrameworkElement ProviderDetails(JsonElement record)
    {
        if (!record.TryGetProperty("fields", out var fields)) return Note(record.GetProperty("body").ToString());
        var panel = Facts(fields.EnumerateArray().Select(p => (p[0].ToString(), p[1].ToString())).ToArray());
        if (record.TryGetProperty("partitions", out var partitions) && partitions.GetArrayLength() > 0)
        {
            var parts = partitions.EnumerateArray().ToArray();
            panel.Children.Add(Heading("Partitions"));
            panel.Children.Add(AdaptiveTiles(parts.Select(p => Inset(FactGroup(p.GetProperty("name").ToString(), Ink.Disk,
                p.GetProperty("fields").EnumerateArray().Select(f => (f[0].ToString(), f[1].ToString())).ToArray()))).ToArray(), 250, 3));
        }
        return panel;
    }

    private async Task<JsonElement[]> QueryWindows(string section, CancellationToken token)
    {
        if (section == "volumes")
            return (await CallAsync(new { op = "volumes", requested = true })).EnumerateArray().ToArray();
        var result = await CallAsync(new { op = "windows", section, start = true });
        for (int i = 0; result.GetProperty("pending").GetBoolean(); i++)
        {
            if (i >= 120) throw new TimeoutException("The provider is taking too long. Retry to check its status.");
            await Task.Delay(500, token);
            result = await CallAsync(new { op = "windows", section });
        }
        return result.GetProperty("rows").EnumerateArray().ToArray();
    }

    private async Task ReadProvider(string section)
    {
        var provider = _providers[section];
        if (provider.Pending != null || _pulseClosed || hostClosing) return;
        using var waiting = new CancellationTokenSource();
        provider.Pending = waiting;
        provider.Issue = null;
        try
        {
            provider.Changed?.Invoke();
            var rows = await QueryWindows(section, waiting.Token);
            waiting.Token.ThrowIfCancellationRequested();
            if (rows.Length == 0 && provider.Rows.Length > 0 && section != "volumes")
                provider.Issue = "Windows returned no accessible entries. Showing the previous reading.";
            else
            {
                provider.Rows = rows;
                provider.ReadAt = DateTime.Now;
            }
        }
        catch (OperationCanceledException) when (waiting.IsCancellationRequested || hostClosing)
        {
            provider.Issue = "Stopped waiting. Refresh to retrieve the result.";
        }
        catch (Exception error) when (error is PreviewException or TimeoutException)
        {
            provider.Issue = error.Message;
        }
        finally
        {
            provider.Pending = null;
            provider.NextRead = Environment.TickCount64 + (long)provider.Interval.TotalMilliseconds;
            if (!hostClosing && !_pulseClosed) provider.Changed?.Invoke();
        }
    }

    private sealed record WindowsRecord(JsonElement Data, string Id, string State, RecordLine Line);

    private static (TableColumn[] columns, Func<JsonElement, string[]> cells, string search) WindowsColumns(string section)
    {
        static string Text(JsonElement row, string key) => row.GetProperty(key).ToString();
        static string Field(JsonElement row, string key) => row.TryGetProperty("fields", out _)
            ? PropertyValue(row, key) : "—";
        static string Summary(JsonElement row) => row.TryGetProperty("fields", out var fields)
            ? string.Join("   •   ", fields.EnumerateArray().Take(3).Select(f => $"{f[0]}: {f[1]}"))
            : Text(row, "body");
        return section switch
        {
            "services" => ([
                new("Display name", 3.2, CellKind.Name), new("Service name", 2.1),
                new("Status", 1.25, CellKind.Status), new("Host process", 2), new("PID", .8, CellKind.Number)
            ], r => [Text(r, "name"), Text(r, "service"), Text(r, "state"),
                r.GetProperty("pid").ValueKind == JsonValueKind.Number ? Field(r, "Host process") : "—",
                r.GetProperty("pid").ValueKind == JsonValueKind.Number ? Text(r, "pid") : "—"],
                "Find a service, host process or PID"),
            "inventory" => ([
                new("Category", 1.15, CellKind.Status), new("Item", 2, CellKind.Name), new("Value", 3.1)
            ], r => [Text(r, "state"), Text(r, "name"), Summary(r)], "Find hardware, a category or a value"),
            "startup" => ([
                new("Startup item", 2.2, CellKind.Name), new("Status", 1.15, CellKind.Status),
                new("Publisher", 2), new("Source", 1.6), new("Delay", 1.4)
            ], r => [Text(r, "name"), Text(r, "state"), Field(r, "Publisher"), Field(r, "Source"),
                r.TryGetProperty("delay", out var delay) ? delay.GetString() ?? "—" : Text(r, "body")],
                "Find a startup app, source or publisher"),
            "users" => ([
                new("User", 2.5, CellKind.Name), new("Status", 1.5, CellKind.Status),
                new("Session", 1, CellKind.Number), new("Processes", 1.2, CellKind.Number),
                new("CPU", 1, CellKind.Number), new("Working sets", 1.5, CellKind.Number), new("I/O", 1.4, CellKind.Number)
            ], r => [Text(r, "name"), Text(r, "state"), Text(r, "session"), Field(r, "Processes"),
                Field(r, "CPU"), Field(r, "Combined working sets"), Field(r, "I/O")], "Find a user or session"),
            _ => throw new ArgumentOutOfRangeException(nameof(section))
        };
    }

    private static double? ReadingNumber(string text)
    {
        var parts = text.Split(' ', 2);
        if (!double.TryParse(parts[0].TrimEnd('%'), System.Globalization.CultureInfo.InvariantCulture, out double value)) return null;
        return value * (parts.Length == 1 ? 1 : parts[1] switch
        {
            "KiB" or "KiB/s" => 1024d, "MiB" or "MiB/s" => 1048576d,
            "GiB" or "GiB/s" => 1073741824d, "TiB" or "TiB/s" => 1099511627776d, _ => 1d
        });
    }

    private (FrameworkElement content, Action refresh) BuildWindows(PageId page, string providerName)
    {
        var provider = _providers[providerName];
        var (columns, cells, placeholder) = WindowsColumns(providerName);
        var filter = new TextBox { PlaceholderText = placeholder };
        var status = Choices(providerName == "inventory" ? "Category" : "Status", "All");
        var table = new ProcessTable();
        table.UseRecords(columns);
        var list = table.Rows;
        var headers = table.Headers.ToArray();
        int sort = 0;
        bool descending = false;
        var detail = PulsePanel();
        var leaders = PulsePanel();
        var state = Hint("");
        var summary = new Border { Visibility = Visibility.Collapsed };
        var follow = new CheckBox { Content = "Auto-refresh", IsChecked = provider.Automatic };
        ToolTipService.SetToolTip(follow, "Refresh every ten seconds while monitoring, even when the dashboard is hidden.");
        var stop = new Button { Content = "Stop waiting", Visibility = Visibility.Collapsed };
        stop.Click += (_, _) => provider.Pending?.Cancel();
        WindowsRecord[] records = [], visible = [];
        var (name, glyph, description) = providerName switch
        {
            "users" => ("sessions", "\uE716", "Compare active sessions and see which processes use CPU and memory for each user."),
            "services" => ("services", "\uE713", "Find services by status or name and inspect their host processes. This view is read-only."),
            "startup" => ("startup apps", "\uE7E8", "Review startup registrations, publishers and recent Windows startup delays."),
            "inventory" => ("inventory", "\uE977", "Memory modules, graphics drivers, battery details, network adapters and physical disks."),
            _ => throw new ArgumentOutOfRangeException(nameof(providerName))
        };
        var settings = ActionButton("Startup apps settings", async () =>
        {
            if (!await ConfirmAsync("Open Windows Settings?", "Review startup apps in Windows. Pulse does not modify startup registrations.", "Open Settings")) return;
            if (!await Launcher.LaunchUriAsync(new Uri("ms-settings:startupapps")))
                Notify("Open Windows Settings > Apps > Startup.", InfoBarSeverity.Warning);
        });
        var progress = new ProgressRing { Width = 24, Height = 24 };
        var empty = EmptyState(glyph, $"Windows {name}", description, progress);
        var scan = new Button { Content = "Refresh" };
        BindAction(scan, () => ReadProvider(providerName));
        var search = SearchField(page, filter, $"Search {name}");
        var criteria = Between(search, InlineChoice(status, 160));
        criteria.ColumnDefinitions[0].MaxWidth = 520;
        var commands = Actions(settings, follow, scan, stop);
        var toolbar = Toolbar(ResponsivePair(criteria, commands, 710), ResponsivePair(summary, state, 830));
        var noMatches = Hint("No matching entries. Change the filter or search term.");
        noMatches.HorizontalAlignment = HorizontalAlignment.Center;
        noMatches.Visibility = Visibility.Collapsed;
        AutomationProperties.SetName(list, $"Windows {name}. Activate a row to view details.");
        bool updating = false;
        void SessionLeaders()
        {
            leaders.Children.Clear();
            int i = list.SelectedIndex;
            if (i < 0 || i >= visible.Length || providerName != "users" || _current.ValueKind != JsonValueKind.Object) return;
            var session = (uint?)Reading(visible[i].Data.GetProperty("session"));
            if (session == null) return;
            var tasks = _current.GetProperty("tasks").EnumerateArray()
                .Where(t => Reading(t.GetProperty("session")) == session).OrderByDescending(t => Reading(t.GetProperty("cpu"))).ToArray();
            if (tasks.Length == 0) return;
            var cpu = tasks.Sum(t => Reading(t.GetProperty("cpu")) ?? 0);
            var ram = tasks.Sum(t => Reading(t.GetProperty("ram")) ?? 0);
            leaders.Children.Add(Row(Heading("Monitored processes"), new Grid(), Hint(Stamp(_current.GetProperty("sample").GetProperty("at")))));
            leaders.Children.Add(Inset(Across(Stat("Processes", $"{tasks.Length:N0}"), Stat("CPU", $"{cpu:N1}%", Ink.Cpu),
                Stat("Working sets", Size(ram), Ink.Memory))));
            leaders.Children.Add(ProcessLeaders(_current, "cpu", 5, compact: true, session: session));
        }
        if (providerName == "users")
            _refreshSessionLeaders = () => { if (table.IsInspecting) SessionLeaders(); };
        string IdentityOf(JsonElement row) => providerName switch
        {
            "services" => row.GetProperty("service").ToString(),
            "users" => $"{row.GetProperty("name")}:{row.GetProperty("session")}",
            "startup" when row.TryGetProperty("source", out var source) => $"{row.GetProperty("name")}:{source}",
            _ => $"{row.GetProperty("state")}:{row.GetProperty("name")}"
        };

        void Summary(JsonElement[] results)
        {
            int Count(string state) => results.Count(r => r.GetProperty("state").ToString() == state);
            var firmware = results.FirstOrDefault(r => r.TryGetProperty("firmware_ms", out _));
            var post = firmware.ValueKind == JsonValueKind.Object ? $"{firmware.GetProperty("firmware_ms").GetDouble() / 1000:N2} s" : "N/A";
            static StackPanel CountLabel(string title, string value, Brush? color = null) =>
                Actions(Figure(value, 14, color), Hint(title));
            FrameworkElement[] entries = providerName switch
            {
                "startup" => [CountLabel("Enabled", $"{Count("Enabled"):N0}", Ink.Cpu), CountLabel("Disabled", $"{Count("Disabled"):N0}"),
                    CountLabel("Unknown", $"{Count("Unknown"):N0}", Ink.Muted), CountLabel("Delay events", $"{Count("Event 101"):N0}", Ink.Disk),
                    CountLabel("Firmware startup", post, Ink.Gpu)],
                "services" => [CountLabel("Running", $"{Count("Running"):N0}", Ink.Cpu),
                    CountLabel("Stopped", $"{Count("Stopped"):N0}", Ink.Muted), CountLabel("Paused", $"{Count("Paused"):N0}", Ink.Disk)],
                "users" => [CountLabel("Active", $"{Count("Active"):N0}", Ink.Cpu),
                    CountLabel("Disconnected", $"{Count("Disconnected"):N0}", Ink.Disk)],
                _ => [CountLabel("Categories", results.Select(r => r.GetProperty("state").ToString()).Distinct().Count().ToString(), Ink.Gpu),
                    CountLabel("Physical disks", $"{Count("Storage"):N0}", Ink.Disk), CountLabel("Network adapters", $"{Count("Network"):N0}", Ink.Network)]
            };
            var counts = Actions(entries);
            counts.Spacing = 20;
            summary.Child = counts;
            summary.Visibility = ShowIf(results.Length > 0);
        }
        void Show(bool reveal = false)
        {
            if (updating) return;
            string query = filter.Text.Trim(), section = providerName;
            string? selected = list.SelectedIndex >= 0 && list.SelectedIndex < visible.Length
                ? visible[list.SelectedIndex].Id : null;
            var selectedStatus = status.SelectedItem as string;
            var matches = records.Where(r => selectedStatus switch
                {
                    "All" or null => true,
                    "Registrations" => r.Data.TryGetProperty("image", out _),
                    _ => r.State == selectedStatus
                })
                .Where(r => query.Length == 0 || r.Line.Cells.Any(c => c.Contains(query, StringComparison.OrdinalIgnoreCase)) ||
                    r.Data.GetProperty("body").ToString().Contains(query, StringComparison.OrdinalIgnoreCase));
            string Value(WindowsRecord record) => record.Line.Cells[sort];
            if (columns[sort].Kind == CellKind.Number)
            {
                visible = matches.OrderBy(r => (descending ? -1 : 1) * ReadingNumber(Value(r)) ?? double.MaxValue).ToArray();
            }
            else
            {
                var available = matches.OrderBy(r => Value(r) is "—" or "N/A" or "Unavailable");
                visible = (descending ? available.ThenByDescending(Value, StringComparer.OrdinalIgnoreCase)
                    : available.ThenBy(Value, StringComparer.OrdinalIgnoreCase)).ToArray();
            }
            for (int i = 0; i < headers.Length; i++)
            {
                headers[i].Content = columns[i].Title + (sort == i ? descending ? " ↓" : " ↑" : "");
                headers[i].Foreground = sort == i ? Ink.Cpu : Ink.Muted;
                ToolTipService.SetToolTip(headers[i], $"Sort by {columns[i].Title}");
            }
            int index = Array.FindIndex(visible, r => r.Id == selected);
            table.UpdateRows(visible.Length, i => visible[i].Line, index);
            if (index < 0) table.CloseDetails(restoreFocus: false);
            else if (table.IsInspecting) Inspect();
            if (reveal && visible.Length > 0) list.ScrollIntoView(list.Items[Math.Max(index, 0)]);
            settings.Visibility = ShowIf(section == "startup");
            follow.Visibility = ShowIf(section is "users" or "services");
            bool loaded = provider.ReadAt != DateTime.MinValue;
            bool waiting = provider.Pending != null;
            progress.IsActive = !loaded && waiting;
            progress.Visibility = ShowIf(progress.IsActive);
            stop.Visibility = ShowIf(waiting && section is "inventory" or "startup");
            scan.Content = provider.Issue == null ? "Refresh" : "Retry";
            scan.Visibility = ShowIf(stop.Visibility != Visibility.Visible);
            scan.IsEnabled = !waiting;
            empty.Visibility = ShowIf(!loaded);
            criteria.Visibility = table.Visibility = ShowIf(loaded);
            noMatches.Visibility = ShowIf(loaded && visible.Length == 0 && records.Length != 0);
            state.Text = provider.Issue ?? (waiting ? $"Reading {name}…" :
                !loaded ? (_pulseTimer.IsRunning ? "Waiting for a process sample…" : "Monitoring paused") :
                records.Length == 0 ? "No accessible entries. A restricted provider may not return data." :
                $"{visible.Length} of {records.Length} entries   •   Updated {provider.ReadAt:T}");
        }
        void Inspect()
        {
            int i = list.SelectedIndex;
            if (i < 0 || i >= visible.Length) return;
            detail.Children.Clear();
            var row = visible[i].Data;
            string mode = row.GetProperty("state").ToString();
            var tag = Hint(mode);
            tag.Foreground = StateTint(mode);
            detail.Children.Add(Line(Dot(tag.Foreground), tag));
            detail.Children.Add(Inset(ProviderDetails(row)));
            if (providerName == "inventory")
                detail.Children.Add(ActionButton("Copy value", () => CopyValue(row.GetProperty("body").ToString())));
            if (providerName == "services")
                detail.Children.Add(ActionButton("Copy service name", () => CopyValue(row.GetProperty("service").ToString())));
            if (providerName == "startup" && row.TryGetProperty("image", out _))
                detail.Children.Add(Hint("Delay events are matched by image name, not verified identity."));
            uint? pid = (uint?)Reading(row.GetProperty("pid")), session = (uint?)Reading(row.GetProperty("session"));
            ulong? started = row.TryGetProperty("started", out var value) && value.ValueKind == JsonValueKind.Number
                ? value.GetUInt64() : null;
            if (pid is not null || session is not null)
            {
                if (pid.HasValue && started is null or 0)
                    detail.Children.Add(Hint("The host could not be verified in the last sample. Refresh to check again."));
                else detail.Children.Add(ActionButton(pid.HasValue ? "Inspect host process" : "Show processes", () =>
                {
                    _openProcesses?.Invoke(pid.HasValue ? PropertyValue(row, "Host process") : "", pid, session, started);
                    return Task.CompletedTask;
                }));
            }
            if (session.HasValue)
            {
                detail.Children.Add(leaders);
                SessionLeaders();
            }
            if (row.TryGetProperty("image", out var image) && image.ToString().EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
            {
                detail.Children.Add(ActionButton("Find matching processes", () =>
                {
                    _openProcesses?.Invoke(image.ToString(), null, null, null);
                    return Task.CompletedTask;
                }));
                detail.Children.Add(ActionButton("Find delay events", () =>
                {
                    status.SelectedItem = "Event 101";
                    filter.Text = image.ToString();
                    return Task.CompletedTask;
                }));
            }
            ShowDetails(table, row.GetProperty("name").ToString(), detail);
        }
        table.InspectOnActivation(Inspect);
        for (int i = 0; i < headers.Length; i++)
        {
            int index = i;
            headers[i].Click += (_, _) =>
            {
                descending = sort == index ? !descending : columns[index].Kind == CellKind.Number;
                sort = index;
                Show(reveal: true);
            };
        }
        void Refresh()
        {
            updating = true;
            try
            {
                string? previous = status.SelectedItem as string;
                var rows = ProviderRows(providerName);
                Summary(rows);
                records = rows.Select(row =>
                {
                    string state = row.GetProperty("state").ToString();
                    var values = cells(row);
                    var description = string.Join("   •   ", values.Select((value, i) => $"{columns[i].Title}: {value}"));
                    return new WindowsRecord(row, IdentityOf(row), state, new RecordLine(values, StateTint(state), description));
                }).ToArray();
                var modes = rows.Select(row => row.GetProperty("state").ToString()).Distinct().Order().ToList();
                if (providerName == "startup")
                {
                    modes.Insert(0, "Registrations");
                    if (!modes.Contains("Event 101")) modes.Add("Event 101");
                }
                modes.Insert(0, "All");
                status.ItemsSource = modes;
                status.SelectedIndex = previous == null ? 0 : Math.Max(0, modes.IndexOf(previous));
            }
            finally { updating = false; }
            Show();
        }
        follow.Click += async (_, _) =>
        {
            provider.Automatic = follow.IsChecked == true;
            if (provider.Automatic && _pulseTimer.IsRunning) await GuardAsync(() => ReadProvider(providerName));
        };
        status.SelectionChanged += (_, _) => Show(reveal: true);
        filter.TextChanged += (_, _) => Show(reveal: true);
        void Clear()
        {
            status.SelectedIndex = 0;
            filter.Text = "";
        }
        BindSearch(list, filter, Clear);
        filter.KeyDown += (_, args) => { if (args.Key == VirtualKey.Escape) Clear(); };
        provider.Changed = () =>
        {
            if (_dashboardHidden) return;
            if (activePage?.Id == page)
            {
                if (provider.Pending != null) Show();
                else Refresh();
            }
            else if (providerName == "inventory" && (IsDevice || activePage?.Id == PageId.Cpu)) _redrawDashboard?.Invoke();
        };
        return (WithTools(toolbar, new Grid { Children = { new ScrollViewer { Content = empty,
            VerticalContentAlignment = VerticalAlignment.Center }, table, noMatches } }), Refresh);
    }

    private (FrameworkElement content, Func<Task> refresh) BuildCalls()
    {
        var interval = Choices("Sample window", "2 minutes", "15 minutes");
        var adapter = Choices("Wi-Fi adapter");
        var fields = Across(Field(adapter), Field(interval));
        fields.ColumnDefinitions[0].MaxWidth = 270;
        fields.ColumnDefinitions[1].Width = new GridLength(158);
        var connection = Hint("");
        var link = Actions(new FontIcon { Glyph = "\uE701", Foreground = Ink.Network, FontSize = 16 }, connection);
        link.VerticalAlignment = VerticalAlignment.Bottom;
        link.MinHeight = 32;
        var controls = Toolbar(ResponsivePair(fields, link, 840));
        var display = PulsePanel();
        display.Spacing = 12;
        display.Padding = new Thickness(0, 0, 6, 4);
        var scroll = new ScrollViewer { Content = display };
        JsonElement[] links = [];
        bool loading = false;
        ulong? selected = null;
        void Show()
        {
            if (loading) return;
            display.Children.Clear();
            int i = adapter.SelectedIndex;
            link.Visibility = ShowIf(i >= 0 && i < links.Length);
            if (i < 0 || i >= links.Length)
            {
                display.Children.Add(EmptyState("\uE701", "No wireless readings", selected.HasValue
                    ? "The selected adapter is no longer available. Choose another Wi-Fi adapter."
                    : "Connect to Wi-Fi and resume monitoring to compare signal drops with CPU and memory use."));
                return;
            }
            var points = links[i].GetProperty("points").EnumerateArray().ToArray();
            connection.Text = links[i].GetProperty("description").ToString();
            if (!points.Any(p => Reading(p.GetProperty("signal")).HasValue))
            {
                display.Children.Add(EmptyState("\uE701", "No signal samples in this window",
                    "Signal readings need Windows 11 24H2 and a compatible driver. Pulse does not scan for networks or send test traffic."));
                return;
            }
            var events = points.Where(p => Reading(p.GetProperty("before")).HasValue).ToArray();
            var pressure = points.Select(p => Reading(p.GetProperty("before")).HasValue &&
                p.GetProperty("pressure").ValueKind == JsonValueKind.String).ToArray();
            var timeline = PulsePanel(Between(Heading("Signal and system load"), Hint("0–100%   •   About 2 seconds per sample")));
            double height = Math.Clamp((scroll.ActualHeight - 256) / 3, 78, 245);
            foreach (var (key, title, tint) in new[] { ("signal", "Wi-Fi signal", Ink.Network), ("cpu", "CPU", Ink.Cpu), ("memory", "Memory", Ink.Memory) })
                timeline.Children.Add(TimelineTrack(title, points.Select(p => Reading(p.GetProperty(key))).ToArray(), tint, pressure, height));
            var axis = Between(Hint(points.Length > 1 ? Stamp(points[0].GetProperty("at")) : ""), Hint(Stamp(points[^1].GetProperty("at"))));
            axis.Margin = new Thickness(194, 0, 0, 0);
            timeline.Children.Add(axis);
            display.Children.Add(Card(timeline));
            var recent = PulsePanel(Between(Heading("Signal drops"), Hint($"{events.Length} total   •   {pressure.Count(p => p)} with high load")));
            if (events.Length == 0)
                recent.Children.Add(Actions(new FontIcon { Glyph = "\uE73E", FontSize = 14, Foreground = Ink.Cpu },
                    Hint("No signal drops in the available readings.")));
            else
                recent.Children.Add(ReadingTable(events.Reverse().Take(8).ToArray(), [
                    new("Time", 1.6, p => Stamp(p.GetProperty("at"))),
                    new("Before", 1, p => Unit(p.GetProperty("before"), "%")),
                    new("After", 1.4, p => p.GetProperty("disconnected").GetBoolean() ? "Disconnected" : Unit(p.GetProperty("signal"), "%"), Ink.Network),
                    new("CPU", .9, p => Unit(p.GetProperty("cpu"), "%"), Ink.Cpu),
                    new("Memory", 1, p => Unit(p.GetProperty("memory"), "%"), Ink.Memory),
                    new("High load", 1.5, p => p.GetProperty("pressure").GetString() ?? "—")
                ], wrap: true));
            recent.Children.Add(Hint("Drops are disconnections or losses of 15 percentage points or more. Markers show simultaneous high CPU (≥85%) or memory (≥90%), not the cause."));
            display.Children.Add(Card(recent));
            display.Children.Add(Hint("Gaps over 5 seconds break comparisons. No calls are inspected or test traffic sent. Readings stay in memory."));
        }
        async Task Refresh()
        {
            if (loading) return;
            loading = true;
            try
            {
                selected = _preferredAdapter ?? selected;
                _preferredAdapter = null;
                var report = await CallAsync(new { op = "calls", minutes = interval.SelectedIndex == 0 ? 2 : 15 });
                links = report.EnumerateArray().ToArray();
                var names = links.Select(a => a.GetProperty("name").ToString()).ToArray();
                if (adapter.ItemsSource is not string[] prior || !prior.SequenceEqual(names)) adapter.ItemsSource = names;
                int chosen = selected.HasValue
                    ? Array.FindIndex(links, l => l.GetProperty("id").GetUInt64() == selected)
                    : Math.Max(0, Array.FindIndex(links, l => l.GetProperty("points").GetArrayLength() > 0));
                adapter.SelectedIndex = names.Length == 0 ? -1 : chosen;
                if (adapter.SelectedIndex >= 0) selected = links[adapter.SelectedIndex].GetProperty("id").GetUInt64();
            }
            finally { loading = false; }
            Show();
        }
        adapter.SelectionChanged += (_, _) =>
        {
            if (loading) return;
            if (adapter.SelectedIndex >= 0 && adapter.SelectedIndex < links.Length)
                selected = links[adapter.SelectedIndex].GetProperty("id").GetUInt64();
            Show();
        };
        interval.SelectionChanged += async (_, _) => await GuardAsync(Refresh);
        scroll.SizeChanged += (_, _) => Show();
        return (WithTools(controls, scroll), Refresh);
    }
}
