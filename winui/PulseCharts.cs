using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using System.Text.Json;
using Windows.Foundation;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private static string ValueText(double? value, string unit) => value switch
    {
        null => "N/A",
        _ when unit == "bytes" => Size(value),
        _ when unit == "rate" => Size(value, true),
        _ => $"{value:N1}{unit}"
    };

    private static double?[] Series(JsonElement rows, int column) =>
        rows.ValueKind != JsonValueKind.Array ? [] :
        rows.EnumerateArray().Select(p => p.ValueKind == JsonValueKind.Array ? Reading(p[column]) : null).ToArray();

    private static double?[] Series(JsonElement hw, string key, int column) =>
        hw.GetProperty("traces").TryGetProperty(key, out var rows) ? Series(rows, column) : [];

    private static FrameworkElement Plot(double?[] points, double maximum, double height, bool[]? marks = null)
    {
        var trace = new Canvas { Height = 56, Width = 380 };
        var brush = (Brush)Application.Current.Resources["PreviewAccent"];
        Polyline? line = null;
        for (int i = 0; i < points.Length; i++)
        {
            var x = points.Length > 1 ? 2 + i * 376.0 / (points.Length - 1) : 378;
            if (marks != null && i < marks.Length && marks[i])
                trace.Children.Add(new Line { X1 = x, X2 = x, Y1 = 0, Y2 = 56, Stroke = brush, StrokeThickness = 1, Opacity = .45 });
            if (points[i] is not double n) { line = null; continue; }
            var y = 54 - Math.Clamp(n / Math.Max(maximum, .001), 0, 1) * 52;
            if (line == null)
            {
                line = new Polyline { Stroke = brush, StrokeThickness = 2.4, Points = new PointCollection() };
                trace.Children.Add(line);
                line.Points.Add(new Point(x - 1.6, y));
            }
            line.Points.Add(new Point(x, y));
        }
        return new Viewbox { Child = trace, Stretch = Stretch.Fill, Height = height };
    }

    private static FrameworkElement Trace(string title, IEnumerable<double?> samples, string unit = "%",
        double scale = 0, bool[]? marks = null, double height = 55)
    {
        var values = samples.ToArray();
        var peak = values.Max();
        var current = values.LastOrDefault();
        var summary = peak.HasValue
            ? $"Avg {ValueText(values.Average(), unit)}   •   Peak {ValueText(peak, unit)}"
            : "Not reported";
        var name = $"{title}   •   {ValueText(current, unit)}";
        var limit = unit == "%" ? 100 : Math.Max(scale, peak ?? 0);
        var panel = PulsePanel(Note(name), Plot(values, limit, height), Caption(summary));
        AutomationProperties.SetName(panel, $"{name}. {summary}");
        return panel;
    }

    private static ProgressBar Meter(string title, double value)
    {
        var bar = new ProgressBar { Value = Math.Clamp(value, 0, 100) };
        AutomationProperties.SetName(bar, title);
        return bar;
    }

    private static (Button card, Action<JsonElement> update) Gauge(string title, int index, string key, Action show)
    {
        var value = new TextBlock { FontSize = 28 };
        var summary = Caption("Collecting readings…");
        var plot = new Border { Height = 48 };
        var card = TileButton($"Inspect {title} hardware", Card(PulsePanel(Heading(title), value, plot, summary)), show);
        void Update(JsonElement data)
        {
            var sample = data.GetProperty("sample");
            var hw = data.GetProperty("hardware");
            value.Text = Unit(sample.GetProperty(key), "%");
            var points = Series(data.GetProperty("trend"), index);
            var context = key switch
            {
                "cpu" => $"{hw.GetProperty("cores").GetArrayLength()} logical   •   {Unit(hw.GetProperty("frequency"), " MHz")}",
                "memory" => $"{Bytes(hw.GetProperty("available"))} available",
                "disk" => sample.GetProperty("busiest_disk").GetString() ?? "Average active time",
                _ => $"Hottest GPU   {Unit(sample.GetProperty("gpu_temperature"), " °C")}"
            };
            summary.Text = points.Max() is double peak ? $"Peak {peak:N1}%   •   {context}" : "No counter available";
            AutomationProperties.SetName(card, $"Inspect {title}. {value.Text}. {summary.Text}");
            plot.Child = Plot(points, 100, 48);
        }
        return (card, Update);
    }

    private static void HeatStrip(StackPanel body, JsonElement hw)
    {
        var cores = hw.GetProperty("cores").EnumerateArray().ToArray();
        body.Children.Clear();
        body.Children.Add(Heading(hw.GetProperty("processor").ToString()));
        body.Children.Add(Caption($"{cores.Length} logical processors   •   More intense shading means higher utilization."));
        var brush = (Brush)Application.Current.Resources["PreviewAccent"];
        for (int start = 0; start < cores.Length; start += 32)
        {
            var strip = Across(cores.Skip(start).Take(32).Select((core, i) =>
            {
                var tile = new Border
                {
                    Background = brush, Opacity = .12 + .88 * Math.Clamp(core.GetDouble() / 100, 0, 1),
                    CornerRadius = new CornerRadius(2), Height = 14
                };
                var caption = $"LP {start + i}   •   {Unit(core, "%")}";
                ToolTipService.SetToolTip(tile, caption);
                AutomationProperties.SetName(tile, caption);
                return tile;
            }).ToArray());
            strip.ColumnSpacing = 3;
            while (strip.ColumnDefinitions.Count < Math.Min(32, cores.Length)) strip.ColumnDefinitions.Add(new ColumnDefinition());
            body.Children.Add(strip);
        }
    }
}
