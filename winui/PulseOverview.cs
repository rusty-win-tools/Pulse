using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private static Button PageLink(string title, Action open)
    {
        var button = new Button
        {
            Content = title, Style = StyleFor("SubtleButtonStyle"), Foreground = Ink.Cpu,
            FontSize = 13, Padding = new Thickness(8, 4, 8, 4), CornerRadius = new CornerRadius(6)
        };
        button.Click += (_, _) => open();
        return button;
    }

    private (FrameworkElement content, Action<JsonElement> update, TextBlock status) BuildOverview()
    {
        var gauges = new[]
        {
            Gauge("CPU", "\uE950", 0, "cpu", () => GoTo(PageId.Cpu)),
            Gauge("Memory", "\uE964", 1, "memory", () => GoTo(PageId.Memory)),
            Gauge("GPU", "\uE7F4", 3, "gpu", () => GoTo(PageId.Gpu)),
            Gauge("Disk activity", "\uEDA2", 2, "disk", () => GoTo(PageId.Storage))
        };
        var cards = AdaptiveTiles(gauges.Select(g => g.card).ToArray(), 205, 4);
        var icon = new FontIcon { Glyph = "\uE73E", FontSize = 18 };
        var badge = Inset(icon);
        badge.Width = badge.Height = 36;
        badge.Padding = new Thickness(0);
        badge.CornerRadius = new CornerRadius(18);
        var summary = Heading("Measuring system load");
        var guidance = Note("Pulse needs two readings to calculate activity.");
        guidance.Foreground = Ink.Muted;
        guidance.FontSize = 13;
        var message = PulsePanel(summary, guidance);
        message.Spacing = 2;
        var health = Card(Row(badge, message, PageLink("View history", () => GoTo(PageId.History))));
        health.Padding = new Thickness(14, 10, 14, 10);
        ToolTipService.SetToolTip(health, "These readings indicate load, not a proven cause.");

        var heat = PulsePanel(Caption("Reading processor topology..."));
        var cpu = TileButton("Inspect CPU cores", Card(heat), () => GoTo(PageId.Cpu), Ink.Cpu);
        var rank = InlineChoice(Choices("Rank processes by", "CPU", "Memory", "I/O", "GPU"), 112);
        var top = new Border();
        var all = PageLink("All processes", () => _openProcesses?.Invoke("", null, null, null));
        var tasks = Card(PulsePanel(Between(Heading("Top processes"), Actions(rank, all)), top));
        var network = new Border();
        var storage = new Border();
        var transfers = StackedPair(
            Card(PulsePanel(Between(Heading("Network"), PageLink("All interfaces", () => GoTo(PageId.Network))), network)),
            Card(PulsePanel(Between(Heading("Disk I/O"), PageLink("All disks", () => GoTo(PageId.Storage))), storage)));
        var lower = ResponsivePair(tasks, transfers, 900, .76);
        var status = Caption("Taking two readings to calculate activity…");
        var body = PulsePanel(health, cards, lower, cpu, status);
        body.Spacing = 12;
        body.Padding = new Thickness(0, 0, 6, 3);
        var scroll = new ScrollViewer { Content = body };
        void Rank(JsonElement data)
        {
            if (data.ValueKind != JsonValueKind.Object) return;
            string key = rank.SelectedIndex switch { 1 => "ram", 2 => "io", 3 => "gpu", _ => "cpu" };
            double width = scroll.ActualWidth is >= 900 ? (scroll.ActualWidth - 18) / 1.76 : scroll.ActualWidth - 6;
            bool compare = width >= 850;
            int count = (int)Math.Clamp((scroll.ActualHeight * .82 - 380) / 32, 8, 28);
            var rows = data.GetProperty("tasks").EnumerateArray()
                .Where(r => Reading(r.GetProperty(key)) > 0)
                .OrderByDescending(r => Reading(r.GetProperty(key))).ThenBy(r => r.GetProperty("pid").GetUInt32())
                .Take(count).ToArray();
            var columns = new List<ReadingColumn<JsonElement>> { new("Process", 2.4, r => r.GetProperty("name").ToString()) };
            if (width >= 660) columns.Add(new("PID", .8, r => r.GetProperty("pid").ToString(), Ink.Muted));
            int selected = columns.Count + rank.SelectedIndex;
            void Measure(string label, string metric, double weight, Microsoft.UI.Xaml.Media.Brush tint) =>
                columns.Add(new(label, compare && key == metric ? 3 : weight, r => Metric(r, metric), key == metric ? tint : null));
            Measure("CPU", "cpu", .9, Ink.Cpu);
            Measure("Memory", "ram", 1.35, Ink.Memory);
            Measure("I/O", "io", 1.6, Ink.Disk);
            Measure("GPU", "gpu", .9, Ink.Gpu);
            top.Child = rows.Length == 0 ? Hint("No activity attributed to processes in this sample.") :
                ReadingTable(rows, columns.ToArray(), FocusProcess, compare ? r => Reading(r.GetProperty(key)) : null,
                    compareColumn: selected);
        }
        rank.SelectionChanged += (_, _) => Rank(_current);
        void Update(JsonElement data)
        {
            var diagnosis = data.GetProperty("diagnosis");
            var hw = data.GetProperty("hardware");
            foreach (var gauge in gauges) gauge.update(data, Math.Clamp(scroll.ActualHeight * .09, 48, 155));
            summary.Text = diagnosis[0].ToString();
            guidance.Text = diagnosis[1].ToString();
            bool quiet = summary.Text == "No obvious bottleneck";
            icon.Glyph = quiet ? "\uE73E" : "\uE7BA";
            icon.Foreground = summary.Foreground = quiet ? Ink.Cpu : Ink.Disk;
            HeatStrip(heat, hw);
            Rank(data);
            all.Content = $"All {data.GetProperty("tasks").GetArrayLength():N0} processes";
            double height = scroll.ActualHeight < 860 ? 46 : Math.Clamp((scroll.ActualHeight * .82 - 584) / 2, 55, 350);
            network.Child = RatePair(hw, "network", 0, "Download", "Upload", height);
            storage.Child = RatePair(hw, "storage", 1, "Read", "Write", height);
            var uptime = TimeSpan.FromSeconds(hw.GetProperty("uptime").GetDouble());
            int readings = data.GetProperty("trend").GetArrayLength();
            status.Text = $"Up {uptime.Days}d {uptime.Hours}h {uptime.Minutes}m   •   {readings} live {(readings == 1 ? "reading" : "readings")}";
        }
        scroll.SizeChanged += (_, _) => { if (_current.ValueKind == JsonValueKind.Object) Update(_current); };
        return (scroll, Update, status);
    }
}
