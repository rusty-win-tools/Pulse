using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private static Grid RatePair(JsonElement hw, string key, int start, string first, string second,
        double height, bool separate = false, bool stacked = false)
    {
        var a = Series(hw, key, start);
        var b = Series(hw, key, start + 1);
        double peak = a.Concat(b).Max() ?? 0;
        FrameworkElement Surface(FrameworkElement plot) => separate ? Card(plot) : plot;
        var inbound = Surface(Trace(first, a, "rate", peak, height: height, color: key == "network" ? Ink.Network : Ink.Disk));
        var outbound = Surface(Trace(second, b, "rate", peak, height: height, color: Ink.Gpu));
        return stacked ? StackedPair(inbound, outbound) : Across(inbound, outbound);
    }

    private void InventoryDetails(StackPanel cards, string title, params string[] groups)
    {
        var records = ProviderRows("inventory").Where(r => groups.Contains(r.GetProperty("state").ToString())).ToArray();
        if (records.Length == 0) return;
        var panel = PulsePanel(Heading(title));
        var facts = records.Where(r => !r.TryGetProperty("fields", out _))
            .Select(r => (r.GetProperty("name").ToString(), r.GetProperty("body").ToString())).ToArray();
        if (facts.Length > 0) panel.Children.Add(Metrics(facts, 4, 190));
        foreach (var group in records.Where(r => r.TryGetProperty("fields", out _)).GroupBy(r => r.GetProperty("state").ToString()))
        {
            string label = group.Key switch { "Memory" => "Slot", "Network" => "Interface", _ => group.Key };
            panel.Children.Add(PropertyTable(label, group.ToArray()));
        }
        cards.Children.Add(Card(panel));
    }

    private (FrameworkElement content, Action<JsonElement> update, Action<int, string?> select, Func<Task> tick) BuildDevices()
    {
        int section = -1;
        var target = new ComboBox { Width = 185, Visibility = Visibility.Collapsed };
        var volumes = new CheckBox { Content = "Read local volumes" };
        var addresses = new CheckBox { Content = "Show IP addresses" };
        var inactive = new CheckBox { Content = "Include inactive" };
        var at = Caption("");
        at.VerticalAlignment = VerticalAlignment.Center;
        var context = Hint("Waiting for a sample…");
        var cards = PulsePanel(Hint("Waiting for a sample…"));
        var details = PulsePanel();
        var footer = PulsePanel();
        var scroll = new ScrollViewer { Content = DashboardColumns(cards, details, footer) };
        JsonElement latest = default;
        JsonElement[] mounted = [];
        DateTime lastVolumes = DateTime.MinValue;
        (string key, string name)[] targets = [];
        int previous = -1;
        bool drawing = false, refreshingVolumes = false, allEngines = false;
        string? engine = null;
        int clientPage = 0;
        var job = Hint("");
        var off = ActionButton("Turn off", ReleaseJob);
        var choose = ActionButton("Choose process", () =>
        {
            _openProcesses?.Invoke("", null, null, null);
            return Task.CompletedTask;
        });
        var power = Card(StatusRow(choose, job, off));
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
        var read = new Button { Content = "Read hardware" };
        BindAction(read, () => PulseAction(async () =>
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
        AutomationProperties.SetName(read, "Read hardware inventory");
        ToolTipService.SetToolTip(read, "Use the local read-only Windows hardware query. Refreshes device information on all hardware pages.");
        ToolTipService.SetToolTip(volumes, "Read mounted local fixed volumes now and about every 15 seconds while viewing storage.");
        void SetTarget(string heading, (string key, string name)[] items)
        {
            AutomationProperties.SetName(target, heading);
            ToolTipService.SetToolTip(target, heading);
            target.Visibility = ShowIf(items.Length > 1);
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
            int index = section;
            if (index < 0 || drawing) return;
            drawing = true;
            try
            {
                if (index != previous)
                {
                    previous = index;
                    engine = null;
                    clientPage = 0;
                    SetTarget("", []);
                    allEngines = false;
                    volumes.Visibility = ShowIf(index == 2);
                    inactive.Visibility = addresses.Visibility = ShowIf(index == 4);
                    inactive.IsChecked = addresses.IsChecked = false;
                    scroll.ChangeView(null, 0, null);
                }
                if (latest.ValueKind != JsonValueKind.Object) return;
                var sample = latest.GetProperty("sample");
                var hw = latest.GetProperty("hardware");
                var inventory = ProviderRows("inventory");
                bool scanned = _providers.TryGetValue("inventory", out var provider);
                at.Text = waiting != null ? "Reading hardware…" : scanned ? $"Inventory at {provider.read:T}" : "";
                at.Visibility = ShowIf(at.Text.Length > 0);
                read.Content = scanned ? "Refresh hardware" : "Read hardware";
                read.Visibility = ShowIf(waiting == null);
                context.Visibility = ShowIf(index is 1 or 5);
                cards.Children.Clear();
                details.Children.Clear();
                footer.Children.Clear();
                footer.Visibility = ShowIf(index == 3);
                bool split = scroll.ActualWidth >= DashboardSplit;
                int limit = (int)Math.Clamp((scroll.ActualHeight - 350) / 34, 10, 32);
                double chartHeight = Math.Clamp(scroll.ActualHeight * .115, 68, 164);
                switch (index)
                {
                    case 1:
                        context.Text = $"{Bytes(hw.GetProperty("physical"))} total   •   {Bytes(hw.GetProperty("available"))} available";
                        Memory(cards, hw, sample, chartHeight);
                        InventoryDetails(details, "Memory hardware", "Memory", "Page file");
                        details.Children.Add(LeaderCard("Largest working sets", latest, "ram",
                            "Shared memory may count toward multiple working sets.", limit));
                        break;
                    case 2:
                        var disks = DiskKeys(hw, inventory);
                        SetTarget("Physical disk", [("", "All disks"), ..disks.Select(d => (d.id, $"Disk {d.key}"))]);
                        Storage(cards, details, hw, disks, Selected(), Focus,
                            volumes.IsChecked == true ? mounted : null, lastVolumes, chartHeight);
                        var leaders = details.Children.Count == 0 || !split ? details : cards;
                        leaders.Children.Add(LeaderCard("Process I/O", latest, "io", "Includes non-disk activity across all drives."));
                        break;
                    case 3:
                        var boards = hw.GetProperty("boards").EnumerateArray().ToArray();
                        context.Visibility = ShowIf(boards.Length <= 1);
                        context.Text = boards.Length == 0 ? "No graphics adapters reported" :
                            $"{hw.GetProperty("engines").GetArrayLength()} engines   •   {boards[0].GetProperty("clients").GetArrayLength()} processes";
                        SetTarget("Adapter", [("", "All GPUs"), ..boards.Select((b, i) =>
                            (b.GetProperty("key").ToString(), $"GPU {i}   •   {b.GetProperty("name").GetString() ?? "Graphics adapter"}"))]);
                        target.Visibility = ShowIf(boards.Length > 1);
                        Graphics(cards, details, footer, hw, boards, Selected(), engine, id =>
                        {
                            engine = engine == id ? null : id;
                            clientPage = 0;
                            Show();
                        }, clientPage, page => { clientPage = page; Show(); }, allEngines,
                            () => { allEngines = !allEngines; Show(); }, chartHeight,
                            scroll.ActualWidth >= 1920 && scroll.ActualHeight >= 1100);
                        if (Selected().Length == 0 && boards.Length != 1)
                            details.Children.Add(LeaderCard("GPU leaders across adapters", latest, "gpu",
                                boards.Length > 1 ? "Choose a GPU to inspect its processes and memory use." : null));
                        break;
                    case 4:
                        var adapters = hw.GetProperty("adapters").EnumerateArray().ToArray();
                        SetTarget("Interface", [("", "All interfaces"), ..adapters.Select(a =>
                            (a.GetProperty("id").ToString(), a.GetProperty("name").ToString()))]);
                        Network(cards, details, hw, adapters, Selected(), inactive.IsChecked == true,
                            addresses.IsChecked == true, Focus, split ? Math.Clamp(scroll.ActualHeight * .17, 96, 248) : chartHeight, split);
                        InventoryDetails(split ? cards : details, "Network adapters at last scan", "Network");
                        break;
                    case 5:
                        context.Text = "Power sources and component readings";
                        cards.Children.Add(power);
                        Power(cards, details, hw, chartHeight);
                        details.Children.Add(LeaderCard("Sustained CPU demand", latest, "avg_cpu",
                            "Averages cover up to 60 observations. CPU activity is not a power measurement.", Math.Clamp(limit - 5, 10, 25)));
                        break;
                }
                if (cards.Children.Count == 0)
                    cards.Children.Add(EmptyState("\uE9D9", "No readings available", "Windows did not return readings for this resource."));
            }
            finally { drawing = false; }
        }
        async Task RefreshVolumes()
        {
            if (refreshingVolumes || volumes.IsChecked != true || section != 2 ||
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
        inactive.Click += (_, _) => Show();
        target.SelectionChanged += (_, _) =>
        {
            if (drawing) return;
            engine = null;
            clientPage = 0;
            scroll.ChangeView(null, 0, null, true);
            Show();
        };
        var tools = Toolbar(ResponsivePair(Actions(context, target, volumes, inactive, addresses), Actions(at, read, cancel), 820));
        void Select(int index, string? id)
        {
            section = index;
            engine = null;
            Show();
            if (index is 2 or 3 or 4 && targets.Length > 0) Focus(id ?? "");
        }
        bool BackToList()
        {
            if (engine != null) { engine = null; clientPage = 0; Show(); }
            else if (Selected().Length > 0 && target.Visibility == Visibility.Visible) Focus("");
            else return false;
            scroll.ChangeView(null, 0, null, true);
            return true;
        }
        backInDevice = BackToList;
        scroll.SizeChanged += (_, _) => Show();
        scroll.KeyDown += (_, args) =>
        {
            if (args.Key == Windows.System.VirtualKey.Escape) args.Handled = BackToList();
        };
        return (WithTools(tools, scroll), data => { latest = data; Show(); }, Select, RefreshVolumes);
    }

    private static void Memory(StackPanel cards, JsonElement hw, JsonElement sample, double chartHeight)
    {
        cards.Children.Add(Across(Card(Trace("Physical memory", Series(hw, "memory", 0), height: chartHeight, color: Ink.Memory)),
            Card(Trace("Commit load", Series(hw, "memory", 1), height: chartHeight, color: Ink.Gpu))));
        var physical = Reading(hw.GetProperty("physical"));
        var installed = Reading(hw.GetProperty("installed"));
        var standby = Reading(hw.GetProperty("standby"));
        var modified = Reading(hw.GetProperty("modified"));
        var free = Reading(hw.GetProperty("free"));
        var reserved = installed >= physical ? installed - physical : null;
        var composition = PulsePanel(Row(Heading("Memory composition"), new Grid(),
            Hint($"{Bytes(hw.GetProperty("available"))} available of {Size(physical)}")));
        var used = physical - standby - modified - free;
        var parts = new[] { ("In use", used >= 0 ? used : null), ("Modified", modified), ("Standby", standby), ("Free", free) };
        var colors = new[] { Ink.Memory, Ink.Disk, Ink.Gpu, Ink.Cpu };
        if (used >= 0 && physical > 0)
        {
            var strip = new Grid { Height = 14, ColumnSpacing = 2 };
            foreach (var (name, amount) in parts)
            {
                int i = strip.Children.Count;
                strip.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(amount.GetValueOrDefault() / 1048576, GridUnitType.Star) });
                var part = new Border { Background = colors[i], CornerRadius = new CornerRadius(3) };
                ToolTipService.SetToolTip(part, $"{name}: {Size(amount)}");
                Grid.SetColumn(part, i);
                strip.Children.Add(part);
            }
            composition.Children.Add(strip);
        }
        else composition.Children.Add(Meter("Physical memory used", sample.GetProperty("memory").GetDouble(), Ink.Memory));
        composition.Children.Add(Across(parts.Select((p, i) => Stat(p.Item1, Size(p.Item2), colors[i])).ToArray()));
        cards.Children.Add(Card(composition));
        var stats = hw.GetProperty("memory_stats").EnumerateArray().Select(p => (name: p[0].ToString(), value: p[1].ToString())).ToLookup(p =>
            p.name switch
            {
                "In use + modified" or "Available" or "Physical total" => "physical",
                "Committed" or "Commit limit" or "Commit remaining" or "Peak commit" => "commit",
                _ => "kernel"
            });
        cards.Children.Add(Heading("Memory allocation"));
        cards.Children.Add(AdaptiveTiles([
            Card(FactGroup("Physical memory", Ink.Memory, [
                .. stats["physical"], ("Installed", Size(installed)), ("Hardware reserved", Size(reserved))])),
            Card(FactGroup("Commit", Ink.Gpu, [
                .. stats["commit"], ("Paging file", Unit(hw.GetProperty("paging"), "%"))])),
            Card(FactGroup("System", Ink.Cpu, [
                ("Cached", Size(standby + modified)), .. stats["kernel"], ("Page faults", Unit(hw.GetProperty("faults"), "/s"))]))
        ], 280, 3));
        cards.Children.Add(AdaptiveTiles([
            Card(Trace("Compressed", Series(hw, "memory", 2), "bytes", color: Ink.Memory)),
            Card(Trace("Pages in", Series(hw, "memory", 3), "/s", color: Ink.Gpu)),
            Card(Trace("Pages out", Series(hw, "memory", 4), "/s", color: Ink.Disk))
        ], 230, 3));
    }

    private void Power(StackPanel cards, StackPanel details, JsonElement hw, double height)
    {
        var settings = hw.GetProperty("power").EnumerateArray().ToArray();
        bool Source(JsonElement p) => p[0].ToString() is "Power mode" or "Power source" or "Energy saver" or "Base power plan" or "Time remaining";
        cards.Children.Add(AdaptiveTiles(settings.Where(Source)
            .Select(p => Card(Stat(p[0].ToString(), p[1].ToString(), Ink.Power))).ToArray(), 156, 5));
        string[] names = ["CPU idle", "C1 time", "C2 time", "C3 time"];
        var idle = hw.GetProperty("idle").EnumerateArray().Select((p, i) => (names[i], Unit(p, "%")));
        details.Children.Add(Card(PulsePanel(Heading("Processor"), Metrics([
            ("CPU frequency", Unit(hw.GetProperty("frequency"), " MHz")),
            ("Performance", Unit(hw.GetProperty("performance"), "%")), .. idle]))));
        foreach (var (board, i) in hw.GetProperty("boards").EnumerateArray().Select((b, i) => (b, i)))
            details.Children.Add(Card(PulsePanel(Heading($"GPU {i}   •   {board.GetProperty("name")}"), Metrics([
                ("Relative power", Unit(board.GetProperty("power"), "%")),
                ("Temperature", Unit(board.GetProperty("temperature"), " °C")),
                ("Voltage", Unit(board.GetProperty("voltage"), " mV"))]))));
        var thermal = hw.GetProperty("thermal").EnumerateArray().Select(p => (p[0].ToString(), Unit(p[1], " °C"))).ToArray();
        if (thermal.Length > 0) details.Children.Add(Card(PulsePanel(Heading("ACPI thermal zones"), Metrics(thermal))));
        details.Children.Add(Hint("ACPI zones are not necessarily CPU sensors. Relative power is not watts."));
        var graphs = new List<FrameworkElement>();
        if (hw.GetProperty("battery").GetString() is string battery)
            graphs.Add(Card(PulsePanel(Hint(battery), Trace("Battery discharge", Series(hw, "power", 1), " W", height: height, color: Ink.Power))));
        if (Reading(hw.GetProperty("subtotal")) != null)
            graphs.Add(Card(PulsePanel(Hint("Measured components, not wall power"),
                Trace("CPU + discrete GPU", Series(hw, "power", 0), " W", height: height, color: Ink.Disk))));
        var meters = hw.GetProperty("meters").EnumerateArray().ToArray();
        foreach (var p in meters.Where(m => m[2].EnumerateArray().Any(s => Reading(s).HasValue)))
            graphs.Add(Card(PulsePanel(Hint(p[1].ToString()),
                Trace(p[0].ToString(), p[2].EnumerateArray().Select(Reading), " W", height: height, color: Ink.Power))));
        if (graphs.Count > 0) cards.Children.Add(AdaptiveTiles(graphs.ToArray(), 265, 3));
        if (meters.Length == 0) cards.Children.Add(Hint("No component meters reported by Windows or the graphics driver."));
        else cards.Children.Add(Card(PulsePanel(Heading("Component power"), ReadingTable(meters, [
            new("Component", 2, p => p[0].ToString()), new("Source", 1.3, p => p[1].ToString()),
            new("Now", 1, p => ValueText(p[2].EnumerateArray().Select(Reading).LastOrDefault(), " W"), Ink.Power),
            new("Average", 1, p => ValueText(p[2].EnumerateArray().Select(Reading).Average(), " W")),
            new("Peak", 1, p => ValueText(p[2].EnumerateArray().Select(Reading).Max(), " W")),
            new("Last hour", 1, p => Unit(p[3], " Wh"))
        ]), Hint("Energy excludes gaps in the last hour. Overlapping sensors are not additive."))));
        var plan = settings.Where(p => !Source(p)).Select(p => (p[0].ToString(), p[1].ToString())).ToArray();
        if (plan.Length > 0) cards.Children.Add(Card(PulsePanel(Heading("Base plan settings"),
            Metrics(plan, 4), Hint("Windows power mode may override these defaults."))));
        InventoryDetails(cards, "Battery at last scan", "Battery");
    }
}
