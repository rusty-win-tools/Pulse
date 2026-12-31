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
        var query = new TextBox { Header = "Find an app", PlaceholderText = "Executable name" };
        var exact = new CheckBox { Content = "Exact name", VerticalAlignment = VerticalAlignment.Bottom };
        var sort = Choices("Most used", "CPU time", "Read", "Written", "Peak memory", "Peak CPU", "Peak GPU", "Last seen", "Name");
        var direction = Choices("Order", "Highest first", "Lowest first");
        string[] keys = ["cpu_ms", "read", "written", "peak_ram", "peak_cpu", "peak_gpu", "seen", "name"];
        var compare = new CheckBox { Content = "Compare columns", IsChecked = true };
        var table = new ProcessTable();
        var headings = table.Headers.ToArray();
        var columns = new[] { 7, 4, 0, 1, 2, 3, 5 };
        string[] labels = ["CPU time", "Reads", "Writes", "RAM peak", "CPU peak", "GPU peak", "Last seen", "App"];
        AutomationProperties.SetName(table.Rows, "Application history. Activate to show running processes.");
        var list = new ListView();
        var detail = PulsePanel(Note("Waiting for a sample…"));
        var inspector = Inspector("Application history", list, detail);
        var result = new Grid();
        result.Children.Add(inspector);
        result.Children.Add(table);
        JsonElement[] rows = [];
        JsonElement usage = default;
        string? selected = null;
        bool preparing = false, menuOpen = false;
        var caption = Note("Waiting for a sample…");
        Task Processes(string name)
        {
            _openProcesses?.Invoke(name, null, null, null);
            return Task.CompletedTask;
        }
        void Inspect()
        {
            if (preparing) return;
            detail.Children.Clear();
            if (list.SelectedIndex < 0 || list.SelectedIndex >= rows.Length)
            {
                detail.Children.Add(Note("No matching app has been observed. Try a different name."));
                return;
            }
            var row = rows[list.SelectedIndex];
            var name = row.GetProperty("name").ToString();
            selected = name;
            detail.Children.Add(Heading(name));
            detail.Children.Add(Note($"Last seen {Stamp(row.GetProperty("seen"))}\nCPU time   {SpanText(row.GetProperty("cpu_ms").GetDouble() / 1000)}\nRead   {Bytes(row.GetProperty("read"))}\nWritten   {Bytes(row.GetProperty("written"))}"));
            detail.Children.Add(Heading("Highest readings"));
            detail.Children.Add(Note($"CPU   {Unit(row.GetProperty("peak_cpu"), "%")}\nWorking set   {Bytes(row.GetProperty("peak_ram"))}\nGPU   {Unit(row.GetProperty("peak_gpu"), "%")}"));
            detail.Children.Add(ActionButton("Show running processes", () => Processes(name)));
            detail.Children.Add(ActionButton("Copy app name", () => CopyValue(name)));
            detail.Children.Add(ActionButton("Choose one process to end…", () => ChooseJob(name, _current)));
        }
        void Show()
        {
            inspector.Visibility = ShowIf(compare.IsChecked != true);
            table.Visibility = ShowIf(compare.IsChecked == true);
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
                $"{rows.Length} apps   •   Current and previous 23 hours. CPU and I/O exclude work before first observation.";
            int index = Array.FindIndex(rows, r => r.GetProperty("name").ToString() == selected);
            preparing = true;
            try
            {
                if (compare.IsChecked != true)
                {
                    PutRows(list, rows.Select(r => $"{(key == "name" ? "" : Display(r, sort.SelectedIndex))}     {r.GetProperty("name")}").ToArray(), index);
                }
                else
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
                    }, index);
                }
            }
            finally { preparing = false; }
            if (compare.IsChecked != true) Inspect();
        }
        void Clear() { exact.IsChecked = false; query.Text = ""; Show(); }
        BindSearch(list, query, Clear);
        BindSearch(table.Rows, query, Clear);
        query.TextChanged += (_, _) => Show();
        query.KeyDown += (_, args) => { if (args.Key == VirtualKey.Escape) Clear(); };
        exact.Click += (_, _) => Show();
        compare.Click += (_, _) => Show();
        sort.SelectionChanged += (_, _) => Show();
        direction.SelectionChanged += (_, _) => Show();
        list.SelectionChanged += (_, _) => Inspect();
        table.Rows.SelectionChanged += (_, _) =>
        {
            if (!preparing && table.Rows.SelectedItem is ProcessLine row) selected = row.Name;
        };
        table.Rows.ItemClick += async (_, args) =>
        {
            if (args.ClickedItem is ProcessLine row) await Processes(row.Name);
        };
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
        BindMenu(table.Rows, Menu);
        var tools = PulsePanel(Across(query, sort, direction, exact), Row(compare, caption, ActionButton("History storage", () =>
        {
            GoTo(4);
            return Task.CompletedTask;
        })));
        Show();
        return (WithTools(tools, result),
            data => { usage = data.GetProperty("usage"); Show(); },
            name => { compare.IsChecked = false; exact.IsChecked = true; query.Text = name; Show(); });
    }

    private (FrameworkElement content, Func<Task> load, Func<long, Task> tick) BuildRewind(Action<string> showApp)
    {
        var filter = new TextBox { Header = "Leading process", PlaceholderText = "Name, then Enter" };
        var sort = Choices("Order", "Newest first", "Peak CPU", "Peak memory", "Peak disk", "Peak GPU",
            "Download", "Upload", "Disk read", "Disk write", "Battery drain", "GPU temperature");
        var window = Choices("Time window", "24 hours", "12 hours", "6 hours", "3 hours", "1 hour", "30 minutes", "20 minutes", "10 minutes");
        var follow = new CheckBox { Content = "Follow latest", IsChecked = true };
        string[] fields = ["recent", "cpu", "memory", "disk", "gpu", "rx", "tx", "disk_read", "disk_write", "watts", "gpu_temperature"];
        int[] periods = [1440, 720, 360, 180, 60, 30, 20, 10];
        bool remember = false, problem = false, resetting = false, painting = false;
        var label = Note("Choose a reading to inspect the leading processes at that time.");
        var graph = new Border();
        var list = new ListView();
        var detail = PulsePanel();
        var compare = new CheckBox { Content = "Compare readings", IsChecked = true };
        var inspector = Inspector("Snapshot history", list, detail);
        var table = new ProcessTable();
        var headings = table.Headers.ToArray();
        string[] columns = ["Local time", "CPU", "Memory", "Disk", "GPU", "Download", "Upload", "Read", "Write", "Drain", "GPU temp"];
        int[] displayed = [0, 1, 2, 3, 4, 5, 6];
        var result = new Grid();
        result.Children.Add(inspector);
        result.Children.Add(table);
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
                "Remove the preview’s saved readings and app usage, including the current session history. New readings remain in memory only. This does not affect subscriptions or classic Pulse.",
                enabled ? "Enable storage" : "Clear and turn off")) return;
            await CallAsync(new { op = "remember", enabled, confirmed = true });
            _hideOldUsage = !enabled;
            await Load(0);
        }));
        previous.Click += async (_, _) => await GuardAsync(() => Load(Math.Max(0, offset - 100), until));
        next.Click += async (_, _) => await GuardAsync(() => Load(offset + 100, until));
        var latest = ActionButton("Latest", () => { follow.IsChecked = true; return Load(0); }, true);
        void Compare(bool enabled)
        {
            compare.IsChecked = enabled;
            table.Visibility = ShowIf(enabled);
            inspector.Visibility = ShowIf(!enabled);
            if (enabled) table.Rows.SelectedIndex = list.SelectedIndex;
            var target = enabled ? table.Rows : list;
            if (target.SelectedIndex >= 0) target.ScrollIntoView(target.SelectedItem);
        }
        Compare(true);
        compare.Click += (_, _) => Compare(compare.IsChecked == true);
        table.Rows.ItemClick += (_, args) =>
        {
            int index = table.Rows.Items.IndexOf(args.ClickedItem);
            if (index < 0 || index >= rows.Length) return;
            follow.IsChecked = false;
            list.SelectedIndex = index;
            Compare(false);
            list.Focus(FocusState.Keyboard);
        };
        list.KeyDown += (_, args) =>
        {
            if (args.Key != VirtualKey.Escape) return;
            Compare(true);
            table.Rows.Focus(FocusState.Keyboard);
            args.Handled = true;
        };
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
                var button = ActionButton(title, () => Jump(peak[0].GetInt64()));
                button.IsEnabled = valid;
                button.Content = PulsePanel(Caption(title), Plot(Series(lines, index), 100, 28));
                button.HorizontalAlignment = button.HorizontalContentAlignment = HorizontalAlignment.Stretch;
                ToolTipService.SetToolTip(button, hint);
                AutomationProperties.SetName(button, hint);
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
                var labels = rows.Select(row =>
                {
                    var sample = row.GetProperty("sample");
                    var suffix = mode == "recent" ? row.GetProperty("diagnosis")[0].ToString() : Value(sample, mode);
                    var gap = row.GetProperty("gap_until").ValueKind == JsonValueKind.Number ? "    •    Gap after" : "";
                    return $"{Stamp(sample.GetProperty("at"))}    {suffix}{gap}";
                }).ToArray();
                PutRows(list, labels, selected);
                Compare(compare.IsChecked == true && focus == null);
            }
            finally { painting = false; }
            Inspect();
            string range = until > 0
                ? $"   •   All readings {Stamp(timeline.GetProperty("oldest"))} – {Stamp(timeline.GetProperty("until"))}   •   {timeline.GetProperty("gaps")} gaps" : "";
            label.Text = (rows.Length == 0 ? "No matching readings. Wait or clear the filter." : $"{offset + 1}–{offset + rows.Length} of {total}   •   Select for details") +
                $"   •   {(remember ? "Saved locally" : "In memory only")}{range}" + (issue is null ? "" : "\n" + issue);
        }
        void Inspect()
        {
            int i = list.SelectedIndex;
            detail.Children.Clear();
            if (i < 0 || i >= rows.Length)
            {
                detail.Children.Add(Note("Snapshots are recorded about every 10 seconds while monitoring, for up to 24 hours."));
                return;
            }
            var s = rows[i].GetProperty("sample");
            var d = rows[i].GetProperty("diagnosis");
            detail.Children.Add(Heading(d[0].ToString()));
            detail.Children.Add(Note($"{Stamp(s.GetProperty("at"))}\n{d[1]}"));
            var gap = rows[i].GetProperty("gap_until");
            if (gap.ValueKind == JsonValueKind.Number) detail.Children.Add(Note($"No intervening readings before {Stamp(gap)}."));
            detail.Children.Add(Note($"CPU {Unit(s.GetProperty("cpu"), "%")}   •   Memory {Unit(s.GetProperty("memory"), "%")}\nGPU {Unit(s.GetProperty("gpu"), "%")}   •   Disk {Unit(s.GetProperty("disk"), "%")}\nDown {Bytes(s.GetProperty("rx"), true)}   •   Up {Bytes(s.GetProperty("tx"), true)}"));
            detail.Children.Add(Heading("Leading processes"));
            string[] resources = ["CPU", "Memory", "I/O", "GPU"];
            int index = 0;
            foreach (var leader in s.GetProperty("top").EnumerateArray())
            {
                var name = leader[0].ToString();
                string caption = $"{resources[index++]}   •   {name}   {leader[1]}";
                if (leader[1].ToString() == "N/A") detail.Children.Add(Note(caption));
                else detail.Children.Add(TileButton($"App history for {name}", NoteLine(caption), () => showApp(name)));
            }
            detail.Children.Add(Note("Only leaders were recorded. Process I/O includes non-disk traffic."));
            detail.Children.Add(Heading("Hardware"));
            detail.Children.Add(Note($"{s.GetProperty("busiest_disk").GetString() ?? "No disk identified"}   •   Average active {Unit(s.GetProperty("disk_average"), "%")}\nRead {Bytes(s.GetProperty("disk_read"), true)}   •   Write {Bytes(s.GetProperty("disk_write"), true)}\nCommit {Unit(s.GetProperty("commit_load"), "%")}   •   Compressed {Bytes(s.GetProperty("compressed"))}\nKernel {Unit(s.GetProperty("kernel"), "%")}\nGPU {Unit(s.GetProperty("gpu_temperature"), " °C")}   •   Dedicated {Bytes(s.GetProperty("gpu_dedicated"))}\nBattery drain {Unit(s.GetProperty("watts"), " W")}\n" +
                string.Join("\n", rows[i].GetProperty("meters").EnumerateArray().Select(p => $"{p[0]}   {Unit(p[1], " W")}"))));
        }
        list.SelectionChanged += (_, _) =>
        {
            if (painting) return;
            follow.IsChecked = false;
            Inspect();
        };
        table.Rows.SelectionChanged += (_, _) =>
        {
            if (painting || table.Rows.SelectedIndex < 0) return;
            follow.IsChecked = false;
            list.SelectedIndex = table.Rows.SelectedIndex;
        };
        table.Rows.PointerWheelChanged += (_, _) => follow.IsChecked = false;
        list.PointerWheelChanged += (_, _) => follow.IsChecked = false;
        follow.Click += async (_, _) => { if (follow.IsChecked == true) await GuardAsync(() => Load(0)); };
        sort.SelectionChanged += async (_, _) => await GuardAsync(() => Load(0));
        window.SelectionChanged += async (_, _) => await GuardAsync(() => Load(0));
        filter.TextChanged += (_, _) => { if (!resetting) follow.IsChecked = false; };
        filter.KeyDown += async (_, args) =>
        {
            if (args.Key == VirtualKey.Escape) filter.Text = "";
            if (args.Key is VirtualKey.Enter or VirtualKey.Escape) await GuardAsync(() => Load(0));
        };
        var tools = PulsePanel(Across(filter, sort, window), Across(latest, previous, next, follow, storage),
            graph, Row(compare, label, new StackPanel()));
        return (WithTools(tools, result), () => follow.IsChecked == true || until == null ? Load(0) : Load(offset, until,
            list.SelectedIndex >= 0 && list.SelectedIndex < rows.Length && compare.IsChecked != true
                ? rows[list.SelectedIndex].GetProperty("sample").GetProperty("at").GetInt64() : null),
            at => follow.IsChecked == true && !_pulseInteraction && (until is null || at - until >= 10 || at < until)
                ? Load(0) : Task.CompletedTask);
    }
}
