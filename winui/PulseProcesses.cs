using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using System.Text.Json;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private static readonly (string key, string label)[] TaskMetrics =
    [
        ("cpu", "CPU"), ("ram", "Memory"), ("io", "I/O"), ("gpu", "GPU"), ("cpu_ms", "CPU time"),
        ("commit", "Commit"), ("dedicated", "Dedicated"), ("shared", "Shared"), ("gpu_commit", "GPU commit"),
        ("threads", "Threads"), ("read", "Read total"), ("written", "Write total"), ("started", "Started"),
        ("private", "Private WS"), ("peak", "Peak WS"), ("handles", "Handles"), ("priority", "Priority"),
        ("faults", "Faults/s"), ("kernel", "Kernel"), ("read_rate", "Read/s"), ("write_rate", "Write/s"),
        ("session", "Session"), ("parent", "Parent"), ("avg_cpu", "Avg CPU"), ("avg_gpu", "Avg GPU"),
        ("pid", "PID"), ("name", "Name"), ("engine", "Engine"), ("count", "Processes")
    ];

    private static string Metric(JsonElement row, string key)
    {
        var value = row.GetProperty(key);
        return key switch
        {
            "name" or "engine" => value.GetString() ?? "N/A",
            "ram" or "commit" or "dedicated" or "shared" or "gpu_commit" or "read" or "written" or "private" or "peak" => Bytes(value),
            "io" or "read_rate" or "write_rate" => Bytes(value, true),
            "cpu_ms" => SpanText(value.GetDouble() / 1000),
            "started" => value.GetUInt64() > 0 ? Stamp(value) : "N/A",
            "cpu" or "gpu" or "kernel" or "avg_cpu" or "avg_gpu" => Unit(value, "%"),
            "faults" => Unit(value, "/s"),
            _ => Reading(value)?.ToString("N0") ?? "N/A"
        };
    }

    private static bool IsApp(JsonElement row) => row.GetProperty("pid").GetUInt32() == 0;

    private static bool MatchesName(JsonElement row, string name, bool exact) =>
        name.Length == 0 || (exact
            ? row.GetProperty("name").ToString().Equals(name, StringComparison.OrdinalIgnoreCase)
            : row.GetProperty("name").ToString().Contains(name, StringComparison.OrdinalIgnoreCase));

    private static string Identity(JsonElement row) =>
        $"{row.GetProperty("name")}:{row.GetProperty("pid")}:{row.GetProperty("started")}";

    private JsonElement LiveTask(JsonElement row)
    {
        if (_current.ValueKind != JsonValueKind.Object) return default;
        var id = Identity(row);
        return _current.GetProperty("tasks").EnumerateArray().FirstOrDefault(t => Identity(t) == id);
    }

    private static void BindSearch(ListView list, TextBox filter, Action clear)
    {
        list.CharacterReceived += (_, args) =>
        {
            if (char.IsControl(args.Character) || char.IsWhiteSpace(args.Character)) return;
            filter.Focus(FocusState.Keyboard);
            filter.Text += args.Character;
            filter.SelectionStart = filter.Text.Length;
            args.Handled = true;
        };
        list.KeyDown += (_, args) =>
        {
            if (args.Key == VirtualKey.Escape) clear();
            else if (args.Key == VirtualKey.Back && filter.Text.Length > 0)
            {
                var last = System.Globalization.StringInfo.ParseCombiningCharacters(filter.Text)[^1];
                filter.Text = filter.Text[..last];
            }
            else return;
            args.Handled = true;
        };
    }

    private static void BindMenu(ListView list, Func<int, MenuFlyout?> build)
    {
        list.ContextRequested += (_, args) =>
        {
            bool pointer = args.TryGetPosition(list, out var position);
            int index = list.SelectedIndex;
            if (pointer)
            {
                var source = args.OriginalSource as DependencyObject;
                while (source != null && source != list && source is not ListViewItem)
                    source = VisualTreeHelper.GetParent(source);
                if (source is not ListViewItem item) return;
                index = list.IndexFromContainer(item);
            }
            if (index < 0 || index >= list.Items.Count || build(index) is not { } menu) return;
            args.Handled = true;
            list.SelectedIndex = index;
            if (pointer) menu.ShowAt(list, position);
            else menu.ShowAt(list.ContainerFromIndex(index) as FrameworkElement ?? list);
        };
    }

    private void MenuAction(MenuFlyout menu, string text, Func<Task> action, string? unavailable = null)
    {
        var entry = new MenuFlyoutItem { Text = text, IsEnabled = unavailable == null };
        if (unavailable != null)
        {
            ToolTipService.SetToolTip(entry, unavailable);
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetHelpText(entry, unavailable);
        }
        entry.Click += async (_, _) => await GuardAsync(action);
        menu.Items.Add(entry);
    }

    private Task ChooseJob(string name, JsonElement snapshot) => PulseAction(async () =>
    {
        if (snapshot.ValueKind != JsonValueKind.Object) throw new InvalidOperationException("Wait for a process sample.");
        var jobs = snapshot.GetProperty("tasks").EnumerateArray()
            .Where(t => MatchesName(t, name, true) && t.GetProperty("end_reason").ValueKind == JsonValueKind.Null)
            .Select(LiveTask).Where(t => t.ValueKind == JsonValueKind.Object && t.GetProperty("end_reason").ValueKind == JsonValueKind.Null)
            .OrderBy(t => t.GetProperty("pid").GetUInt32()).ToArray();
        if (jobs.Length == 0) throw new InvalidOperationException("No eligible process from this reading is still running.");
        var choices = new ListView
        {
            MaxHeight = 330, ItemsSource = jobs.Select(t => $"PID {t.GetProperty("pid")}   •   Started {Metric(t, "started")}\n{t.GetProperty("path")}").ToArray()
        };
        var picker = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = name,
            Content = PulsePanel(Note("Choose one running process to review. This never ends an entire app group."), choices),
            PrimaryButtonText = "Review process", IsPrimaryButtonEnabled = false, CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close
        };
        choices.SelectionChanged += (_, _) => picker.IsPrimaryButtonEnabled = choices.SelectedIndex >= 0;
        if (await picker.ShowAsync() == ContentDialogResult.Primary && choices.SelectedIndex >= 0)
            await RunJob(jobs[choices.SelectedIndex], "end");
    });

    private (FrameworkElement content, Action<JsonElement> update, Action<string, uint?, uint?, ulong?> find)
        BuildProcesses(Action<string> showApp)
    {
        var filter = new TextBox { Header = "Find a process", PlaceholderText = "Name, PID, engine or path" };
        var columns = Choices("Columns", "Resources", "CPU", "Memory", "I/O", "Graphics", "Details", "Sessions");
        var criteria = TaskMetrics.Where(m => m.key != "count").ToArray();
        var sort = Choices("Sort by", criteria.Select(m => m.label).ToArray());
        var active = Choices("Activity", "All", "CPU ≥1%", "Using GPU", "I/O ≥1 MiB/s", "RAM ≥1 GiB");
        var group = new CheckBox { Content = "Group by app" };
        var freeze = new CheckBox { Content = "Freeze list" };
        var exact = new CheckBox { Content = "Exact name" };
        var clear = new Button { Content = "Clear filters" };
        var order = new Button { Content = "↓ Highest first" };
        var count = Caption("Waiting for a process sample…");
        var table = new ProcessTable();
        var list = table.Rows;
        var headers = table.Headers.ToArray();
        var selectedText = NoteLine("");
        var inspect = new Button { Content = "Inspect", IsEnabled = false };
        var menu = new Button { Content = "Actions", IsEnabled = false };
        var expanded = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        JsonElement shown = default;
        JsonElement[] rows = [];
        string? selected = null;
        uint? scopedPid = null, scopedSession = null;
        ulong? scopedStart = null;
        bool painting = false, descending = true, resetting = false, menuOpen = false;
        string[] visibleKeys = [];
        string[][] layouts =
        [
            ["cpu", "ram", "io", "gpu", "threads"],
            ["cpu", "kernel", "cpu_ms", "priority", "threads"],
            ["ram", "private", "peak", "commit", "faults"],
            ["read_rate", "write_rate", "read", "written", "io"],
            ["gpu", "dedicated", "shared", "engine", "gpu_commit"],
            ["threads", "cpu_ms", "commit", "dedicated", "handles"],
            ["session", "parent", "started", "avg_cpu", "avg_gpu"]
        ];
        bool Grouped() => group.IsChecked == true;
        void SetCriteria(string? field = null)
        {
            var key = field ?? (sort.SelectedIndex >= 0 && sort.SelectedIndex < criteria.Length ? criteria[sort.SelectedIndex].key : "cpu");
            var fields = TaskMetrics.Where(m => Grouped()
                ? m.key is "name" or "count" or "cpu" or "ram" or "io" or "gpu" or "cpu_ms" or "commit" or
                    "dedicated" or "shared" or "gpu_commit" or "threads" or "read" or "written"
                : m.key != "count").ToArray();
            if (!criteria.SequenceEqual(fields))
            {
                criteria = fields;
                sort.ItemsSource = criteria.Select(m => m.label).ToArray();
            }
            sort.SelectedIndex = Math.Max(0, Array.FindIndex(criteria, m => m.key == key));
        }
        void Select()
        {
            if (painting) return;
            int index = list.SelectedIndex;
            inspect.IsEnabled = menu.IsEnabled = index >= 0 && index < rows.Length;
            if (!inspect.IsEnabled)
            {
                selectedText.Text = rows.Length == 0 ? "No matches. Clear filters or resume sampling." : "Select a process.";
                return;
            }
            var row = rows[index];
            selected = Identity(row);
            var isGroup = IsApp(row);
            var name = row.GetProperty("name").ToString();
            inspect.Content = isGroup ? expanded.Contains(name) ? "Collapse" : "Expand" : "Inspect";
            selectedText.Text = isGroup
                ? $"{name}   •   {row.GetProperty("count")} processes   •   Working sets may overlap; GPU shows the busiest member."
                : $"{name}   •   PID {row.GetProperty("pid")}   •   {row.GetProperty("path")}";
            ToolTipService.SetToolTip(selectedText, selectedText.Text);
        }
        void Show()
        {
            if (resetting || sort.SelectedIndex < 0 || sort.SelectedIndex >= criteria.Length || columns.SelectedIndex < 0) return;
            var key = criteria[sort.SelectedIndex].key;
            var fields = layouts[columns.SelectedIndex];
            visibleKeys = ["name", Grouped() ? "count" : "pid", ..fields];
            if (!visibleKeys.Contains(key)) visibleKeys[^1] = key;
            for (int i = 0; i < headers.Length; i++)
            {
                var field = visibleKeys[i];
                string name = TaskMetrics.First(m => m.key == field).label;
                headers[i].Content = name + (field == key ? descending ? " ↓" : " ↑" : "");
                ToolTipService.SetToolTip(headers[i], $"Sort by {name}");
            }
            order.Content = key is "name" or "engine"
                ? descending ? "↓ Z to A" : "↑ A to Z"
                : descending ? "↓ Highest first" : "↑ Lowest first";
            if (shown.ValueKind != JsonValueKind.Object) return;
            string query = filter.Text.Trim();
            bool Matches(JsonElement t)
            {
                bool named = MatchesName(t, query, exact.IsChecked == true);
                if (!named && (exact.IsChecked == true || IsApp(t) || !(t.GetProperty("pid").ToString().Contains(query, StringComparison.Ordinal) ||
                    t.GetProperty("path").ToString().Contains(query, StringComparison.OrdinalIgnoreCase) ||
                    t.GetProperty("engine").ToString().Contains(query, StringComparison.OrdinalIgnoreCase)))) return false;
                if ((scopedPid.HasValue && t.GetProperty("pid").GetUInt32() != scopedPid) ||
                    (scopedStart.HasValue && t.GetProperty("started").GetUInt64() != scopedStart) ||
                    (scopedSession.HasValue && Reading(t.GetProperty("session")) != scopedSession)) return false;
                return active.SelectedIndex switch
                {
                    1 => Reading(t.GetProperty("cpu")) >= 1,
                    2 => Reading(t.GetProperty("gpu")) > 0,
                    3 => Reading(t.GetProperty("io")) >= 1048576,
                    4 => Reading(t.GetProperty("ram")) >= 1073741824,
                    _ => true
                };
            }
            IOrderedEnumerable<JsonElement> Sort(IEnumerable<JsonElement> source)
            {
                var ranked = source.OrderBy(t => t.GetProperty(key).ValueKind == JsonValueKind.Null);
                if (key is "name" or "engine")
                    return descending ? ranked.ThenByDescending(t => t.GetProperty(key).ToString(), StringComparer.OrdinalIgnoreCase)
                        : ranked.ThenBy(t => t.GetProperty(key).ToString(), StringComparer.OrdinalIgnoreCase);
                return ranked.ThenBy(t => (descending ? -1 : 1) * Reading(t.GetProperty(key)))
                    .ThenBy(t => t.GetProperty("name").ToString()).ThenBy(t => t.GetProperty("pid").GetUInt32());
            }
            var matches = Sort(shown.GetProperty(Grouped() ? "apps" : "tasks").EnumerateArray().Where(Matches)).ToArray();
            if (Grouped() && expanded.Count > 0)
            {
                var members = shown.GetProperty("tasks").EnumerateArray().ToLookup(t => t.GetProperty("name").ToString(), StringComparer.OrdinalIgnoreCase);
                var all = new List<JsonElement>();
                foreach (var item in matches)
                {
                    all.Add(item);
                    var name = item.GetProperty("name").ToString();
                    if (expanded.Contains(name)) all.AddRange(Sort(members[name]));
                }
                rows = all.ToArray();
            }
            else rows = matches;
            count.Text = $"{matches.Length:N0} {(Grouped() ? "apps" : "processes")}    •    {Stamp(shown.GetProperty("sample").GetProperty("at"))}    •    {(freeze.IsChecked == true ? "Frozen" : "Activate a row to inspect or expand. Right-click for actions.")}";
            if (scopedPid is uint filteredPid) count.Text += $"    •    PID {filteredPid}";
            if (scopedSession is uint session) count.Text += $"    •    Session {session}";
            painting = true;
            try
            {
                int visible = rows.Length == 1 || (selected is null && rows.Length > 0)
                    ? 0 : Array.FindIndex(rows, row => Identity(row) == selected);
                table.UpdateRows(rows.Length, i =>
                {
                    var r = rows[i];
                    string name = r.GetProperty("name").ToString();
                    var app = IsApp(r);
                    string prefix = app ? expanded.Contains(name) ? "▾  " : "▸  " : Grouped() ? "      " : "";
                    string pid = app ? $"×{r.GetProperty("count")}" : r.GetProperty("pid").ToString();
                    var values = visibleKeys.Skip(2).Select(k => Metric(r, k)).ToArray();
                    string description = $"{name}  •  {(app ? "Processes" : "PID")} {pid}  •  " +
                        string.Join("   ", values.Select((v, j) => $"{headers[j + 2].Content} {v}"));
                    return new ProcessLine(prefix + name, pid, values[0], values[1], values[2], values[3], values[4], description);
                }, visible);
            }
            finally { painting = false; }
            Select();
        }
        void Find(string name, uint? pid, uint? session, ulong? start)
        {
            resetting = true;
            try
            {
                selected = null;
                group.IsChecked = freeze.IsChecked = false;
                SetCriteria();
                scopedPid = pid;
                scopedSession = session;
                scopedStart = start;
                active.SelectedIndex = 0;
                filter.Text = name;
                exact.IsChecked = name.Length != 0;
            }
            finally { resetting = false; }
            shown = _current;
            Show();
            GoTo(1);
        }
        Task ActivateRow(JsonElement row)
        {
            if (!IsApp(row)) return InspectFile(row);
            string name = row.GetProperty("name").ToString();
            selected = Identity(row);
            if (!expanded.Add(name)) expanded.Remove(name);
            Show();
            return Task.CompletedTask;
        }
        MenuFlyout? Menu(int i)
        {
            if (i < 0 || i >= rows.Length) return null;
            var row = rows[i];
            string name = row.GetProperty("name").ToString();
            var snapshot = shown;
            var flyout = new MenuFlyout();
            flyout.Opened += (_, _) => menuOpen = true;
            flyout.Closed += (_, _) => menuOpen = false;
            if (IsApp(row)) MenuAction(flyout, expanded.Contains(name) ? "Collapse group" : "Expand group", () => ActivateRow(row));
            else
            {
                MenuAction(flyout, "Inspect process", () => InspectFile(row));
                if (row.GetProperty("path").GetString() is { Length: > 0 } path)
                {
                    MenuAction(flyout, "Open file location", () => PulseAction(() => OpenLocation(row)));
                    MenuAction(flyout, "Copy file path", () => CopyValue(path));
                }
                MenuAction(flyout, "Copy PID", () => CopyValue(row.GetProperty("pid").ToString()));
            }
            MenuAction(flyout, "Show only this app", () => { Find(name, null, null, null); return Task.CompletedTask; });
            MenuAction(flyout, "View app history", () => { showApp(name); return Task.CompletedTask; });
            MenuAction(flyout, "Copy app name", () => CopyValue(name));
            if (IsApp(row)) MenuAction(flyout, "Choose one process to end…", () => ChooseJob(name, snapshot));
            else
            {
                string? exited = LiveTask(row).ValueKind == JsonValueKind.Object ? null : "This process has exited or changed.";
                MenuAction(flyout, "Keep awake until exit…", () => PulseAction(() => RunJob(row, "awake")),
                    exited ?? row.GetProperty("awake_reason").GetString());
                MenuAction(flyout, "End task…", () => PulseAction(() => RunJob(row, "end")),
                    exited ?? row.GetProperty("end_reason").GetString());
            }
            return flyout;
        }
        void Reset()
        {
            scopedPid = scopedSession = null;
            scopedStart = null;
            exact.IsChecked = false;
            active.SelectedIndex = 0;
            filter.Text = "";
            Show();
        }
        BindMenu(list, Menu);
        BindSearch(list, filter, Reset);
        menu.Click += (_, _) => Menu(list.SelectedIndex)?.ShowAt(menu);
        inspect.Click += async (_, _) =>
        {
            if (list.SelectedIndex >= 0) await GuardAsync(() => ActivateRow(rows[list.SelectedIndex]));
        };
        list.ItemClick += async (_, args) =>
        {
            int index = list.Items.IndexOf(args.ClickedItem);
            if (index < 0 || index >= rows.Length) return;
            list.SelectedIndex = index;
            var row = rows[index];
            await GuardAsync(() => ActivateRow(row));
        };
        list.SelectionChanged += (_, _) => Select();
        list.KeyDown += async (_, args) =>
        {
            if (Grouped() && list.SelectedIndex >= 0 && args.Key is VirtualKey.Left or VirtualKey.Right)
            {
                args.Handled = true;
                int i = list.SelectedIndex;
                var row = rows[i];
                if (IsApp(row))
                {
                    bool open = expanded.Contains(row.GetProperty("name").ToString());
                    if (open == (args.Key == VirtualKey.Left)) await GuardAsync(() => ActivateRow(row));
                    else if (open && i + 1 < rows.Length) list.SelectedIndex = i + 1;
                }
                else if (args.Key == VirtualKey.Left)
                {
                    while (i > 0 && !IsApp(rows[i])) i--;
                    list.SelectedIndex = i;
                }
                if (list.SelectedIndex >= 0) list.ScrollIntoView(list.SelectedItem);
            }
        };
        for (int i = 0; i < headers.Length; i++)
        {
            var index = i;
            headers[index].Click += (_, _) =>
            {
                if (index >= visibleKeys.Length) return;
                var key = visibleKeys[index];
                int next = Array.FindIndex(criteria, m => m.key == key);
                if (next < 0) return;
                descending = next == sort.SelectedIndex ? !descending : key is not ("name" or "engine");
                sort.SelectedIndex = next;
                Show();
            };
        }
        filter.TextChanged += (_, _) => Show();
        filter.KeyDown += (_, args) => { if (args.Key == VirtualKey.Escape) Reset(); };
        clear.Click += (_, _) => Reset();
        group.Click += (_, _) =>
        {
            scopedPid = scopedSession = null;
            scopedStart = null;
            selected = null;
            if (Grouped()) columns.SelectedIndex = 0;
            SetCriteria();
            Show();
        };
        order.Click += (_, _) => { descending = !descending; Show(); };
        active.SelectionChanged += (_, _) => Show();
        exact.Click += (_, _) => Show();
        sort.SelectionChanged += (_, _) => Show();
        columns.SelectionChanged += (_, _) =>
        {
            if (columns.SelectedIndex < 0) return;
            if (columns.SelectedIndex != 0) group.IsChecked = false;
            SetCriteria(layouts[columns.SelectedIndex][0]);
            Show();
        };
        freeze.Click += (_, _) => { shown = _current; Show(); };
        var filters = Across(filter, columns, sort, active);
        filters.ColumnDefinitions[0].Width = new GridLength(1.35, GridUnitType.Star);
        var tools = PulsePanel(filters, Across(group, freeze, exact, order, clear), Row(_releaseRequest, _powerTarget, new StackPanel()), count);
        var footer = Row(inspect, selectedText, menu);
        var body = new Grid { RowSpacing = 8 };
        body.RowDefinitions.Add(new RowDefinition());
        body.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        Grid.SetRow(footer, 1);
        body.Children.Add(table);
        body.Children.Add(footer);
        Show();
        return (WithTools(tools, body), data =>
        {
            if ((menuOpen || freeze.IsChecked == true) && shown.ValueKind == JsonValueKind.Object) return;
            shown = data;
            Show();
        }, Find);
    }
}
