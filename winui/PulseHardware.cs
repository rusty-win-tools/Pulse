using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private static void Tile(StackPanel cards, string title, string text) =>
        cards.Children.Add(Card(PulsePanel(Heading(title), Note(text))));

    private static void PairedRates(StackPanel cards, JsonElement hw, string key, int start, string first, string second)
    {
        var a = Series(hw, key, start);
        var b = Series(hw, key, start + 1);
        double peak = a.Concat(b).Max() ?? 0;
        cards.Children.Add(Across(Card(Trace(first, a, "rate", peak)), Card(Trace(second, b, "rate", peak))));
    }

    private void InventoryDetails(StackPanel cards, string title, params string[] groups)
    {
        var records = ProviderRows("inventory").Where(r => groups.Contains(r.GetProperty("state").ToString())).ToArray();
        if (records.Length == 0) return;
        var body = PulsePanel(Heading(title));
        foreach (var item in records) body.Children.Add(Note($"{item.GetProperty("name")}   •   {item.GetProperty("body")}"));
        cards.Children.Add(Card(body));
    }

    private (FrameworkElement content, Action<JsonElement> update, Action<int, string?> select, Func<Task> tick) BuildDevices()
    {
        var section = Choices("Resource", "Processor", "Memory", "Storage", "Graphics", "Network", "Power");
        var target = Choices("Device");
        var mode = Choices("View");
        var volumes = new CheckBox { Content = "Read local volumes" };
        var addresses = new CheckBox { Content = "Show IP addresses" };
        var at = Note("");
        var cards = PulsePanel(Note("Waiting for a sample…"));
        var scroll = new ScrollViewer { Content = cards };
        JsonElement latest = default;
        JsonElement[] mounted = [];
        DateTime lastVolumes = DateTime.MinValue;
        (string key, string name)[] targets = [];
        int previous = -1;
        bool drawing = false, refreshingVolumes = false;
        string? engine = null;
        var job = Note("");
        var off = ActionButton("Turn off", ReleaseJob);
        var choose = ActionButton("Choose process", () =>
        {
            _openProcesses?.Invoke("", null, null, null);
            return Task.CompletedTask;
        });
        var power = Row(choose, job, off);
        _updatePowerPanel = name =>
        {
            job.Text = name == null ? "Keep awake is off. Choose an individual running job." :
                $"{name}   •   Preventing idle sleep until exit or dashboard close.";
            off.Visibility = ShowIf(name != null);
            choose.Visibility = ShowIf(name == null);
        };
        CancellationTokenSource? waiting = null;
        var cancel = new Button { Content = "Stop waiting", Visibility = Visibility.Collapsed };
        cancel.Click += (_, _) => waiting?.Cancel();
        var read = ActionButton("Read hardware inventory", () => PulseAction(async () =>
        {
            using var stop = new CancellationTokenSource();
            waiting = stop;
            cancel.Visibility = Visibility.Visible;
            try
            {
                Show();
                await ReadProvider("inventory", stop.Token);
                if (ProviderRows("inventory").Length == 0)
                    Notify("Windows returned no accessible hardware inventory. Live counters are independent.", InfoBarSeverity.Warning);
            }
            catch (OperationCanceledException) when (stop.IsCancellationRequested)
            {
                Notify("Stopped waiting. Read again to retrieve the provider’s result.");
            }
            finally
            {
                cancel.Visibility = Visibility.Collapsed;
                waiting = null;
                Show();
            }
        }));
        ToolTipService.SetToolTip(read, "Use the local read-only Windows hardware query. Refreshes device information on all hardware pages.");
        ToolTipService.SetToolTip(volumes, "Read mounted local fixed volumes now and about every 15 seconds while viewing storage.");
        void SetTarget(string heading, (string key, string name)[] items)
        {
            target.Header = heading;
            target.Visibility = ShowIf(items.Length > 0);
            if (targets.SequenceEqual(items)) return;
            var key = target.SelectedIndex >= 0 && target.SelectedIndex < targets.Length ? targets[target.SelectedIndex].key : "";
            targets = items;
            target.ItemsSource = targets.Select(t => t.name).ToArray();
            target.SelectedIndex = targets.Length == 0 ? -1 : Math.Max(0, Array.FindIndex(targets, t => t.key == key));
        }
        string Selected() => target.SelectedIndex >= 0 && target.SelectedIndex < targets.Length ? targets[target.SelectedIndex].key : "";
        void Focus(string key)
        {
            target.SelectedIndex = Math.Max(0, Array.FindIndex(targets, t => t.key == key));
            scroll.ChangeView(null, 0, null);
        }
        void Show()
        {
            int index = section.SelectedIndex;
            if (index < 0 || drawing) return;
            drawing = true;
            try
            {
                if (index != previous)
                {
                    previous = index;
                    engine = null;
                    SetTarget("", []);
                    string[] kinds = index switch
                    {
                        0 => ["Total", "User time", "Kernel time"],
                        2 => ["Performance", "Hardware"],
                        3 => ["Highlights", "All engines"],
                        4 => ["List", "Compare connected", "Compare all"],
                        _ => []
                    };
                    mode.ItemsSource = kinds;
                    mode.SelectedIndex = kinds.Length == 0 ? -1 : 0;
                    mode.Visibility = ShowIf(kinds.Length != 0);
                    addresses.Visibility = ShowIf(index == 4);
                    addresses.IsChecked = false;
                    volumes.Visibility = ShowIf(index == 2);
                    power.Visibility = ShowIf(index == 5);
                    scroll.ChangeView(null, 0, null);
                }
                if (latest.ValueKind != JsonValueKind.Object) return;
                var sample = latest.GetProperty("sample");
                var hw = latest.GetProperty("hardware");
                var inventory = ProviderRows("inventory");
                var info = _providers.TryGetValue("inventory", out var provider) ? $"Inventory at {provider.read:g}" : "Inventory not queried";
                at.Text = $"{(_pulseTimer.IsEnabled ? "Live" : "Paused")}   •   {Stamp(sample.GetProperty("at"))}   •   {(waiting != null ? "Reading hardware…" : info)}";
                cards.Children.Clear();
                switch (index)
                {
                    case 0:
                        SetTarget("Processor tiles", hw.GetProperty("physical_cores").GetArrayLength() > 0
                            ? [("logical", "Logical processors"), ("physical_cores", "Physical cores")]
                            : [("logical", "Logical processors")]);
                        Processor(cards, hw, Selected(), Math.Max(0, mode.SelectedIndex));
                        break;
                    case 1:
                        Memory(cards, hw, sample);
                        break;
                    case 2:
                        var disks = DiskKeys(hw, inventory);
                        SetTarget("Physical disk", [("", "All disks"), ..disks.Select(d => (d.id, $"Disk {d.key}"))]);
                        Storage(cards, hw, disks, Selected(), mode.SelectedIndex == 1, Focus,
                            volumes.IsChecked == true ? mounted : null, lastVolumes);
                        break;
                    case 3:
                        var boards = hw.GetProperty("boards").EnumerateArray().ToArray();
                        SetTarget("Adapter", [("", "All GPUs"), ..boards.Select((b, i) =>
                            (b.GetProperty("key").ToString(), $"GPU {i}   •   {b.GetProperty("name").GetString() ?? "Graphics adapter"}"))]);
                        Graphics(cards, hw, boards, Selected(), mode.SelectedIndex == 1, engine, id =>
                        {
                            engine = engine == id ? null : id;
                            Show();
                        });
                        break;
                    case 4:
                        var adapters = hw.GetProperty("adapters").EnumerateArray().ToArray();
                        SetTarget("Interface", [("", "All interfaces"), ..adapters.Select(a =>
                            (a.GetProperty("id").ToString(), a.GetProperty("name").ToString()))]);
                        Network(cards, hw, adapters, Selected(), mode.SelectedIndex, addresses.IsChecked == true, Focus);
                        break;
                    case 5:
                        Power(cards, hw);
                        break;
                }
                if (cards.Children.Count == 0) cards.Children.Add(Note("Windows did not return readings for this resource."));
                if (index != 4)
                {
                    var (metric, heading) = index switch
                    {
                        0 => ("cpu", "CPU leaders"),
                        1 => ("ram", "Largest working sets"),
                        2 => ("io", "Process I/O • includes non-disk activity"),
                        3 => ("gpu", "GPU leaders across adapters"),
                        _ => ("avg_cpu", "Sustained CPU demand • not watts")
                    };
                    cards.Children.Add(Card(PulsePanel(Heading(heading), ProcessLeaders(latest, metric, index == 5 ? 10 : 8))));
                }
            }
            finally { drawing = false; }
        }
        async Task RefreshVolumes()
        {
            if (refreshingVolumes || volumes.IsChecked != true || section.SelectedIndex != 2 ||
                DateTime.Now - lastVolumes < TimeSpan.FromSeconds(15)) return;
            refreshingVolumes = true;
            try
            {
                var result = await CallAsync(new { op = "volumes", requested = true });
                if (volumes.IsChecked != true || _pulseClosed) return;
                mounted = result.EnumerateArray().ToArray();
                lastVolumes = DateTime.Now;
                Show();
            }
            catch
            {
                volumes.IsChecked = false;
                Show();
                throw;
            }
            finally { refreshingVolumes = false; }
        }
        volumes.Click += async (_, _) =>
        {
            mounted = [];
            lastVolumes = DateTime.MinValue;
            Show();
            await GuardAsync(RefreshVolumes);
        };
        addresses.Click += (_, _) => Show();
        section.SelectionChanged += (_, _) => Show();
        target.SelectionChanged += (_, _) =>
        {
            if (drawing) return;
            engine = null;
            Show();
        };
        mode.SelectionChanged += (_, _) =>
        {
            if (drawing) return;
            engine = null;
            if (section.SelectedIndex == 4) target.SelectedIndex = 0;
            Show();
        };
        Show();
        var options = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        options.Children.Add(volumes);
        options.Children.Add(addresses);
        options.Children.Add(cancel);
        var tools = PulsePanel(Across(section, target, mode), Row(read, at, options), power);
        void Select(int index, string? id)
        {
            section.SelectedIndex = index;
            engine = null;
            if (index is 2 or 3 or 4 && targets.Length > 0) Focus(id ?? "");
            Show();
        }
        scroll.KeyDown += (_, args) =>
        {
            if (args.Key != Windows.System.VirtualKey.Escape) return;
            if (engine != null) { engine = null; Show(); }
            else if (section.SelectedIndex is 2 or 3 or 4 && targets.Length != 0) Focus("");
            scroll.ChangeView(null, 0, null);
            args.Handled = true;
        };
        return (WithTools(tools, scroll), data => { latest = data; Show(); }, Select, RefreshVolumes);
    }

    private void Processor(StackPanel cards, JsonElement hw, string topology, int mode)
    {
        bool physical = topology == "physical_cores";
        var rows = hw.GetProperty(physical ? "physical_cores" : "logical").EnumerateArray().ToArray();
        cards.Children.Add(Heading(hw.GetProperty("processor").ToString()));
        cards.Children.Add(Across(Card(Trace("CPU use", Series(hw, "cpu", 0))),
            Card(PulsePanel(Heading("Processor"),
                Note($"{Unit(hw.GetProperty("frequency"), " MHz")}   •   Utility {Unit(hw.GetProperty("utility"), "%")}\n" +
                    $"User {Unit(hw.GetProperty("user"), "%")}   •   Kernel {Unit(_current.GetProperty("sample").GetProperty("kernel"), "%")}\n" +
                    $"{_current.GetProperty("tasks").GetArrayLength()} processes   •   Up {SpanText(hw.GetProperty("uptime").GetDouble())}")))));
        cards.Children.Add(Note($"{rows.Length} {(physical ? "physical cores • average of sibling threads" : "logical processors")}   •   Last 60 readings"));
        if (mode > 0 && rows.All(r => Series(r.GetProperty("samples"), mode).LastOrDefault() == null))
            cards.Children.Add(Note("Windows did not provide a complete per-processor breakdown. Choose Total."));
        var tiles = rows.Select((r, i) =>
        {
            var values = Series(r.GetProperty("samples"), mode);
            var panel = PulsePanel(Trace($"{(physical ? "Core" : "LP")} {i}", values, height: 38));
            if (physical)
            {
                var threads = hw.GetProperty("logical");
                var ids = r.GetProperty("ids").EnumerateArray().Select(p =>
                {
                    int id = p.GetInt32();
                    if (id < 0 || id >= threads.GetArrayLength()) return $"LP {p}   N/A";
                    var history = threads[id].GetProperty("samples");
                    if (history.GetArrayLength() == 0) return $"LP {p}   N/A";
                    return $"LP {p}   {Unit(history[history.GetArrayLength() - 1][mode], "%")}";
                });
                panel.Children.Add(Note(string.Join("   ", ids)));
            }
            return Card(panel);
        });
        foreach (var line in tiles.Chunk(3)) cards.Children.Add(Across(line));
        Tile(cards, "Scheduler",
            $"Runnable threads {Unit(hw.GetProperty("queue"), "")}   •   Interrupts {Unit(hw.GetProperty("interrupts"), "/s")}   •   Context switches {Unit(hw.GetProperty("switches"), "/s")}\n" +
            $"Deferred calls {Unit(hw.GetProperty("dpc"), "%")}   •   Performance relative to nominal {Unit(hw.GetProperty("performance"), "%")}");
        InventoryDetails(cards, "Processor and system", "Processor", "Hardware");
    }

    private void Memory(StackPanel cards, JsonElement hw, JsonElement sample)
    {
        cards.Children.Add(Across(Card(Trace("Physical memory", Series(hw, "memory", 0))),
            Card(Trace("Commit load", Series(hw, "memory", 1)))));
        var physical = Reading(hw.GetProperty("physical"));
        var installed = Reading(hw.GetProperty("installed"));
        var standby = Reading(hw.GetProperty("standby"));
        var modified = Reading(hw.GetProperty("modified"));
        var free = Reading(hw.GetProperty("free"));
        var reserved = installed >= physical ? installed - physical : null;
        var composition = PulsePanel(Heading("Memory composition"),
            Note($"{Bytes(hw.GetProperty("available"))} available of {Size(physical)}   •   Installed {Size(installed)}   •   Hardware reserved {Size(reserved)}"));
        var used = physical - standby - modified - free;
        if (used >= 0)
        {
            var strip = new Grid { Height = 18, ColumnSpacing = 2 };
            var parts = new[] { ("In use", used), ("Modified", modified), ("Standby", standby), ("Free", free) };
            var brush = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["PreviewAccent"];
            foreach (var (name, amount) in parts)
            {
                int i = strip.Children.Count;
                strip.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(amount.GetValueOrDefault() / 1048576, GridUnitType.Star) });
                var part = new Border { Background = brush, Opacity = 1 - i * .23 };
                ToolTipService.SetToolTip(part, $"{name}: {Size(amount)}");
                Grid.SetColumn(part, i);
                strip.Children.Add(part);
            }
            composition.Children.Add(strip);
        }
        else composition.Children.Add(Meter("Physical memory used", sample.GetProperty("memory").GetDouble()));
        composition.Children.Add(Note($"In use {Size(used >= 0 ? used : null)}   •   Modified {Size(modified)}   •   Standby {Size(standby)}   •   Free {Size(free)}\n" +
            $"Cached {Size(standby + modified)}   •   Paging file {Unit(hw.GetProperty("paging"), "%")}   •   Page faults {Unit(hw.GetProperty("faults"), "/s")}"));
        cards.Children.Add(Card(composition));
        cards.Children.Add(Across(Card(Trace("Compressed", Series(hw, "memory", 2), "bytes")),
            Card(Trace("Pages in", Series(hw, "memory", 3), "/s")), Card(Trace("Pages out", Series(hw, "memory", 4), "/s"))));
        Tile(cards, "Memory allocation", string.Join("\n", hw.GetProperty("memory_stats").EnumerateArray().Select(p => $"{p[0]}   {p[1]}")));
        InventoryDetails(cards, "Memory modules and page files at scan", "Memory", "Page file");
    }

    private void Power(StackPanel cards, JsonElement hw)
    {
        var settings = hw.GetProperty("power").EnumerateArray().ToArray();
        bool Source(JsonElement p) => p[0].ToString() is "Power mode" or "Power source" or "Energy saver" or "Base power plan";
        string Details(IEnumerable<JsonElement> entries) => string.Join("\n", entries.Select(p => $"{p[0]}   {p[1]}"));
        Tile(cards, "Current power source and mode", Details(settings.Where(Source)));
        if (hw.GetProperty("battery").GetString() is string battery)
            cards.Children.Add(Card(PulsePanel(Heading(battery), Trace("Battery discharge", Series(hw, "power", 1), " W"))));
        if (Reading(hw.GetProperty("subtotal")) != null)
            cards.Children.Add(Card(Trace("CPU + discrete GPU subtotal • not wall power", Series(hw, "power", 0), " W")));
        var meters = hw.GetProperty("meters").EnumerateArray().ToArray();
        if (meters.Length == 0) cards.Children.Add(Note("No component meters reported by Windows or the graphics driver."));
        foreach (var pair in meters.Chunk(2))
            cards.Children.Add(Across(pair.Select(p => Card(PulsePanel(
                Trace(p[0].ToString(), p[2].EnumerateArray().Select(Reading), " W"),
                Note($"{p[1]}   •   Last hour {Unit(p[3], " Wh")}")))).ToArray()));
        cards.Children.Add(Note("Energy integrates adjacent recorded samples from the last hour and skips gaps. Overlapping sensors are not additive."));
        string[] names = ["CPU idle", "C1 time", "C2 time", "C3 time"];
        var sensors = hw.GetProperty("idle").EnumerateArray().Select((p, i) => $"{names[i]}   {Unit(p, "%")}").ToList();
        sensors.AddRange(hw.GetProperty("thermal").EnumerateArray().Select(p => $"ACPI {p[0]}   {Unit(p[1], " °C")}"));
        sensors.AddRange(hw.GetProperty("boards").EnumerateArray().Select((b, i) =>
            $"GPU {i}   •   Relative power {Unit(b.GetProperty("power"), "%")}   •   {Unit(b.GetProperty("temperature"), " °C")}   •   {Unit(b.GetProperty("voltage"), " mV")}"));
        Tile(cards, "Processor and thermal sensors",
            $"{Unit(hw.GetProperty("frequency"), " MHz")}   •   Performance {Unit(hw.GetProperty("performance"), "%")}\n" +
            string.Join("\n", sensors) + "\nACPI zones are not necessarily CPU sensors. Relative power is not watts.");
        Tile(cards, "Base plan settings", Details(settings.Where(p => !Source(p))) + "\nWindows power mode may override these defaults.");
        InventoryDetails(cards, "Battery at last scan", "Battery");
    }
}
