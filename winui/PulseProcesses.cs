using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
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
        BuildProcesses(Action<string> showApp, bool details = false)
    {
        var filter = new TextBox { PlaceholderText = "Search by name, PID, engine or path" };
        var search = SearchField(details ? PageId.Details : PageId.Processes, filter, "Find a process");
        var columns = Choices("Columns", "Resources", "CPU", "Memory", "I/O", "Graphics", "Details", "Sessions");
        columns.Header = null;
        AutomationProperties.SetName(columns, "Columns");
        columns.Width = 132;
        if (details) columns.SelectedIndex = 5;
        var criteria = TaskMetrics.Where(m => m.key != "count").ToArray();
        var sort = Choices("Sort by", criteria.Select(m => m.label).ToArray());
        var active = Choices("Activity", "All", "CPU ≥1%", "Using GPU", "I/O ≥1 MiB/s", "RAM ≥1 GiB");
        var group = new ToggleButton { Content = Actions(new FontIcon { Glyph = "\uE8A9", FontSize = 14 },
            new TextBlock { Text = "Group by app" }) };
        AutomationProperties.SetName(group, "Group by app");
        var collapse = new Button { Content = "Collapse all", Style = StyleFor("SubtleButtonStyle"), Visibility = Visibility.Collapsed };
        var freeze = new ToggleButton { Content = "Freeze list" };
        var refine = new ToggleButton { Content = Line(new FontIcon { Glyph = "\uE71C", FontSize = 14 }, new TextBlock { Text = "Filters" }) };
        AutomationProperties.SetName(refine, "Filters");
        var exact = new CheckBox { Content = "Exact name" };
        var order = new Button { Content = "↓ Highest first" };
        var count = Hint("Waiting for a process sample…");
        var table = new ProcessTable();
        var list = table.Rows;
        var headers = table.Headers.ToArray();
        var selectedText = NoteLine("");
        var inspect = new Button { Content = "Inspect", IsEnabled = false };
        var menu = IconButton("\uE712", "Process actions");
        menu.IsEnabled = false;
        var expanded = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        Dictionary<string, int>? heldOrder = null;
        JsonElement shown = default;
        JsonElement[] rows = [];
        string? selected = null, inspectedId = null;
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
        var clear = new Button { Content = "Clear filters", Style = StyleFor("SubtleButtonStyle"), Visibility = Visibility.Collapsed };
        collapse.Click += (_, _) =>
        {
            if (list.SelectedIndex >= 0 && list.SelectedIndex < rows.Length)
            {
                int index = list.SelectedIndex;
                while (index > 0 && !IsApp(rows[index])) index--;
                selected = Identity(rows[index]);
            }
            expanded.Clear();
            Show();
            if (list.SelectedItem != null) list.ScrollIntoView(list.SelectedItem);
        };
        clear.Click += (_, _) => Reset();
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
                string name = field switch
                {
                    "name" when Grouped() => "Application",
                    "count" => "Count",
                    _ => TaskMetrics.First(m => m.key == field).label
                };
                headers[i].Content = name + (field == key ? descending ? " ↓" : " ↑" : "");
                headers[i].Foreground = field switch
                {
                    "cpu" or "kernel" or "avg_cpu" or "cpu_ms" => Ink.Cpu,
                    "ram" or "commit" or "private" or "peak" => Ink.Memory,
                    "gpu" or "avg_gpu" or "dedicated" or "shared" => Ink.Gpu,
                    "io" or "read_rate" or "write_rate" or "read" or "written" => Ink.Disk,
                    _ => Ink.Muted
                };
                bool sortable = criteria.Any(c => c.key == field);
                headers[i].IsEnabled = sortable;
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
            // Updating values should not move the row under a user inspecting a process or group.
            if (!table.IsInspecting && (!Grouped() || expanded.Count == 0)) heldOrder = null;
            IEnumerable<JsonElement> Ordered(IEnumerable<JsonElement> items)
            {
                var ranked = Sort(items);
                return heldOrder == null ? ranked : ranked.OrderBy(t => heldOrder.GetValueOrDefault(Identity(t), int.MaxValue));
            }
            var matches = Ordered(shown.GetProperty(Grouped() ? "apps" : "tasks").EnumerateArray().Where(Matches)).ToArray();
            if (Grouped() && expanded.Count > 0)
            {
                var members = shown.GetProperty("tasks").EnumerateArray().ToLookup(t => t.GetProperty("name").ToString(), StringComparer.OrdinalIgnoreCase);
                var all = new List<JsonElement>();
                foreach (var item in matches)
                {
                    all.Add(item);
                    var name = item.GetProperty("name").ToString();
                    if (expanded.Contains(name)) all.AddRange(Ordered(members[name]));
                }
                rows = all.ToArray();
            }
            else rows = matches;
            if (table.IsInspecting || (Grouped() && expanded.Count > 0)) HoldOrder();
            filter.PlaceholderText = Grouped() ? "Search by app name" : "Search by name, PID, engine or path";
            collapse.Visibility = ShowIf(Grouped() && rows.Length > matches.Length);
            string totals = Grouped() ? $"{matches.Length:N0} apps   •   {matches.Sum(t => t.GetProperty("count").GetInt32()):N0} processes"
                : matches.Length == 1 ? "1 process" : $"{matches.Length:N0} processes";
            count.Text = totals;
            if (freeze.IsChecked == true) count.Text += $"    •    Frozen at {Stamp(shown.GetProperty("sample").GetProperty("at"))}";
            if (scopedPid is uint filteredPid) count.Text += $"    •    PID {filteredPid}";
            if (scopedSession is uint session) count.Text += $"    •    Session {session}";
            clear.Visibility = ShowIf(query.Length > 0 || active.SelectedIndex > 0 || exact.IsChecked == true ||
                scopedPid.HasValue || scopedSession.HasValue);
            painting = true;
            try
            {
                int visible = rows.Length == 1 || (selected is null && rows.Length > 0)
                    ? 0 : Array.FindIndex(rows, row => Identity(row) == selected);
                var physical = Reading(shown.GetProperty("hardware").GetProperty("physical"));
                table.UpdateRows(rows.Length, i =>
                {
                    var r = rows[i];
                    string name = r.GetProperty("name").ToString();
                    var app = IsApp(r);
                    var kind = app ? expanded.Contains(name) ? RowKind.ExpandedApp : RowKind.App
                        : Grouped() ? RowKind.Member : RowKind.Plain;
                    string pid = r.GetProperty(app ? "count" : "pid").ToString();
                    var values = visibleKeys.Skip(2).Select(k => Metric(r, k)).ToArray();
                    string context = kind switch
                    {
                        RowKind.App => "Collapsed app",
                        RowKind.ExpandedApp => "Expanded app",
                        RowKind.Member => "Child process",
                        _ => "Process"
                    };
                    string description = $"{context}: {name}  •  {(app ? "Processes" : "PID")} {pid}  •  " +
                        string.Join("   ", values.Select((v, j) => $"{headers[j + 2].Content} {v}"));
                    double cpu = visibleKeys[2] == "cpu" ? Math.Clamp((Reading(r.GetProperty("cpu")) ?? 0) / 100, 0, 1) : 0;
                    double memory = visibleKeys[3] == "ram" && physical > 0
                        ? Math.Clamp((Reading(r.GetProperty("ram")) / physical) ?? 0, 0, 1) : 0;
                    string title = kind == RowKind.Member ? $"PID {pid}   •   {r.GetProperty("state")}" : name;
                    return new ProcessLine(title, kind == RowKind.Member ? "" : pid,
                        values[0], values[1], values[2], values[3], values[4], description, kind, cpu, memory);
                }, visible);
            }
            finally { painting = false; }
            Select();
        }
        void HoldOrder()
        {
            heldOrder ??= [];
            for (int i = 0; i < rows.Length; i++) heldOrder[Identity(rows[i])] = i;
        }
        async void Find(string name, uint? pid, uint? session, ulong? start)
        {
            table.CloseDetails(restoreFocus: false);
            bool inspectTarget = name.Length > 0 && pid.HasValue && start.HasValue;
            resetting = true;
            try
            {
                selected = null;
                heldOrder = null;
                group.IsChecked = freeze.IsChecked = false;
                SetCriteria();
                scopedPid = inspectTarget ? null : pid;
                scopedSession = session;
                scopedStart = inspectTarget ? null : start;
                active.SelectedIndex = 0;
                filter.Text = inspectTarget ? "" : name;
                exact.IsChecked = filter.Text.Length != 0;
            }
            finally { resetting = false; }
            shown = _current;
            GoTo(details ? PageId.Details : PageId.Processes);
            if (!inspectTarget) return;
            int index = Array.FindIndex(rows, r => r.GetProperty("pid").GetUInt32() == pid &&
                r.GetProperty("started").GetUInt64() == start && MatchesName(r, name, true));
            if (index < 0)
            {
                Notify("That process has exited or changed. Choose another process.", InfoBarSeverity.Warning);
                return;
            }
            list.SelectedIndex = index;
            list.ScrollIntoView(list.SelectedItem);
            await GuardAsync(() => ActivateRow(rows[index]));
        }
        Task ActivateRow(JsonElement row)
        {
            if (!IsApp(row))
            {
                if (table.IsInspecting && inspectedId == Identity(row)) return Task.CompletedTask;
                inspectedId = Identity(row);
                HoldOrder();
                return InspectFile(table, row);
            }
            table.CloseDetails(restoreFocus: false);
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
                MenuAction(flyout, "Inspect process", () => ActivateRow(row));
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
            table.CloseDetails(restoreFocus: false);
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
        list.SelectionChanged += async (_, _) =>
        {
            if (painting) return;
            Select();
            int index = list.SelectedIndex;
            if (!table.IsInspecting || index < 0 || index >= rows.Length) return;
            if (IsApp(rows[index])) table.CloseDetails(restoreFocus: false);
            else await GuardAsync(() => ActivateRow(rows[index]));
        };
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
                heldOrder = null;
                int next = Array.FindIndex(criteria, m => m.key == key);
                if (next < 0) return;
                descending = next == sort.SelectedIndex ? !descending : key is not ("name" or "engine");
                sort.SelectedIndex = next;
                Show();
            };
        }
        filter.TextChanged += (_, _) =>
        {
            if (resetting) return;
            if (filter.FocusState != FocusState.Unfocused)
            {
                table.CloseDetails(restoreFocus: false);
                scopedPid = scopedSession = null;
                scopedStart = null;
            }
            Show();
        };
        filter.KeyDown += (_, args) => { if (args.Key == VirtualKey.Escape) Reset(); };
        group.Click += (_, _) =>
        {
            table.CloseDetails(restoreFocus: false);
            scopedPid = scopedSession = null;
            scopedStart = null;
            selected = null;
            if (Grouped()) columns.SelectedIndex = 0;
            SetCriteria();
            Show();
        };
        order.Click += (_, _) => { heldOrder = null; descending = !descending; Show(); };
        active.SelectionChanged += (_, _) => Show();
        exact.Click += (_, _) => Show();
        sort.SelectionChanged += (_, _) => { heldOrder = null; Show(); };
        columns.SelectionChanged += (_, _) =>
        {
            if (columns.SelectedIndex < 0) return;
            if (columns.SelectedIndex != 0) group.IsChecked = false;
            SetCriteria(layouts[columns.SelectedIndex][0]);
            Show();
        };
        freeze.Click += (_, _) => { shown = _current; Show(); };
        var filters = ResponsivePair(search, Actions(columns, group, freeze, refine), 690);
        var options = Across(Field(sort), Field(active), exact, order);
        options.Visibility = Visibility.Collapsed;
        order.VerticalAlignment = exact.VerticalAlignment = VerticalAlignment.Bottom;
        refine.Click += (_, _) => options.Visibility = ShowIf(refine.IsChecked == true);
        count.VerticalAlignment = VerticalAlignment.Center;
        selectedText.VerticalAlignment = VerticalAlignment.Center;
        selectedText.Foreground = Ink.Muted;
        selectedText.FontSize = 13;
        var tools = PulsePanel(Toolbar(filters, options), Row(count, selectedText, Actions(collapse, clear, inspect, menu)));
        tools.Spacing = 6;
        if (!details)
        {
            _powerTools = Row(_releaseRequest, _powerTarget, new Grid());
            tools.Children.Add(_powerTools);
        }
        Show();
        return (WithTools(tools, table), data =>
        {
            if ((menuOpen || freeze.IsChecked == true) && shown.ValueKind == JsonValueKind.Object) return;
            shown = data;
            Show();
        }, Find);
    }
}
