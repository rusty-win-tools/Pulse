using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record DiskRow(string id, string key, JsonElement counters, JsonElement inventory);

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

    private static void Storage(StackPanel cards, JsonElement hw, DiskRow[] disks, string selected, bool hardware,
        Action<string> focus, JsonElement[]? mounted, DateTime read)
    {
        var totals = hw.GetProperty("disk_stats");
        if (selected.Length == 0)
        {
            cards.Children.Add(Across(Card(Trace("Busiest disk", Series(hw, "storage", 0))),
                Card(Trace("Average active time", Series(hw, "storage", 3)))));
            PairedRates(cards, hw, "storage", 1, "Total read", "Total write");
            cards.Children.Add(Note($"All disks   •   {Unit(totals[0], " transfers/s")}   •   Response {Unit(totals[1], " ms")}   •   Queue {Unit(totals[2], "")}"));
        }
        if (disks.Length == 0) cards.Children.Add(Note("No physical disk counters. Read the hardware inventory for layout and status."));
        var letters = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var disk in disks.Where(d => selected.Length == 0 || d.id == selected))
        {
            string key = $"disk:{disk.key}";
            string label = $"Disk {disk.key}";
            bool focused = selected == disk.id;
            bool scanned = disk.inventory.ValueKind == JsonValueKind.Object;
            if (scanned)
                foreach (var letter in disk.inventory.GetProperty("letters").EnumerateArray())
                    letters.Add(letter.ToString().TrimEnd(':'));
            foreach (var letter in disk.key.Split(' ', StringSplitOptions.RemoveEmptyEntries).Skip(1))
                letters.Add(letter.TrimEnd(':'));
            var block = PulsePanel(TileButton(focused ? "Compare all disks" : $"Inspect {label}", Heading(label + (focused ? "   •   Compare all" : "   ›")),
                () => focus(focused ? "" : disk.id)));
            if (!hardware || focused)
            {
                var v = disk.counters;
                if (v.ValueKind == JsonValueKind.Array)
                {
                    block.Children.Add(Note($"Active {Unit(v[0], "%")}   •   {Unit(v[3], " transfers/s")}   •   Latency {Unit(v[4], " ms")}   •   Queue {Unit(v[5], "")}\nRead {Bytes(v[1], true)}   •   Write {Bytes(v[2], true)}"));
                    if (focused)
                    {
                        block.Children.Add(Across(Trace("Active", Series(hw, key, 0)), Trace("Queue length", Series(hw, key, 5), "")));
                        var scale = Series(hw, key, 1).Concat(Series(hw, key, 2)).Max() ?? 0;
                        block.Children.Add(Across(Trace("Reads", Series(hw, key, 1), "rate", scale), Trace("Writes", Series(hw, key, 2), "rate", scale)));
                        block.Children.Add(Across(Trace("I/O operations", Series(hw, key, 3), "/s"), Trace("Latency", Series(hw, key, 4), " ms")));
                        block.Children.Add(Note($"Reads {Unit(v[6], "/s")}   •   Writes {Unit(v[7], "/s")}\nRead latency {Unit(v[8], " ms")}   •   Write latency {Unit(v[9], " ms")}"));
                    }
                    else block.Children.Add(Trace("Active time", Series(hw, key, 0), height: 32));
                }
                else block.Children.Add(Note("No live counters for this disk."));
            }
            if (hardware || focused)
            {
                if (scanned)
                {
                    block.Children.Add(Heading(disk.inventory.GetProperty("name").ToString()));
                    block.Children.Add(Note($"Last hardware scan   •   {disk.inventory.GetProperty("body")}"));
                }
                else block.Children.Add(Note("Read hardware inventory for model, health, layout and reliability."));
            }
            cards.Children.Add(Card(block));
        }
        if (mounted == null)
        {
            cards.Children.Add(Note("Choose Read local volumes to view free space and capacity on mounted local fixed drives."));
            return;
        }
        var matches = mounted.Where(v => selected.Length == 0 || letters.Contains(v.GetProperty("letter").ToString().TrimEnd(':'))).ToArray();
        if (read == DateTime.MinValue) { cards.Children.Add(Note("Reading mounted volumes…")); return; }
        cards.Children.Add(Heading($"Mounted volumes   •   {read:T}"));
        if (matches.Length == 0) cards.Children.Add(Note("No mounted fixed volumes matched this selection."));
        foreach (var volume in matches)
        {
            var title = $"{volume.GetProperty("letter")}   {volume.GetProperty("name")}   •   {volume.GetProperty("filesystem")}";
            var body = PulsePanel(Heading(title), Note($"{Unit(volume.GetProperty("used"), "%")} used   •   {Bytes(volume.GetProperty("free"))} free of {Bytes(volume.GetProperty("total"))}"));
            if (Reading(volume.GetProperty("used")) is double used) body.Children.Add(Meter(title, used));
            cards.Children.Add(Card(body));
        }
        cards.Children.Add(Note("Capacity refreshes about every 15 seconds while monitoring storage. Partition figures reflect the last hardware scan."));
    }

    private static (int ordinal, string label) QueueLabel(string id)
    {
        int first = id.IndexOf("_eng_", StringComparison.Ordinal);
        int last = id.IndexOf("_engtype_", StringComparison.Ordinal);
        return first >= 0 && last > first + 5 && int.TryParse(id.AsSpan(first + 5, last - first - 5), out var ordinal)
            ? (ordinal, $"{id[(last + 9)..]}   •   Engine {ordinal}")
            : (int.MaxValue, id);
    }

    private FrameworkElement GraphicsClients(string title, JsonElement clients, bool board)
    {
        var rows = clients.EnumerateArray().ToArray();
        if (rows.Length == 0) return Note($"No {title.ToLowerInvariant()} attributed in the current sample.");
        var labels = rows.Select(t =>
        {
            string use = board ? Unit(t.GetProperty("usage"), "%") : Unit(t.GetProperty("load"), "%");
            string memory = board ? $"   •   Dedicated {Bytes(t.GetProperty("memory")[0])}   •   Shared {Bytes(t.GetProperty("memory")[1])}   •   {t.GetProperty("engine")}" : "";
            return $"{t.GetProperty("name")}   •   PID {t.GetProperty("pid")}   •   {use}{memory}";
        }).ToArray();
        var list = new ListView { ItemsSource = labels, MaxHeight = 200, IsItemClickEnabled = true };
        AutomationProperties.SetName(list, title);
        list.ItemClick += (_, args) =>
        {
            int i = Array.IndexOf(labels, args.ClickedItem as string);
            if (i >= 0) FocusProcess(rows[i]);
        };
        return PulsePanel(Heading($"{title}   •   {rows.Length}"), list);
    }

    private void Graphics(StackPanel cards, JsonElement hw, JsonElement[] boards, string selected,
        bool all, string? focus, Action<string> inspect)
    {
        var engines = hw.GetProperty("engines").EnumerateArray().ToArray();
        for (int i = 0; i < boards.Length; i++)
        {
            var board = boards[i];
            string key = board.GetProperty("key").ToString();
            if (selected.Length != 0 && selected != key) continue;
            var queues = engines.Where(e => e.GetProperty("id").ToString().StartsWith(key + "_phys_", StringComparison.Ordinal))
                .OrderBy(e => QueueLabel(e.GetProperty("id").ToString()).ordinal).ToArray();
            var current = queues.FirstOrDefault(q => q.GetProperty("id").ToString() == focus);
            var busy = queues.Length == 0 ? default : queues.MaxBy(e => Reading(e.GetProperty("usage")));
            string load = busy.ValueKind != JsonValueKind.Object ? "No engine counters" :
                $"{QueueLabel(busy.GetProperty("id").ToString()).label}   •   {Unit(busy.GetProperty("usage"), "%")}";
            var title = $"GPU {i}   •   {board.GetProperty("name").GetString() ?? "Graphics adapter"}";
            var summary = PulsePanel(Heading(title), Note($"Busiest: {load}\n{board.GetProperty("driver")}   {board.GetProperty("location")}\n" +
                $"Fan {Unit(board.GetProperty("fan"), " RPM")}   •   Voltage {Unit(board.GetProperty("voltage"), " mV")}   •   Relative power {Unit(board.GetProperty("power"), "%")}"));
            var memory = board.GetProperty("memory");
            var dedicated = Reading(board.GetProperty("capacity"));
            var shared = Reading(board.GetProperty("shared"));
            summary.Children.Add(Across(
                Trace("Dedicated graphics", Series(hw, $"graphics:{key}", 0), "bytes", dedicated ?? 0),
                Trace("Shared graphics", Series(hw, $"graphics:{key}", 1), "bytes", shared ?? 0)));
            var total = memory.ValueKind == JsonValueKind.Array ? Reading(memory[0]) + Reading(memory[1]) : null;
            string commit = memory.ValueKind == JsonValueKind.Array ? Bytes(memory[2]) : "N/A";
            summary.Children.Add(Note($"Capacity   •   Dedicated {Size(dedicated)}   •   Shared {Size(shared)}\nTotal in use {Size(total)}   •   Committed {commit}"));
            cards.Children.Add(Card(summary));
            var tiles = new List<FrameworkElement>();
            for (int j = 0; j < queues.Length; j++)
            {
                var q = queues[j];
                var id = q.GetProperty("id").ToString();
                var points = Series(hw, $"engine:{id}", 0);
                bool focused = current.ValueKind == JsonValueKind.Object;
                if (focused ? id != focus : !all && j >= 4 && !points.Any(p => p >= .1)) continue;
                var label = QueueLabel(id).label;
                var plot = Trace(label, points, height: focused ? 115 : 45);
                tiles.Add(TileButton(focused ? "Return to all queues" : $"Focus {label}", Card(plot), () => inspect(id)));
            }
            if (tiles.Count > 0)
            {
                cards.Children.Add(Note($"Engines   •   {tiles.Count} of {queues.Length}   •   Select a chart to focus its processes or collapse."));
                foreach (var pair in tiles.Chunk(2)) cards.Children.Add(Across(pair));
            }
            if (current.ValueKind == JsonValueKind.Object) cards.Children.Add(GraphicsClients("Engine clients", current.GetProperty("clients"), false));
            cards.Children.Add(GraphicsClients("Adapter clients", board.GetProperty("clients"), true));
            var clocks = new[]
            {
                Trace("Temperature", Series(hw, $"gpu:{key}", 0), " °C", 100),
                Trace("Core", Series(hw, $"gpu:{key}", 1), " MHz", Reading(board.GetProperty("max_clock")) ?? 0),
                Trace("Memory", Series(hw, $"gpu:{key}", 2), " MHz", Reading(board.GetProperty("max_memory_clock")) ?? 0)
            };
            cards.Children.Add(Across(clocks.Select(Card).ToArray()));
            var features = ProviderRows("inventory").FirstOrDefault(t =>
                t.GetProperty("state").ToString() == "DirectX" && t.GetProperty("name").ToString() == key);
            Tile(cards, "Adapter capabilities", $"{board.GetProperty("architecture")}   {board.GetProperty("bios")}\n" +
                $"Hotspot {Unit(board.GetProperty("hotspot"), " °C")}   •   Memory {Unit(board.GetProperty("memory_temp"), " °C")}\n" +
                $"Max core {Unit(board.GetProperty("max_clock"), " MHz")}   •   Max memory {Unit(board.GetProperty("max_memory_clock"), " MHz")}\n" +
                $"Memory bandwidth {Bytes(board.GetProperty("bandwidth"), true)}   •   PCIe bandwidth {Bytes(board.GetProperty("pcie"), true)}\n" +
                $"Non-budgeted memory {Bytes(board.GetProperty("non_budget"))}" +
                (features.ValueKind == JsonValueKind.Object ? "\n" + features.GetProperty("body") : ""));
        }
        InventoryDetails(cards, "Display drivers at last scan", "Display", "Graphics");
    }

    private static double? LinkRate(JsonElement adapter, int i)
    {
        var bits = adapter.GetProperty("link")[i].GetUInt64();
        return adapter.GetProperty("connected").GetBoolean() && bits is not (0 or ulong.MaxValue) ? bits : null;
    }

    private void Network(StackPanel cards, JsonElement hw, JsonElement[] adapters,
        string selected, int mode, bool addresses, Action<string> focus)
    {
        PairedRates(cards, hw, "network", 0, "Download", "Upload");
        cards.Children.Add(Note("Combined rates share a scale. Virtual adapters may count traffic twice. No test packets are sent."));
        bool connected = adapters.Any(a => a.GetProperty("connected").GetBoolean());
        var known = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var adapter in adapters)
        {
            var id = adapter.GetProperty("id").ToString();
            string name = adapter.GetProperty("name").ToString();
            known.Add(name);
            bool up = adapter.GetProperty("connected").GetBoolean();
            bool focused = selected == id;
            if (selected.Length > 0 ? !focused : (mode == 1 && connected && !up)) continue;
            string title = $"{name}   •   {adapter.GetProperty("type")}   •   {(up ? "Connected" : "Inactive")}";
            var body = PulsePanel(TileButton(focused ? "Return to all interfaces" : $"Focus {name}",
                Heading(title + (focused ? "   •   Back" : "   ›")), () => focus(focused ? "" : id)),
                Note(adapter.GetProperty("description").ToString()));
            if (adapter.GetProperty("wireless").GetString() is string wifi)
            {
                body.Children.Add(Note(wifi));
                body.Children.Add(ActionButton("Wi-Fi & calls", () =>
                {
                    _preferredAdapter = adapter.GetProperty("id").GetUInt64();
                    GoTo(6);
                    return Task.CompletedTask;
                }));
            }
            var link = new[] { LinkRate(adapter, 0), LinkRate(adapter, 1) };
            var rate = adapter.GetProperty("rate");
            body.Children.Add(Note($"Link receive / send   {ValueText(link[0] / 1e6, " Mbps")} / {ValueText(link[1] / 1e6, " Mbps")}   •   MTU {adapter.GetProperty("mtu")}\n" +
                $"Download {Bytes(rate[0], true)}   •   Upload {Bytes(rate[1], true)}"));
            if (mode > 0 || focused)
            {
                var a = Series(hw, $"interface:{id}", 0);
                var b = Series(hw, $"interface:{id}", 1);
                double peak = a.Concat(b).Max() ?? 0;
                body.Children.Add(Across(Trace("Receive", a, "rate", peak), Trace("Send", b, "rate", peak)));
                string Traffic(int i) =>
                    $"{ValueText(Reading(rate[i]) * 8 / 1e6, " Mbps")}   •   Utilization {ValueText(Reading(rate[i]) * 800 / link[i], "%")}\n" +
                    $"Packets {Unit(adapter.GetProperty("packet_rate")[i], "/s")}   •   Total {adapter.GetProperty("packets")[i]}\n" +
                    $"Traffic {Bytes(adapter.GetProperty("totals")[i])}\nErrors {adapter.GetProperty("errors")[i]}   •   Discards {adapter.GetProperty("discarded")[i]}";
                body.Children.Add(Across(Note(Traffic(0)), Note(Traffic(1))));
            }
            if (addresses) body.Children.Add(Note($"IP addresses   •   {adapter.GetProperty("addresses")}"));
            cards.Children.Add(Card(body));
        }
        if (selected.Length == 0 && mode != 1)
        {
            foreach (var record in ProviderRows("inventory").Where(r => r.GetProperty("state").ToString() == "Network" &&
                         !known.Contains(r.GetProperty("name").ToString())))
                Tile(cards, $"{record.GetProperty("name")}   •   Inventory only", record.GetProperty("body").ToString());
        }
        if (adapters.Length == 0) cards.Children.Add(Note("No live interfaces reported. Read hardware inventory to check inactive adapters."));
    }
}
