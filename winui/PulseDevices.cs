using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record DiskRow(string id, string key, JsonElement counters, JsonElement inventory)
    {
        public JsonElement Counter(int index) => counters.ValueKind == JsonValueKind.Array ? counters[index] : default;
    }

    private static DiskRow[] DiskKeys(JsonElement hw, JsonElement[] inventory)
    {
        var rows = new Dictionary<string, DiskRow>();
        foreach (var record in inventory.Where(r => r.TryGetProperty("disk", out _)))
        {
            var id = record.GetProperty("disk").ToString();
            string letters = string.Join(" ", record.GetProperty("letters").EnumerateArray().Select(p => p.ToString()));
            rows[id] = new(id, $"{id} {letters}".TrimEnd(), default, record);
        }
        foreach (var disk in hw.GetProperty("drives").EnumerateObject())
        {
            string id = disk.Name.Split(' ', 2)[0];
            var scanned = rows.GetValueOrDefault(id);
            rows[id] = new(id, disk.Name, disk.Value, scanned?.inventory ?? default);
        }
        return rows.Values.OrderBy(d => int.TryParse(d.id, out var number) ? number : int.MaxValue).ToArray();
    }

    private static void DiskInventory(StackPanel details, DiskRow[] disks, Action<string> focus, bool focused)
    {
        var scanned = disks.Where(d => d.inventory.ValueKind == JsonValueKind.Object).ToArray();
        if (scanned.Length == 0) return;
        if (!focused)
        {
            details.Children.Add(Card(PulsePanel(Row(Heading("Physical disks"), new Grid(), Hint("Select a disk for hardware details")),
                ReadingTable(scanned, [
                    new("Disk and model", 3.4, d => d.inventory.GetProperty("name").ToString()),
                    new("Media", .9, d => PropertyValue(d.inventory, "Media"), AlignLeft: true),
                    new("Bus", .9, d => PropertyValue(d.inventory, "Bus"), AlignLeft: true),
                    new("Capacity", 1.2, d => PropertyValue(d.inventory, "Capacity")),
                    new("Health", 1.2, d => PropertyValue(d.inventory, "Health")),
                    new("State", 1, d => PropertyValue(d.inventory, "State"))
                ], d => focus(d.id), wrap: true))));
        }
        else
        {
            var disk = scanned[0].inventory;
            var fields = disk.GetProperty("fields").EnumerateArray().Select(f => (f[0].ToString(), f[1].ToString())).ToArray();
            details.Children.Add(Card(PulsePanel(Heading(disk.GetProperty("name").ToString()),
                AdaptiveTiles(fields.Chunk(5).Select(Facts).ToArray(), 280, 2))));
        }
        var parts = scanned.SelectMany(d => d.inventory.GetProperty("partitions").EnumerateArray()
            .Select(part => (disk: d.id, part))).ToArray();
        if (parts.Length == 0) return;
        var table = ReadingTable(parts, [
            new("Disk", .75, x => $"Disk {x.disk}"),
            new("Partition", 1.7, x => x.part.GetProperty("name").ToString(), AlignLeft: true),
            new("Type", 1.2, x => PropertyValue(x.part, "Type"), AlignLeft: true),
            new("File system", 1.1, x => PropertyValue(x.part, "Filesystem"), AlignLeft: true),
            new("Size", 1.1, x => PropertyValue(x.part, "Size")),
            new("Formatted", 1.15, x => PropertyValue(x.part, "Formatted")),
            new("Free", 1.05, x => PropertyValue(x.part, "Free"), Ink.Disk),
            new("Offset", 1.1, x => PropertyValue(x.part, "Offset"))
        ], wrap: true);
        details.Children.Add(Card(PulsePanel(Row(Heading("Partitions"), new Grid(), Hint("At last hardware scan")), table)));
    }

    private static void Storage(StackPanel cards, StackPanel details, JsonElement hw, DiskRow[] disks, string selected,
        Action<string> focus, JsonElement[]? mounted, DateTime read, double height)
    {
        var selection = selected.Length == 0 ? disks : disks.Where(d => d.id == selected).ToArray();
        var letters = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        if (selected.Length == 0)
        {
            var totals = hw.GetProperty("disk_stats");
            var readRates = Series(hw, "storage", 1);
            var writeRates = Series(hw, "storage", 2);
            var peak = readRates.Concat(writeRates).Max() ?? 0;
            cards.Children.Add(AdaptiveTiles([
                Card(Trace("Total read", readRates, "rate", peak, height: height, color: Ink.Disk)),
                Card(Trace("Total write", writeRates, "rate", peak, height: height, color: Ink.Gpu)),
                Card(Trace("Busiest disk", Series(hw, "storage", 0), height: height, color: Ink.Disk)),
                Card(Trace("Average active", Series(hw, "storage", 3), height: height, color: Ink.Memory))
            ], 226, 4));
            cards.Children.Add(Card(Across(Stat("Transfers", Unit(totals[0], "/s")), Stat("Response time", Unit(totals[1], " ms")),
                Stat("Queue length", Unit(totals[2], "")))));
            if (disks.Length > 0)
                cards.Children.Add(Card(PulsePanel(Heading("Disk activity"), ReadingTable(disks, [
                    new("Disk", 1.55, d => $"Disk {d.key}"),
                    new("Active", .9, d => Unit(d.Counter(0), "%"), Ink.Disk),
                    new("Read", 1.45, d => Bytes(d.Counter(1), true)),
                    new("Write", 1.45, d => Bytes(d.Counter(2), true)),
                    new("Transfers", 1.1, d => Unit(d.Counter(3), "/s")),
                    new("Latency", 1, d => Unit(d.Counter(4), " ms")),
                    new("Queue", .8, d => Unit(d.Counter(5), ""))
                ], d => focus(d.id), wrap: true))));
            else cards.Children.Add(Hint("No physical disk counters. Read hardware inventory to check layout and status."));
        }
        else if (selection.FirstOrDefault() is { } disk)
        {
            string key = $"disk:{disk.key}";
            if (disk.inventory.ValueKind == JsonValueKind.Object)
                foreach (var letter in disk.inventory.GetProperty("letters").EnumerateArray())
                    letters.Add(letter.ToString().TrimEnd(':'));
            foreach (var letter in disk.key.Split(' ', StringSplitOptions.RemoveEmptyEntries).Skip(1))
                letters.Add(letter.TrimEnd(':'));
            cards.Children.Add(Row(Dot(Ink.Disk), Heading($"Disk {disk.key}"), PageLink("All disks", () => focus(""))));
            var v = disk.counters;
            if (v.ValueKind == JsonValueKind.Array)
            {
                cards.Children.Add(RatePair(hw, key, 1, "Read", "Write", height, separate: true));
                cards.Children.Add(Across(Card(Trace("Active", Series(hw, key, 0), color: Ink.Disk)),
                    Card(Trace("Queue length", Series(hw, key, 5), ""))));
                cards.Children.Add(Across(Card(Trace("I/O operations", Series(hw, key, 3), "/s", color: Ink.Disk)),
                    Card(Trace("Latency", Series(hw, key, 4), " ms", color: Ink.Memory))));
                cards.Children.Add(Metrics([("Reads", Unit(v[6], "/s")), ("Writes", Unit(v[7], "/s")),
                    ("Read latency", Unit(v[8], " ms")), ("Write latency", Unit(v[9], " ms"))], 4));
            }
            else cards.Children.Add(Hint("No live counters for this disk."));
        }
        DiskInventory(details, selection, focus, selected.Length > 0);
        if (mounted == null) return;
        var matches = mounted.Where(v => selected.Length == 0 || letters.Contains(v.GetProperty("letter").ToString().TrimEnd(':'))).ToArray();
        if (read == DateTime.MinValue) { details.Children.Add(Hint("Reading mounted volumes…")); return; }
        if (matches.Length == 0)
        {
            details.Children.Add(Hint("No mounted fixed volumes matched this selection."));
            return;
        }
        details.Children.Add(Card(PulsePanel(Row(Heading("Mounted volumes"), new Grid(), Hint($"Updated {read:T}")),
            ReadingTable(matches, [
                new("Volume", 2.2, v => $"{v.GetProperty("letter")}   {v.GetProperty("name")}"),
                new("File system", 1.1, v => v.GetProperty("filesystem").ToString(), AlignLeft: true),
                new("Free", 1.1, v => Bytes(v.GetProperty("free"))),
                new("Capacity", 1.1, v => Bytes(v.GetProperty("total"))),
                new("Used", 1, v => Unit(v.GetProperty("used"), "%"), Ink.Disk)
            ]), Hint("Capacity refreshes about every 15 seconds while monitoring storage."))));
    }

    private static (int ordinal, string label) QueueLabel(string id)
    {
        int first = id.IndexOf("_eng_", StringComparison.Ordinal);
        int last = id.IndexOf("_engtype_", StringComparison.Ordinal);
        return first >= 0 && last > first + 5 && int.TryParse(id.AsSpan(first + 5, last - first - 5), out var ordinal)
            ? (ordinal, $"{id[(last + 9)..]}   •   Engine {ordinal}")
            : (int.MaxValue, id);
    }

    private Border GraphicsClients(string title, JsonElement clients, bool board, int page, Action<int> selectPage)
    {
        var columns = new List<ReadingColumn<JsonElement>>
        {
            new("Process", 2.4, t => t.GetProperty("name").ToString()),
            new("PID", .8, t => t.GetProperty("pid").ToString(), Ink.Muted)
        };
        if (board)
        {
            columns.Add(new("Engine", 1.4, t => t.GetProperty("engine").GetString() ?? "N/A"));
            columns.Add(new("Dedicated", 1.4, t => Bytes(t.GetProperty("memory")[0])));
            columns.Add(new("Shared", 1.4, t => Bytes(t.GetProperty("memory")[1])));
        }
        string metric = board ? "usage" : "load";
        columns.Add(new("GPU", board ? 1 : 2.6, t => Unit(t.GetProperty(metric), "%"), Ink.Gpu));
        return PagedReadings(title, clients.EnumerateArray().ToArray(), columns.ToArray(), FocusProcess,
            page, selectPage, "No processes attributed in this sample.", board ? null : t => Reading(t.GetProperty(metric)));
    }

    private static double?[] GraphicsLoad(JsonElement traces, string key)
    {
        var queues = traces.EnumerateObject().Where(p => p.Name.StartsWith($"engine:{key}_phys_", StringComparison.Ordinal))
            .Select(p => Series(p.Value, 0)).ToArray();
        return queues.Length == 0 ? [] :
            Enumerable.Range(0, queues[0].Length).Select(i => queues.Max(q => q[i])).ToArray();
    }

    private static void GraphicsOverview(StackPanel cards, JsonElement hw, JsonElement board, string title,
        string key, JsonElement[] queues, double height)
    {
        var memory = board.GetProperty("memory");
        bool reported = memory.ValueKind == JsonValueKind.Array;
        var total = reported ? Reading(memory[0]) + Reading(memory[1]) : null;
        var busy = queues.Length == 0 ? default : queues.MaxBy(q => Reading(q.GetProperty("usage")));
        string engine = busy.ValueKind == JsonValueKind.Object ? QueueLabel(busy.GetProperty("id").ToString()).label : "N/A";
        var name = Heading(title);
        ToolTipService.SetToolTip(name, title);
        cards.Children.Add(Card(PulsePanel(Row(Dot(Ink.Gpu), name, Hint(board.GetProperty("driver").ToString())),
            Across(Stat("Busiest engine", engine, Ink.Gpu), Stat("Memory in use", Size(total), Ink.Memory),
                Stat("Committed", reported ? Bytes(memory[2]) : "N/A"),
                Stat("Processes", board.GetProperty("clients").GetArrayLength().ToString("N0"))))));
        cards.Children.Add(Card(Trace("GPU utilization", GraphicsLoad(hw.GetProperty("traces"), key), height: height, color: Ink.Gpu)));

        Border MemoryChart(string label, int index, string capacity)
        {
            var limit = Reading(board.GetProperty(capacity));
            var points = Series(hw, $"graphics:{key}", index);
            var tint = index == 0 ? Ink.Gpu : Ink.Memory;
            var panel = PulsePanel(Trace(label, points, "bytes", limit ?? 0, height: height * .65, color: tint));
            if (limit > 0 && points.LastOrDefault() is double used)
                panel.Children.Add(Row(new Grid(), FillBar(used / limit.Value, tint), Hint($"of {Size(limit)}")));
            else panel.Children.Add(Hint($"Capacity: {Size(limit)}"));
            return Card(panel);
        }
        cards.Children.Add(Across(MemoryChart("Dedicated memory", 0, "capacity"), MemoryChart("Shared memory", 1, "shared")));
        var sensors = new List<FrameworkElement>();
        void Sensor(string label, int index, string unit, double scale)
        {
            var samples = Series(hw, $"gpu:{key}", index);
            if (samples.Any(s => s.HasValue))
                sensors.Add(Card(Trace(label, samples, unit, scale, height: Math.Max(55, height * .65),
                    color: index switch { 0 => Ink.Disk, 1 => Ink.Gpu, _ => Ink.Memory })));
        }
        Sensor("Temperature", 0, " °C", 100);
        Sensor("Core clock", 1, " MHz", Reading(board.GetProperty("max_clock")) ?? 0);
        Sensor("Memory clock", 2, " MHz", Reading(board.GetProperty("max_memory_clock")) ?? 0);
        if (sensors.Count != 0) cards.Children.Add(AdaptiveTiles(sensors.ToArray(), 230, 3));
        var readings = new (string key, string title, string unit, Microsoft.UI.Xaml.Media.Brush tint)[]
        {
            ("temperature", "Temperature", " °C", Ink.Disk), ("hotspot", "Hotspot", " °C", Ink.Disk),
            ("memory_temp", "Memory temperature", " °C", Ink.Memory), ("fan", "Fan speed", " RPM", Ink.Gpu),
            ("voltage", "Voltage", " mV", Ink.Cpu), ("power", "Relative power", "%", Ink.Power)
        };
        var live = readings.Where(s => Reading(board.GetProperty(s.key)).HasValue)
            .Select(s => Stat(s.title, Unit(board.GetProperty(s.key), s.unit), s.tint)).ToArray();
        if (live.Length > 0)
            cards.Children.Add(Card(ReadoutGroup("\uE9D9", "Live sensors", Ink.Disk, AdaptiveTiles(live, 98, 6))));
    }

    private void GraphicsHardware(StackPanel cards, JsonElement board, string key)
    {
        var driver = new List<(string, string)>();
        var displays = new List<(string, string)>();
        var features = ProviderRows("inventory").FirstOrDefault(t =>
            t.GetProperty("state").ToString() == "DirectX" && t.GetProperty("name").ToString() == key);
        if (features.ValueKind == JsonValueKind.Object)
        {
            foreach (var field in features.GetProperty("fields").EnumerateArray())
            {
                string label = field[0].ToString();
                var target = label.StartsWith("DISPLAY", StringComparison.OrdinalIgnoreCase) ? displays : driver;
                target.Add((label, field[1].ToString()));
            }
        }
        cards.Children.Add(PropertySheet(
            ("\uE7F4", "Adapter", Ink.Gpu, [
                ("Architecture", board.GetProperty("architecture").ToString()),
                ("Driver model", board.GetProperty("driver").ToString()),
                ("BIOS", board.GetProperty("bios").ToString()),
                ("Max core clock", Unit(board.GetProperty("max_clock"), " MHz")),
                ("Max memory clock", Unit(board.GetProperty("max_memory_clock"), " MHz")),
                ("Location", board.GetProperty("location").ToString())]),
            ("\uE964", "Memory and bus", Ink.Memory, [
                ("Dedicated", Bytes(board.GetProperty("capacity"))),
                ("Shared", Bytes(board.GetProperty("shared"))),
                ("Non-budgeted", Bytes(board.GetProperty("non_budget"))),
                ("Memory bandwidth", Bytes(board.GetProperty("bandwidth"), true)),
                ("PCIe bandwidth", Bytes(board.GetProperty("pcie"), true))]),
            ("\uE950", "DirectX and driver", Ink.Cpu, driver.ToArray()),
            ("\uE7F4", "Display output", Ink.Gpu, displays.ToArray())));
    }

    private void Graphics(StackPanel cards, StackPanel details, StackPanel specs, JsonElement hw, JsonElement[] boards, string selected,
        string? focus, Action<string> inspect, int page, Action<int> selectPage, bool allEngines, Action toggleEngines,
        double height, bool spacious)
    {
        var engines = hw.GetProperty("engines").EnumerateArray().ToArray();
        if (focus != null && !engines.Any(e => e.GetProperty("id").ToString() == focus)) focus = null;
        for (int i = 0; i < boards.Length; i++)
        {
            var board = boards[i];
            string key = board.GetProperty("key").ToString();
            if (selected.Length > 0 && selected != key) continue;
            var title = $"GPU {i}   •   {board.GetProperty("name").GetString() ?? "Graphics adapter"}";
            var queues = engines.Where(e => e.GetProperty("id").ToString().StartsWith(key + "_phys_", StringComparison.Ordinal))
                .OrderBy(e => QueueLabel(e.GetProperty("id").ToString()).ordinal).ToArray();
            GraphicsOverview(cards, hw, board, title, key, queues, height);
            if (boards.Length > 1 && selected.Length == 0) specs.Children.Add(Heading(title));
            GraphicsHardware(specs, board, key);
            if (focus != null)
            {
                var current = queues.FirstOrDefault(q => q.GetProperty("id").ToString() == focus);
                if (current.ValueKind != JsonValueKind.Object) continue;
                details.Children.Add(Row(Dot(Ink.Gpu), Heading(title), PageLink("Back to engines", () => inspect(focus))));
                details.Children.Add(Card(Trace(QueueLabel(focus).label, Series(hw, $"engine:{focus}", 0), height: height, color: Ink.Gpu)));
                details.Children.Add(GraphicsClients("Engine processes", current.GetProperty("clients"), false, page, selectPage));
                continue;
            }
            int preview = spacious ? 12 : 4;
            var more = PageLink(allEngines ? "Show fewer" : $"Show all {queues.Length} engines", toggleEngines);
            more.Visibility = ShowIf(queues.Length > preview);
            details.Children.Add(Row(Heading($"GPU {i} engines"), Hint(queues.Length == 0
                ? "No engine counters reported" : "Select a chart to see processes"), more));
            var tiles = queues.Take(allEngines ? queues.Length : preview).Select(q =>
            {
                var id = q.GetProperty("id").ToString();
                string label = QueueLabel(id).label;
                var chart = Trace(label, Series(hw, $"engine:{id}", 0), height: Math.Clamp(height * .7, 54, 96), color: Ink.Gpu);
                return TileButton($"Inspect {label}", Card(chart), () => inspect(id), Ink.Gpu);
            }).ToArray();
            if (tiles.Length > 0) details.Children.Add(AdaptiveTiles(tiles, 238, 4));
            if (selected.Length > 0 || boards.Length == 1)
                details.Children.Add(GraphicsClients("GPU processes", board.GetProperty("clients"), true, page, selectPage));
        }
        if (selected.Length == 0 || boards.Length == 1)
            InventoryDetails(specs, "Display drivers at last scan", "Display", "Graphics");
    }

    private static double? LinkRate(JsonElement adapter, int i)
    {
        var bits = adapter.GetProperty("link")[i].GetUInt64();
        return adapter.GetProperty("connected").GetBoolean() && bits is not (0 or ulong.MaxValue) ? bits : null;
    }

    private sealed record InterfaceTrace(JsonElement Adapter, double?[] Down, double?[] Up);

    private void Network(StackPanel cards, StackPanel details, JsonElement hw, JsonElement[] adapters,
        string selected, bool includeInactive, bool addresses, Action<string> focus, double height, bool split)
    {
        static bool Connected(JsonElement item) => item.GetProperty("connected").GetBoolean();
        static string InterfaceId(JsonElement item) => item.GetProperty("id").ToString();
        static string InterfaceName(JsonElement item) => item.GetProperty("name").ToString();
        static string Connection(JsonElement item) => Connected(item) ? "Connected" : "Inactive";
        if (adapters.Length == 0)
        {
            cards.Children.Add(EmptyState("\uE968", "No live interfaces", "Read hardware inventory to check adapters reported by Windows."));
            return;
        }
        var visible = adapters.Where(a => Connected(a) || includeInactive || InterfaceId(a) == selected)
            .OrderByDescending(Connected).ToArray();
        var traces = visible.Select(a => new InterfaceTrace(a, Series(hw, $"interface:{InterfaceId(a)}", 0),
            Series(hw, $"interface:{InterfaceId(a)}", 1))).ToArray();
        double peak = traces.SelectMany(t => t.Down.Concat(t.Up)).Max() ?? 0;
        double traceHeight = Math.Clamp(height * .36, 32, 88);
        FrameworkElement IdentityCell(InterfaceTrace trace)
        {
            var a = trace.Adapter;
            var name = Figure(InterfaceName(a), 14, selected == InterfaceId(a) ? Ink.Cpu : null);
            name.TextWrapping = TextWrapping.WrapWholeWords;
            name.MaxLines = 2;
            var state = Hint(Connection(a));
            state.Foreground = Connected(a) ? Ink.Cpu : Ink.Muted;
            var label = PulsePanel(name, Hint(a.GetProperty("type").ToString()), Actions(Dot(state.Foreground), state));
            label.Spacing = 3;
            label.VerticalAlignment = VerticalAlignment.Center;
            if (addresses) label.Children.Add(Hint(a.GetProperty("addresses").ToString()));
            return label;
        }
        static string RateSummary(double?[] values) => values.Max() is double high
            ? $"{Size(values.LastOrDefault(), true)}, average {Size(values.Average(), true)}, peak {Size(high, true)}"
            : "No samples";
        var comparison = PulsePanel(Between(Heading("Compare interfaces"), Hint($"{adapters.Count(Connected)} of {adapters.Length} connected")));
        if (traces.Length == 0) comparison.Children.Add(Hint("No connected interfaces. Select Include inactive to see all adapters."));
        else
        {
            comparison.Children.Add(ReadingTable(traces, [
                new("Interface", 1, t => $"{InterfaceName(t.Adapter)}   •   {t.Adapter.GetProperty("type")}   •   {Connection(t.Adapter)}",
                    Content: IdentityCell),
                new("↓ Download", 1.22, t => RateSummary(t.Down), Ink.Network, AlignLeft: true,
                    Content: t => RateTrace(t.Down, peak, Ink.Network, traceHeight)),
                new("↑ Upload", 1.22, t => RateSummary(t.Up), Ink.Gpu, AlignLeft: true,
                    Content: t => RateTrace(t.Up, peak, Ink.Gpu, traceHeight))
            ], t => focus(InterfaceId(t.Adapter))));
            comparison.Children.Add(Hint("All charts in this table share a scale. Select an interface for details."));
        }
        details.Children.Add(Card(comparison));
        if (selected.Length == 0)
        {
            cards.Children.Add(RatePair(hw, "network", 0, "Download", "Upload", split ? height * 1.2 : height,
                separate: true, stacked: split));
            cards.Children.Add(Hint("Virtual adapters can count the same traffic twice. No test packets are sent."));
            return;
        }
        if (traces.FirstOrDefault(t => InterfaceId(t.Adapter) == selected) is { } current)
        {
            var (adapter, down, up) = current;
            string name = InterfaceName(adapter);
            var device = Heading(name);
            ToolTipService.SetToolTip(device, name);
            var status = Hint($"{adapter.GetProperty("type")}   •   {Connection(adapter)}");
            status.Foreground = Connected(adapter) ? Ink.Cpu : Ink.Muted;
            var more = PageLink("All interfaces", () => focus(""));
            var identity = PulsePanel(device, status);
            identity.Spacing = 2;
            var scale = down.Concat(up).Max() ?? 0;
            var body = PulsePanel(Row(Dot(status.Foreground), identity, more),
                Across(Trace("Download", down, "rate", scale, height: height, color: Ink.Network),
                    Trace("Upload", up, "rate", scale, height: height, color: Ink.Gpu)));
            if (addresses) body.Children.Add(Fact("IP addresses", adapter.GetProperty("addresses").ToString()));
            body.Children.Add(Row(Dot(Ink.Network), Hint(adapter.GetProperty("description").ToString()), Hint($"MTU {adapter.GetProperty("mtu")}")));
            if (adapter.GetProperty("wireless").GetString() is string wifi)
                body.Children.Add(Row(new FontIcon { Glyph = "\uE701", FontSize = 14, Foreground = Ink.Network },
                    Hint(wifi), PageLink("Wi-Fi & calls", () =>
                    {
                        _preferredAdapter = adapter.GetProperty("id").GetUInt64();
                        GoTo(PageId.Calls);
                    })));
            cards.Children.Add(Card(body));
            Border Traffic(int i)
            {
                var link = LinkRate(adapter, i);
                var rate = Reading(adapter.GetProperty("rate")[i]);
                return Card(FactGroup(i == 0 ? "Receive" : "Send", i == 0 ? Ink.Network : Ink.Gpu, [
                    ("Link speed", ValueText(link / 1e6, " Mbps")), ("Throughput", ValueText(rate * 8 / 1e6, " Mbps")),
                    ("Utilization", ValueText(rate * 800 / link, "%")), ("Packet rate", Unit(adapter.GetProperty("packet_rate")[i], "/s")),
                    ("Packets", adapter.GetProperty("packets")[i].ToString()), ("Traffic", Bytes(adapter.GetProperty("totals")[i])),
                    ("Errors", adapter.GetProperty("errors")[i].ToString()), ("Discards", adapter.GetProperty("discarded")[i].ToString())]));
            }
            cards.Children.Add(Across(Traffic(0), Traffic(1)));
        }
        cards.Children.Add(Hint("No test packets are sent."));
    }
}
