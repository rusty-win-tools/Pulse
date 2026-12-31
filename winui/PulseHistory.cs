using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private (FrameworkElement content, Action<JsonElement> update, Action<string> find) BuildActivity()
    {
        var query = new TextBox { PlaceholderText = "Find an app by name" };
        var exact = new CheckBox { Content = "Exact name" };
        var sort = Choices("Most used", "CPU time", "Read", "Written", "Peak memory", "Peak CPU", "Peak GPU", "Last seen", "Name");
        var direction = Choices("Order", "Highest first", "Lowest first");
        string[] keys = ["cpu_ms", "read", "written", "peak_ram", "peak_cpu", "peak_gpu", "seen", "name"];
        var table = new ProcessTable();
        var headings = table.Headers.ToArray();
        var columns = new[] { 7, 4, 0, 1, 2, 3, 5 };
        string[] labels = ["CPU time", "Reads", "Writes", "RAM peak", "CPU peak", "GPU peak", "Last seen", "App"];
        var list = table.Rows;
        AutomationProperties.SetName(list, "Application history. Activate an app to inspect its usage.");
        JsonElement[] rows = [];
        JsonElement usage = default;
        string? selected = null, inspecting = null;
        Action<JsonElement>? updateDetail = null;
        bool preparing = false, menuOpen = false;
        var caption = Hint("Waiting for a sample…");
        Task Processes(string name)
        {
            _openProcesses?.Invoke(name, null, null, null);
            return Task.CompletedTask;
        }
        void Inspect()
        {
            if (preparing || list.SelectedIndex < 0 || list.SelectedIndex >= rows.Length) return;
            var row = rows[list.SelectedIndex];
            var name = row.GetProperty("name").ToString();
            if (table.IsInspecting && inspecting == name && updateDetail != null)
            {
                updateDetail(row);
                return;
            }
            inspecting = selected = name;
            var last = Hint("");
            var totals = new Border();
            var peaks = new Border();
            var detail = PulsePanel(last, totals, peaks, ActionButton("Show running processes", () => Processes(name), true),
                ActionButton("Copy app name", () => CopyValue(name)));
            detail.Children.Add(ActionButton("Choose one process to end…", () => ChooseJob(name, _current)));
            updateDetail = item =>
            {
                last.Text = $"Last seen {Stamp(item.GetProperty("seen"))}";
                totals.Child = Inset(FactGroup("Usage", Ink.Cpu, [
                    ("CPU time", SpanText(item.GetProperty("cpu_ms").GetDouble() / 1000)),
                    ("Read", Bytes(item.GetProperty("read"))), ("Written", Bytes(item.GetProperty("written")))]));
                peaks.Child = Inset(FactGroup("Highest readings", Ink.Memory, [
                    ("CPU", Unit(item.GetProperty("peak_cpu"), "%")), ("Working set", Bytes(item.GetProperty("peak_ram"))),
                    ("GPU", Unit(item.GetProperty("peak_gpu"), "%"))]));
            };
            updateDetail(row);
            ShowDetails(table, name, detail);
        }
        void Show()
        {
            if (usage.ValueKind != JsonValueKind.Array || sort.SelectedIndex < 0 || menuOpen) return;
            string key = keys[sort.SelectedIndex];
            string Display(JsonElement row, int column)
            {
                var x = row.GetProperty(keys[column]);
                return column switch
                {
                    0 => SpanText(x.GetDouble() / 1000),
                    1 or 2 or 3 => Bytes(x),
                    6 => Stamp(x),
                    7 => x.ToString(),
                    _ => Unit(x, "%")
                };
            }
            string filter = query.Text.Trim();
            var matches = usage.EnumerateArray().Where(r => MatchesName(r, filter, exact.IsChecked == true));
            rows = key == "name"
                ? (direction.SelectedIndex == 0
                    ? matches.OrderByDescending(r => r.GetProperty(key).ToString(), StringComparer.OrdinalIgnoreCase)
                    : matches.OrderBy(r => r.GetProperty(key).ToString(), StringComparer.OrdinalIgnoreCase)).ToArray()
                : matches.OrderBy(r => Reading(r.GetProperty(key)) is null)
                    .ThenBy(r => (direction.SelectedIndex == 0 ? -1 : 1) * Reading(r.GetProperty(key)))
                    .ThenBy(r => r.GetProperty("name").ToString()).ToArray();
            caption.Text = rows.Length == 0 ? "No matching apps. Wait for a sample or clear your filter." :
                $"{rows.Length:N0} apps   •   Last 24 hours   •   CPU and I/O since first observation";
            int index = Array.FindIndex(rows, r => r.GetProperty("name").ToString() == selected);
            preparing = true;
            try
            {
                columns[^1] = key == "seen" ? 6 : 5;
                for (int i = 0; i < headings.Length; i++)
                {
                    int column = columns[i];
                    headings[i].Content = labels[column] + (sort.SelectedIndex == column ? direction.SelectedIndex == 0 ? " ↓" : " ↑" : "");
                }
                table.UpdateRows(rows.Length, i =>
                {
                    var row = rows[i];
                    var values = columns.Select(c => Display(row, c)).ToArray();
                    var description = string.Join("   •   ", values.Select((v, j) => $"{labels[columns[j]]} {v}"));
                    return new ProcessLine(values[0], values[1], values[2], values[3], values[4], values[5], values[6], description);
                }, index >= 0 || rows.Length == 0 ? index : 0);
            }
            finally { preparing = false; }
            if (index < 0) table.CloseDetails(restoreFocus: false);
            else if (table.IsInspecting) Inspect();
        }
        void Clear() { exact.IsChecked = false; query.Text = ""; Show(); }
        BindSearch(list, query, Clear);
        query.TextChanged += (_, _) => Show();
        query.KeyDown += (_, args) => { if (args.Key == VirtualKey.Escape) Clear(); };
        exact.Click += (_, _) => Show();
        sort.SelectionChanged += (_, _) => Show();
        direction.SelectionChanged += (_, _) => Show();
        list.SelectionChanged += (_, _) =>
        {
            if (preparing || list.SelectedItem is not ProcessLine row) return;
            selected = row.Name;
        };
        table.InspectOnActivation(Inspect);
        for (int i = 0; i < headings.Length; i++)
        {
            int index = i;
            headings[index].Click += (_, _) =>
            {
                int column = columns[index];
                if (sort.SelectedIndex == column) direction.SelectedIndex = 1 - direction.SelectedIndex;
                else
                {
                    direction.SelectedIndex = column == 7 ? 1 : 0;
                    sort.SelectedIndex = column;
                }
            };
        }
        MenuFlyout? Menu(int i)
        {
            if (i >= rows.Length) return null;
            var name = rows[i].GetProperty("name").ToString();
            var snapshot = _current;
            var menu = new MenuFlyout();
            menu.Opened += (_, _) => menuOpen = true;
            menu.Closed += (_, _) => menuOpen = false;
            MenuAction(menu, "Show running processes", () => Processes(name));
            MenuAction(menu, "Copy app name", () => CopyValue(name));
            MenuAction(menu, "Choose one process to end…", () => ChooseJob(name, snapshot));
            return menu;
        }
        BindMenu(list, Menu);
        var search = SearchField(PageId.AppHistory, query, "Find an app");
        var tools = PulsePanel(Toolbar(ResponsivePair(search, Actions(InlineChoice(sort), InlineChoice(direction), exact), 660)),
            Row(new Grid(), caption, PageLink("History storage", () => GoTo(PageId.History))));
        Show();
        return (WithTools(tools, table),
            data => { usage = data.GetProperty("usage"); Show(); },
            name =>
        {
            exact.IsChecked = true;
            query.Text = selected = name;
            Show();
            Inspect();
        });
    }

    private (FrameworkElement content, Func<Task> load, Func<long, Task> tick) BuildRewind(Action<string> showApp)
    {
        var filter = new TextBox { PlaceholderText = "Filter by leading process" };
        var sort = Choices("Order", "Newest first", "Peak CPU", "Peak memory", "Peak disk", "Peak GPU",
            "Download", "Upload", "Disk read", "Disk write", "Battery drain", "GPU temperature");
        var window = Choices("Time window", "24 hours", "12 hours", "6 hours", "3 hours", "1 hour", "30 minutes", "20 minutes", "10 minutes");
        var follow = new CheckBox { Content = "Follow latest", IsChecked = true };
        string[] fields = ["recent", "cpu", "memory", "disk", "gpu", "rx", "tx", "disk_read", "disk_write", "watts", "gpu_temperature"];
        int[] periods = [1440, 720, 360, 180, 60, 30, 20, 10];
        bool remember = false, problem = false, resetting = false, painting = false;
        var label = Hint("Choose a reading to inspect the leading processes at that time.");
        var saved = Caption("");
        saved.VerticalAlignment = VerticalAlignment.Center;
        var graph = new Border();
        var table = new ProcessTable();
        var list = table.Rows;
        var headings = table.Headers.ToArray();
        string[] columns = ["Local time", "CPU", "Memory", "Disk", "GPU", "Download", "Upload", "Read", "Write", "Drain", "GPU temp"];
        int[] displayed = [0, 1, 2, 3, 4, 5, 6];
        AutomationProperties.SetName(table.Rows, "Compare snapshots. Activate a reading for diagnosis and leading processes.");
        int offset = 0, version = 0;
        long? until = null;
        JsonElement[] rows = [];
        var previous = new Button { Content = "Previous", IsEnabled = false };
        var next = new Button { Content = "Next", IsEnabled = false };
        var storage = new Button { Content = "History storage", IsEnabled = false };
        storage.Click += async (_, _) => await GuardAsync(() => PulseAction(async () =>
        {
            bool enabled = !remember && !problem;
            if (!await ConfirmAsync(enabled ? "Save performance history locally?" : "Turn off and clear history?",
                enabled ? "Keep up to 24 hours of readings, leading process names and application usage, including this session, in the separate Pulse.WinUI profile. Records are not encrypted. Wi-Fi signal and individual process details are not saved." :
                "Remove saved readings and app usage, including the current session history. New readings remain in memory only. This does not affect subscriptions or classic Pulse.",
                enabled ? "Enable storage" : "Clear and turn off")) return;
            await CallAsync(new { op = "remember", enabled, confirmed = true });
            _hideOldUsage = !enabled;
            await Load(0);
        }));
        previous.Click += async (_, _) => await GuardAsync(() => Load(Math.Max(0, offset - 100), until));
        next.Click += async (_, _) => await GuardAsync(() => Load(offset + 100, until));
        var latest = ActionButton("Latest", () => { follow.IsChecked = true; return Load(0); }, true);
        table.InspectOnActivation(() =>
        {
            follow.IsChecked = false;
            Inspect();
        });
        for (int i = 0; i < headings.Length; i++)
        {
            int column = i;
            headings[column].Click += (_, _) => sort.SelectedIndex = displayed[column];
        }
        async Task Jump(long at)
        {
            resetting = true;
            try { filter.Text = ""; sort.SelectedIndex = 0; }
            finally { resetting = false; }
            await Load(0, until, at);
        }
        void Draw(JsonElement timeline)
        {
            string[] names = ["CPU", "Memory", "Disk", "GPU"];
            var peaks = timeline.GetProperty("peaks");
            var lines = timeline.GetProperty("lines");
            graph.Child = Across(names.Select((name, index) =>
            {
                var peak = peaks[index];
                var valid = peak.ValueKind == JsonValueKind.Array;
                var title = $"{name} peak   {(valid ? Unit(peak[1], "%") : "N/A")}";
                var hint = valid ? $"{title} at {Stamp(peak[0])}. Clear filters and go to this reading." : title;
                var tint = Ink.Resources[index];
                var header = Row(Dot(tint), Hint($"{name} peak"), Figure(valid ? Unit(peak[1], "%") : "N/A", 16, tint));
                var button = TileButton(hint, Card(PulsePanel(header, Plot(Series(lines, index), 100, 36, color: tint))),
                    null, tint);
                button.IsEnabled = valid;
                button.Click += async (_, _) => await GuardAsync(() => Jump(peak[0].GetInt64()));
                return button;
            }).ToArray());
        }
        async Task Load(int start, long? anchor = null, long? focus = null)
        {
            if (resetting || sort.SelectedIndex < 0 || window.SelectedIndex < 0) return;
            if (start != 0 || anchor.HasValue || focus.HasValue) follow.IsChecked = false;
            var id = ++version;
            int sorted = sort.SelectedIndex;
            var mode = fields[sorted];
            var report = await CallAsync(new { op = "history", sort = mode, minutes = periods[window.SelectedIndex],
                filter = filter.Text, offset = start, until = anchor, focus });
            if (_pulseClosed || id != version) return;
            remember = report.GetProperty("remember").GetBoolean();
            var issue = report.GetProperty("issue").GetString();
            problem = issue is not null;
            storage.Content = remember || problem ? "Clear & turn off" : "Save locally…";
            saved.Text = remember ? "Saved locally" : "In memory only";
            storage.IsEnabled = true;
            offset = report.GetProperty("offset").GetInt32();
            int total = report.GetProperty("total").GetInt32();
            previous.IsEnabled = offset > 0;
            next.IsEnabled = offset + 100 < total;
            rows = report.GetProperty("rows").EnumerateArray().ToArray();
            var timeline = report.GetProperty("graph");
            until = timeline.GetProperty("until").GetInt64();
            graph.Visibility = ShowIf(until > 0);
            if (until > 0) Draw(timeline);
            var selected = (int?)Reading(report.GetProperty("focus")) ?? 0;
            painting = true;
            try
            {
                displayed[^1] = Math.Max(6, sorted);
                for (int i = 0; i < headings.Length; i++)
                    headings[i].Content = columns[displayed[i]] + (displayed[i] == sorted ? " ↓" : "");
                string Value(JsonElement s, string key) => key switch
                {
                    "recent" => Stamp(s.GetProperty("at")),
                    "rx" or "tx" or "disk_write" or "disk_read" => Bytes(s.GetProperty(key), true),
                    "gpu_temperature" => Unit(s.GetProperty(key), " °C"),
                    "watts" => Unit(s.GetProperty(key), " W"),
                    _ => Unit(s.GetProperty(key), "%")
                };
                table.UpdateRows(rows.Length, i =>
                {
                    var row = rows[i];
                    var s = row.GetProperty("sample");
                    var values = displayed.Select(c => Value(s, fields[c])).ToArray();
                    var gap = row.GetProperty("gap_until");
                    var description = string.Join("   •   ", values.Select((v, j) => $"{columns[displayed[j]]} {v}"));
                    if (gap.ValueKind == JsonValueKind.Number)
                    {
                        values[0] = "‖  " + values[0];
                        description += $"   •   No intervening readings before {Stamp(gap)}";
                    }
                    return new ProcessLine(values[0], values[1], values[2], values[3], values[4], values[5], values[6], description);
                }, rows.Length == 0 ? -1 : selected);
            }
            finally { painting = false; }
            if (list.SelectedItem != null) list.ScrollIntoView(list.SelectedItem);
            if (rows.Length == 0) table.CloseDetails(restoreFocus: false);
            else if (focus != null || table.IsInspecting) Inspect();
            string range = until > 0
                ? $"   •   {Stamp(timeline.GetProperty("oldest"))} – {Stamp(timeline.GetProperty("until"))}   •   {timeline.GetProperty("gaps")} gaps" : "";
            label.Text = (rows.Length == 0 ? "No matching readings. Clear the filter or wait for the next sample (about 10 seconds)." :
                $"{offset + 1}–{offset + rows.Length} of {total} readings{range}") + (issue is null ? "" : "\n" + issue);
        }
        void Inspect()
        {
            int i = list.SelectedIndex;
            if (i < 0 || i >= rows.Length) return;
            var detail = PulsePanel();
            var s = rows[i].GetProperty("sample");
            var d = rows[i].GetProperty("diagnosis");
            detail.Children.Add(Line(Dot(d[0].ToString() == "No obvious bottleneck" ? Ink.Cpu : Ink.Disk), Heading(d[0].ToString())));
            detail.Children.Add(Hint(d[1].ToString()));
            var gap = rows[i].GetProperty("gap_until");
            if (gap.ValueKind == JsonValueKind.Number) detail.Children.Add(Note($"No intervening readings before {Stamp(gap)}."));
            detail.Children.Add(Inset(AdaptiveTiles([Stat("CPU", Unit(s.GetProperty("cpu"), "%"), Ink.Cpu),
                Stat("Memory", Unit(s.GetProperty("memory"), "%"), Ink.Memory),
                Stat("GPU", Unit(s.GetProperty("gpu"), "%"), Ink.Gpu), Stat("Disk", Unit(s.GetProperty("disk"), "%"), Ink.Disk)], 76, 4)));
            detail.Children.Add(Heading("Leading processes"));
            string[] resources = ["CPU", "Memory", "I/O", "GPU"];
            int index = 0;
            foreach (var leader in s.GetProperty("top").EnumerateArray())
            {
                var name = leader[0].ToString();
                var key = Caption(resources[index]);
                key.Foreground = Ink.Resources[index++];
                key.VerticalAlignment = VerticalAlignment.Center;
                key.Width = 64;
                var process = Label(name);
                process.FontSize = 13;
                var line = Row(key, process, Figure(leader[1].ToString(), 13));
                line.Margin = new Thickness(7, 3, 7, 3);
                if (leader[1].ToString() == "N/A") detail.Children.Add(line);
                else detail.Children.Add(TileButton($"{key.Text}: {name}   {leader[1]}   •   App history", line, () => showApp(name)));
            }
            detail.Children.Add(Hint("Only leaders were recorded. Process I/O includes non-disk traffic."));
            var meters = rows[i].GetProperty("meters").EnumerateArray().Select(p => (p[0].ToString(), Unit(p[1], " W")));
            detail.Children.Add(AdaptiveTiles([
                Inset(FactGroup("Disk activity", Ink.Disk, [
                    ("Busiest disk", s.GetProperty("busiest_disk").GetString() ?? "N/A"),
                    ("Average active", Unit(s.GetProperty("disk_average"), "%")),
                    ("Read", Bytes(s.GetProperty("disk_read"), true)), ("Write", Bytes(s.GetProperty("disk_write"), true))])),
                Inset(FactGroup("System", Ink.Memory, [
                    ("Commit", Unit(s.GetProperty("commit_load"), "%")), ("Compressed", Bytes(s.GetProperty("compressed"))),
                    ("Kernel", Unit(s.GetProperty("kernel"), "%")), ("GPU temperature", Unit(s.GetProperty("gpu_temperature"), " °C")),
                    ("Dedicated GPU", Bytes(s.GetProperty("gpu_dedicated")))])),
                Inset(FactGroup("Network", Ink.Network, [
                    ("Download", Bytes(s.GetProperty("rx"), true)), ("Upload", Bytes(s.GetProperty("tx"), true))])),
                Inset(FactGroup("Power", Ink.Power, [("Battery drain", Unit(s.GetProperty("watts"), " W")), .. meters]))
            ], 245, 2));
            ShowDetails(table, Stamp(s.GetProperty("at")), detail);
        }
        list.SelectionChanged += (_, _) =>
        {
            if (painting || list.SelectedIndex < 0) return;
            follow.IsChecked = false;
        };
        list.PointerWheelChanged += (_, _) => follow.IsChecked = false;
        follow.Click += async (_, _) => { if (follow.IsChecked == true) await GuardAsync(() => Load(0)); };
        sort.SelectionChanged += async (_, _) => await GuardAsync(() => Load(0));
        window.SelectionChanged += async (_, _) => await GuardAsync(() => Load(0));
        var searchDelay = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
        searchDelay.Tick += async (_, _) =>
        {
            searchDelay.Stop();
            if (activePage?.Id == PageId.History) await GuardAsync(() => Load(0));
        };
        filter.TextChanged += (_, _) =>
        {
            searchDelay.Stop();
            if (resetting) return;
            follow.IsChecked = false;
            searchDelay.Start();
        };
        filter.KeyDown += async (_, args) =>
        {
            if (args.Key == VirtualKey.Escape) filter.Text = "";
            if (args.Key is not (VirtualKey.Enter or VirtualKey.Escape)) return;
            searchDelay.Stop();
            await GuardAsync(() => Load(0));
        };
        saved.TextAlignment = TextAlignment.Right;
        var search = SearchField(PageId.History, filter, "Find a leading process");
        var tools = PulsePanel(Toolbar(ResponsivePair(search, Actions(InlineChoice(sort, 176), InlineChoice(window), follow), 690),
            Row(Actions(latest, previous, next), saved, storage)), graph, label);
        return (WithTools(tools, table), () => follow.IsChecked == true || until == null ? Load(0) : Load(offset, until,
            list.SelectedIndex >= 0 && list.SelectedIndex < rows.Length
                ? rows[list.SelectedIndex].GetProperty("sample").GetProperty("at").GetInt64() : null),
            at => follow.IsChecked == true && !_pulseInteraction && (until is null || at - until >= 10 || at < until)
                ? Load(0) : Task.CompletedTask);
    }
}
