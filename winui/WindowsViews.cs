using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly Dictionary<string, (DateTime read, JsonElement[] rows)> _providers = [];
    private ulong? _preferredAdapter;

    private JsonElement[] ProviderRows(string section) => _providers.TryGetValue(section, out var data) ? data.rows : [];

    private async Task ReadProvider(string section, CancellationToken token)
    {
        var result = await CallAsync(new { op = "windows", section, start = true });
        for (int i = 0; result.GetProperty("pending").GetBoolean(); i++)
        {
            if (i >= 120) throw new TimeoutException("The provider is taking too long. Retry to check its status.");
            await Task.Delay(500, token);
            result = await CallAsync(new { op = "windows", section });
        }
        token.ThrowIfCancellationRequested();
        var rows = result.GetProperty("rows").EnumerateArray().ToArray();
        if (rows.Length == 0 && ProviderRows(section).Length > 0)
            throw new InvalidOperationException("Windows returned no accessible entries. The previous reading is still shown.");
        _providers[section] = (DateTime.Now, rows);
    }

    private (FrameworkElement content, Action refresh, Func<Task> tick) BuildWindows()
    {
        var category = Choices("Read-only providers", "Users", "Services", "Startup", "Hardware inventory");
        var filter = new TextBox { Header = "Search", PlaceholderText = "Name, PID, state or publisher" };
        var status = Choices("Show", "All");
        var list = new ListView();
        var detail = PulsePanel();
        var leaders = PulsePanel();
        var state = Note("");
        var follow = new CheckBox { Content = "Refresh while visible", IsEnabled = false };
        ToolTipService.SetToolTip(follow, "While monitoring, update this category about every ten seconds. Stop when switching categories.");
        var stop = new Button { Content = "Stop waiting", Visibility = Visibility.Collapsed };
        CancellationTokenSource? waiting = null;
        stop.Click += (_, _) => waiting?.Cancel();
        JsonElement[] visible = [];
        string[] sections = ["users", "services", "startup", "inventory"];
        string[] descriptions =
        [
            "Read local session names and IDs and correlate them with monitored processes.",
            "Read Windows services and their current host PIDs. Services are never started or stopped.",
            "Read Run keys, Startup folders, packages and recent Event 101 delays. Commands are not shown.",
            "Run the local hardware inventory query for memory modules, graphics, network and disk layout."
        ];
        var settings = ActionButton("Startup apps settings", async () =>
        {
            if (!await ConfirmAsync("Open Windows Settings?", "Review startup apps in Windows. Pulse does not modify startup registrations.", "Open Settings")) return;
            if (!await Launcher.LaunchUriAsync(new Uri("ms-settings:startupapps")))
                Notify("Open Windows Settings > Apps > Startup.", InfoBarSeverity.Warning);
        });
        string Section() => sections[Math.Max(0, category.SelectedIndex)];
        bool updating = false, writingList = false;
        void SessionLeaders()
        {
            leaders.Children.Clear();
            int i = list.SelectedIndex;
            if (i < 0 || i >= visible.Length || Section() != "users" || _current.ValueKind != JsonValueKind.Object) return;
            var session = Reading(visible[i].GetProperty("session"));
            if (session == null) return;
            var tasks = _current.GetProperty("tasks").EnumerateArray()
                .Where(t => Reading(t.GetProperty("session")) == session).OrderByDescending(t => Reading(t.GetProperty("cpu"))).ToArray();
            if (tasks.Length == 0) return;
            var cpu = tasks.Sum(t => Reading(t.GetProperty("cpu")) ?? 0);
            var ram = tasks.Sum(t => Reading(t.GetProperty("ram")) ?? 0);
            leaders.Children.Add(Heading("Monitored processes"));
            leaders.Children.Add(Note($"{Stamp(_current.GetProperty("sample").GetProperty("at"))}   •   {tasks.Length} processes\n" +
                $"CPU {cpu:N1}%   •   Working sets {Size(ram)}"));
            leaders.Children.Add(Meter("Session CPU", cpu));
            foreach (var t in tasks.Take(5))
            {
                string label = $"{t.GetProperty("name")}   •   {t.GetProperty("pid")}   •   {Metric(t, "cpu")}   •   {Metric(t, "ram")}";
                leaders.Children.Add(TileButton(label, NoteLine(label), () => FocusProcess(t)));
            }
        }
        static string IdentityOf(JsonElement row) => row.TryGetProperty("service", out var name)
            ? name.ToString() : $"{row.GetProperty("name")}:{row.GetProperty("session")}";
        void Show()
        {
            if (updating || category.SelectedIndex < 0) return;
            string query = filter.Text.Trim(), section = Section();
            string? selected = list.SelectedIndex >= 0 && list.SelectedIndex < visible.Length
                ? IdentityOf(visible[list.SelectedIndex]) : null;
            var results = ProviderRows(section);
            var selectedStatus = status.SelectedItem as string;
            visible = results.Where(r => selectedStatus switch
                {
                    "All" or null => true,
                    "Registrations" => r.TryGetProperty("image", out _),
                    _ => r.GetProperty("state").ToString() == selectedStatus
                })
                .Where(r => new[] { "name", "state", "body" }.Any(k =>
                    r.GetProperty(k).ToString().Contains(query, StringComparison.OrdinalIgnoreCase))).ToArray();
            string Title(JsonElement r)
            {
                string name = r.GetProperty("name").ToString();
                string mode = r.GetProperty("state").ToString();
                return section switch
                {
                    "services" => $"{r.GetProperty("service")}   •   {mode}" +
                        (Reading(r.GetProperty("pid")) == null ? "" : $"   •   PID {r.GetProperty("pid")}") + $"\n{name}",
                    "users" => $"{name}   •   Session {r.GetProperty("session")}   •   {mode}",
                    "startup" when mode is "BIOS" or "Event 101" => $"{name}   •   {r.GetProperty("body")}",
                    "startup" => $"{mode}   •   {name}\n{r.GetProperty("source")}   •   {r.GetProperty("delay").GetString() ?? "No matching delay"}",
                    _ => $"{mode}     {name}"
                };
            }
            writingList = true;
            try { PutRows(list, visible.Select(Title).ToArray(), Array.FindIndex(visible, r => IdentityOf(r) == selected)); }
            finally { writingList = false; }
            Inspect();
            settings.Visibility = ShowIf(section == "startup");
            follow.Visibility = ShowIf(section is "users" or "services");
            follow.IsEnabled = _providers.ContainsKey(section) && waiting == null;
            if (waiting != null) return;
            state.Text = !_providers.TryGetValue(section, out var provider) ? descriptions[category.SelectedIndex] :
                results.Length == 0 ? "No accessible entries. A restricted provider may not return data." :
                $"{visible.Length} of {results.Length} entries   •   Last read {provider.read:T}" +
                (follow.IsChecked == true && _pulseTimer.IsEnabled ? "   •   Monitoring" : "   •   Refresh for changes");
            if (section == "startup" && results.Length > 0)
            {
                int enabled = results.Count(r => r.GetProperty("state").ToString() == "Enabled");
                int delays = results.Count(r => r.GetProperty("state").ToString() == "Event 101");
                state.Text += $"\n{enabled} enabled   •   {delays} delays   •   Matches use image names, not verified identities.";
            }
        }
        void Inspect()
        {
            if (writingList) return;
            detail.Children.Clear();
            int i = list.SelectedIndex;
            if (i < 0 || i >= visible.Length)
            {
                detail.Children.Add(Note("No matching results. Read this category or clear your filters."));
                return;
            }
            var row = visible[i];
            detail.Children.Add(Heading(row.GetProperty("name").ToString()));
            detail.Children.Add(Note($"{row.GetProperty("state")}\n\n{row.GetProperty("body")}"));
            uint? pid = (uint?)Reading(row.GetProperty("pid")), session = (uint?)Reading(row.GetProperty("session"));
            ulong? started = row.TryGetProperty("started", out var value) && value.ValueKind == JsonValueKind.Number
                ? value.GetUInt64() : null;
            if (pid is not null || session is not null)
            {
                if (pid.HasValue && started is null or 0)
                    detail.Children.Add(Note("No matching process lifetime in the last sample. Resume monitoring and read again."));
                else detail.Children.Add(ActionButton("Show processes", () =>
                {
                    _openProcesses?.Invoke("", pid, session, started);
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
        }
        list.SelectionChanged += (_, _) => Inspect();
        void Refresh()
        {
            if (category.SelectedIndex < 0) return;
            updating = true;
            try
            {
                string? previous = status.SelectedItem as string;
                var modes = ProviderRows(Section()).Select(row => row.GetProperty("state").ToString()).Distinct().Order().ToList();
                if (Section() == "startup")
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
        category.SelectionChanged += (_, _) =>
        {
            follow.IsChecked = false;
            filter.Text = "";
            status.SelectedIndex = 0;
            Refresh();
        };
        follow.Click += (_, _) => Show();
        status.SelectionChanged += (_, _) => Show();
        filter.TextChanged += (_, _) => Show();
        void Clear()
        {
            status.SelectedIndex = 0;
            filter.Text = "";
        }
        BindSearch(list, filter, Clear);
        filter.KeyDown += (_, args) => { if (args.Key == VirtualKey.Escape) Clear(); };
        var scan = ActionButton("Read this PC", () => PulseAction(async () =>
        {
            string section = Section();
            category.IsEnabled = false;
            using var cancellation = new CancellationTokenSource();
            waiting = cancellation;
            stop.Visibility = ShowIf(section is "inventory" or "startup");
            state.Text = "Reading local Windows information…";
            try { await ReadProvider(section, cancellation.Token); }
            catch (OperationCanceledException) when (cancellation.IsCancellationRequested)
            {
                state.Text = "Stopped waiting. The read-only provider may finish in the background; read again for its result.";
                return;
            }
            catch { state.Text = "The provider did not finish. Existing results have not been replaced."; throw; }
            finally
            {
                category.IsEnabled = true;
                stop.Visibility = Visibility.Collapsed;
                waiting = null;
            }
            Refresh();
        }), true);
        Refresh();
        async Task Tick()
        {
            SessionLeaders();
            var section = Section();
            if (follow.IsChecked != true || _pulseInteraction || section is not ("users" or "services") ||
                !_providers.TryGetValue(section, out var provider) || DateTime.Now - provider.read < TimeSpan.FromSeconds(10)) return;
            try { await ReadProvider(section, CancellationToken.None); }
            catch
            {
                follow.IsChecked = false;
                state.Text = "Automatic updates stopped. The previous reading is still shown.";
                throw;
            }
            if (Section() == section) Refresh();
        }
        var options = new StackPanel { Orientation = Orientation.Horizontal };
        options.Children.Add(settings);
        options.Children.Add(follow);
        return (WithTools(PulsePanel(Across(category, filter, status, scan), Row(options, state, stop)),
            Inspector("Windows information", list, detail)), Refresh, Tick);
    }

    private (FrameworkElement content, Func<Task> refresh) BuildCalls()
    {
        var interval = Choices("Sample window", "2 minutes", "15 minutes");
        var adapter = Choices("Wi-Fi adapter");
        var display = PulsePanel();
        JsonElement[] links = [];
        bool loading = false;
        ulong? selected = null;
        void Show()
        {
            if (loading) return;
            display.Children.Clear();
            int i = adapter.SelectedIndex;
            if (i < 0 || i >= links.Length)
            {
                display.Children.Add(Note(selected.HasValue ? "The selected Wi-Fi adapter is no longer available. Choose another adapter." :
                    "No Wi-Fi link readings. Resume sampling or check Windows and driver support."));
                return;
            }
            var points = links[i].GetProperty("points").EnumerateArray().ToArray();
            display.Children.Add(Note(links[i].GetProperty("description").ToString()));
            if (!points.Any(p => Reading(p.GetProperty("signal")).HasValue))
            {
                display.Children.Add(Note("No measured link in this interval. Windows 11 24H2 and a compatible driver are required. Pulse never scans for networks or sends test traffic."));
                return;
            }
            var events = points.Where(p => Reading(p.GetProperty("before")).HasValue).ToArray();
            var pressure = points.Select(p => Reading(p.GetProperty("before")).HasValue &&
                p.GetProperty("pressure").ValueKind == JsonValueKind.String).ToArray();
            display.Children.Add(Note($"{events.Length} drops   •   {pressure.Count(p => p)} coincided with high load (vertical markers)\n" +
                $"{Stamp(points[0].GetProperty("at"))} – {Stamp(points[^1].GetProperty("at"))}   •   0–100%   •   About two seconds per sample"));
            foreach (var key in new[] { "signal", "cpu", "memory" })
                display.Children.Add(Card(Trace(key switch { "signal" => "Wi-Fi signal", "cpu" => "CPU", _ => "Memory" },
                    points.Select(p => Reading(p.GetProperty(key))), marks: pressure)));
            display.Children.Add(Heading("Recent signal drops"));
            var drops = events.Reverse().Take(8).Select(p =>
                $"{Stamp(p.GetProperty("at"))}   •   {p.GetProperty("before")}% → {(p.GetProperty("disconnected").GetBoolean() ? "Disconnected" : Unit(p.GetProperty("signal"), "%"))}   •   CPU {Unit(p.GetProperty("cpu"), "%")}    RAM {Unit(p.GetProperty("memory"), "%")}   {p.GetProperty("pressure")}").ToArray();
            display.Children.Add(Note(drops.Length == 0 ? "No drops in the available readings." : string.Join("\n", drops)));
            display.Children.Add(Note("A drop means a loss of at least 15 percentage points or disconnection. Concurrent CPU ≥85% or memory ≥90% is not proof of cause. Gaps over five seconds break comparisons. No calls inspected or test traffic sent. Data stays in memory."));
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
        return (WithTools(Across(adapter, interval), new ScrollViewer { Content = display }), Refresh);
    }
}
