using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record CoreTile(Border Card, TextBlock Reading, Border Chart, TextBlock Stats, TextBlock Threads);

    private static CoreTile NewCoreTile(string name)
    {
        var label = Caption(name);
        label.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        label.VerticalAlignment = VerticalAlignment.Center;
        var value = Figure("--", 18);
        var chart = new Border { Height = 45 };
        var stats = Caption("");
        var threads = Caption("");
        var body = PulsePanel(Row(label, new Grid(), value), chart, stats, threads);
        body.Spacing = 6;
        var card = Card(body);
        card.Padding = new Thickness(13, 11, 13, 11);
        return new(card, value, chart, stats, threads);
    }

    private (FrameworkElement content, Action<JsonElement> update) BuildProcessor()
    {
        bool logical = false;
        int mode = 0;
        (int physical, int logical) topology = (-1, -1);
        CoreTile[] slots = [];
        var title = Heading("Reading processor topology...");
        title.FontSize = 18;
        var switcher = new Border();
        var usage = new Border();
        var facts = new Border();
        var tileGrid = new Border();
        var explanation = Caption("");
        explanation.VerticalAlignment = VerticalAlignment.Center;
        var missing = Note("");
        missing.Visibility = Visibility.Collapsed;
        var scheduler = new Border();
        var leaders = new Border();
        var inventory = PulsePanel();
        var cpuModes = Segments("CPU time", ["Total", "User time", "Kernel time"], 0, selected =>
        {
            mode = selected;
            Update(_current);
        });
        var info = PageLink("Hardware inventory", () => GoTo(PageId.Inventory));
        var body = PulsePanel(Row(new Grid(), title, switcher), Across(usage, facts),
            Row(cpuModes, new Grid(), explanation), missing, tileGrid,
            Row(Heading("Processor activity"), new Grid(), info), scheduler, inventory, leaders);
        body.Spacing = 13;
        body.Padding = new Thickness(0, 0, 5, 0);
        var scroll = new ScrollViewer { Content = body };

        void Update(JsonElement data)
        {
            if (data.ValueKind != JsonValueKind.Object) return;
            var hw = data.GetProperty("hardware");
            var cores = hw.GetProperty("physical_cores");
            var threads = hw.GetProperty("logical");
            title.Text = hw.GetProperty("processor").ToString();
            ToolTipService.SetToolTip(title, title.Text);
            if (topology != (cores.GetArrayLength(), threads.GetArrayLength()))
            {
                topology = (cores.GetArrayLength(), threads.GetArrayLength());
                logical = topology.physical == 0;
                switcher.Child = logical ? Caption($"{topology.logical} logical processors")
                    : Segments("Processor tiles", [$"{topology.physical} cores", $"{topology.logical} logical"], 0, index =>
                    {
                        logical = index == 1;
                        slots = [];
                        Update(_current);
                    });
                slots = [];
            }
            var values = Series(hw, "cpu", mode);
            string label = mode switch { 1 => "User time", 2 => "Kernel time", _ => "CPU utilization" };
            var tint = mode switch { 1 => Ink.Gpu, 2 => Ink.Memory, _ => Ink.Cpu };
            var total = Figure(ValueText(values.LastOrDefault(), "%"), 28);
            var summary = Caption($"Average  {ValueText(values.Average(), "%")}     Peak  {ValueText(values.Max(), "%")}");
            var heading = Label(label);
            heading.FontSize = 14;
            heading.Foreground = Ink.Muted;
            var chart = PulsePanel(Row(Line(Dot(tint), heading), new Grid(), total),
                Plot(values, 100, 67, color: tint), summary);
            usage.Child = Card(chart);
            var uptime = TimeSpan.FromSeconds(hw.GetProperty("uptime").GetDouble());
            facts.Child = Card(PulsePanel(
                Fact("Reported speed", GHz(hw.GetProperty("frequency"))),
                Fact("Processor utility", Unit(hw.GetProperty("utility"), "%")),
                Fact("Processes", $"{data.GetProperty("tasks").GetArrayLength():N0}"),
                Fact("Uptime", $"{uptime.Days}d {uptime.Hours}h {uptime.Minutes}m {uptime.Seconds}s"),
                Fact("User / kernel", $"{Unit(hw.GetProperty("user"), "%")}  /  {Unit(data.GetProperty("sample").GetProperty("kernel"), "%")}")));

            var rows = logical ? threads : cores;
            if (slots.Length != rows.GetArrayLength())
            {
                slots = Enumerable.Range(0, rows.GetArrayLength())
                    .Select(i => NewCoreTile($"{(logical ? "LP" : "Core")} {i:D2}")).ToArray();
                tileGrid.Child = AdaptiveTiles(slots.Select(slot => slot.Card).ToArray(), 180, 8);
            }
            bool hasReadings = false;
            for (int i = 0; i < slots.Length; i++)
            {
                var tile = slots[i];
                var row = rows[i];
                var samples = Series(row.GetProperty("samples"), mode);
                var now = samples.LastOrDefault();
                hasReadings |= now.HasValue;
                var color = now switch { >= 90 => Ink.Alert, >= 70 => Ink.Disk, _ => tint };
                tile.Reading.Text = ValueText(now, "%");
                tile.Chart.Child = Plot(samples, 100, tile.Chart.Height, color: color);
                tile.Stats.Text = $"Avg  {ValueText(samples.Average(), "%")}     Peak  {ValueText(samples.Max(), "%")}";
                tile.Threads.Visibility = ShowIf(!logical);
                if (!logical)
                {
                    var loads = row.GetProperty("ids").EnumerateArray().Select(n =>
                    {
                        int id = n.GetInt32();
                        if (id < 0 || id >= threads.GetArrayLength()) return $"LP{id}   N/A";
                        var lp = threads[id].GetProperty("samples");
                        return $"LP{id}  {(lp.GetArrayLength() > 0 ? Unit(lp[lp.GetArrayLength() - 1][mode], "%") : "N/A")}";
                    });
                    tile.Threads.Text = string.Join("     ", loads);
                }
                var detail = $"{(logical ? "LP" : "Core")} {i}: {tile.Reading.Text}\n{tile.Stats.Text}\n{tile.Threads.Text}".TrimEnd();
                AutomationProperties.SetName(tile.Card, detail);
                ToolTipService.SetToolTip(tile.Card, detail);
            }
            explanation.Text = $"{values.Length} readings   /   {(logical ? "Logical processors" : "Mean of sibling threads")}";
            missing.Visibility = ShowIf(!hasReadings);
            missing.Text = hasReadings ? "" : "Per-processor readings are unavailable for this view.";
            scheduler.Child = Card(Across(
                PulsePanel(Fact("Queue", Unit(hw.GetProperty("queue"), "")), Fact("Interrupts", Unit(hw.GetProperty("interrupts"), "/s"))),
                PulsePanel(Fact("Switches", Unit(hw.GetProperty("switches"), "/s")), Fact("DPC time", Unit(hw.GetProperty("dpc"), "%"))),
                PulsePanel(Fact("Performance", Unit(hw.GetProperty("performance"), "%")), Fact("Logical CPUs", topology.logical.ToString()))));
            inventory.Children.Clear();
            InventoryDetails(inventory, "Processor and system", "Processor", "Hardware");
            inventory.Visibility = ShowIf(inventory.Children.Count > 0);
            leaders.Child = LeaderCard("CPU leaders", data, "cpu");
        }
        return (scroll, Update);
    }
}
