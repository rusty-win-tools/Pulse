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

    private static FrameworkElement Plot(double?[] points, double maximum, double height, bool[]? marks = null,
        Brush? color = null)
    {
        var trace = new Canvas { Height = height, IsHitTestVisible = false };
        var brush = color ?? Ink.Cpu;
        void Draw(double width)
        {
            trace.Children.Clear();
            if (width < 8) return;
            double bottom = height - 3;
            int lines = height < 60 ? 1 : 3;
            for (int row = 1; row <= lines; row++)
            {
                double y = Math.Round(3 + row * (bottom - 3) / lines) + .5;
                trace.Children.Add(new Line { X1 = 0, X2 = width, Y1 = y, Y2 = y, Stroke = Ink.Grid,
                    Opacity = row == lines ? .8 : .56, StrokeThickness = .8 });
            }
            Polyline? line = null;
            Polygon? fill = null;
            for (int i = 0; i < points.Length; i++)
            {
                double x = points.Length > 1 ? 3 + i * (width - 6) / (points.Length - 1) : width - 3;
                if (marks != null && i < marks.Length && marks[i])
                    trace.Children.Add(new Line { X1 = x, X2 = x, Y1 = 0, Y2 = height, Stroke = Ink.Disk, StrokeThickness = 1.5 });
                if (points[i] is not double n) continue;
                double y = bottom - Math.Clamp(n / Math.Max(maximum, .001), 0, 1) * (bottom - 3);
                if (line == null || fill == null)
                {
                    fill = new Polygon { Fill = brush is SolidColorBrush solid ? Ink.Areas.GetValueOrDefault(solid) : null,
                        Points = new PointCollection { new(x, bottom) } };
                    line = new Polyline
                    {
                        Stroke = brush, StrokeThickness = height >= 48 ? 2 : 1.6, StrokeLineJoin = PenLineJoin.Round,
                        StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round,
                        Points = new PointCollection()
                    };
                    trace.Children.Add(fill);
                    trace.Children.Add(line);
                }
                line.Points.Add(new Point(x, y));
                fill.Points.Add(new Point(x, y));
                if (i + 1 < points.Length && points[i + 1].HasValue) continue;
                fill.Points.Add(new Point(x, bottom));
                if (i == points.Length - 1 || line.Points.Count == 1)
                {
                    double r = i == points.Length - 1 ? 2.7 : 1.6;
                    var dot = new Ellipse { Width = 2 * r, Height = 2 * r, Fill = brush };
                    Canvas.SetLeft(dot, x - r);
                    Canvas.SetTop(dot, y - r);
                    trace.Children.Add(dot);
                }
                line = null;
                fill = null;
            }
        }
        trace.SizeChanged += (_, args) => Draw(args.NewSize.Width);
        return trace;
    }

    private static FrameworkElement Trace(string title, IEnumerable<double?> samples, string unit = "%",
        double scale = 0, bool[]? marks = null, double height = 55, Brush? color = null)
    {
        var values = samples.ToArray();
        var peak = values.Max();
        var current = values.LastOrDefault();
        var summary = peak.HasValue
            ? $"Avg {ValueText(values.Average(), unit)}   •   Peak {ValueText(peak, unit)}"
            : "Not reported";
        var name = $"{title}   •   {ValueText(current, unit)}";
        var limit = unit == "%" ? 100 : Math.Max(scale, peak ?? 0);
        var tint = color ?? Ink.Cpu;
        var label = Hint(title);
        label.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        label.FontSize = 13;
        label.VerticalAlignment = VerticalAlignment.Center;
        var reading = Figure(ValueText(current, unit), height < 48 ? 16 : 19);
        bool small = height < 48;
        FrameworkElement header;
        if (small)
        {
            var stacked = PulsePanel(Line(Dot(tint), label), reading);
            stacked.Spacing = 2;
            header = stacked;
        }
        else header = Row(Dot(tint), label, reading);
        var panel = PulsePanel(header, Plot(values, limit, height, marks, tint));
        if (!small) panel.Children.Add(Hint(summary));
        panel.Spacing = 7;
        AutomationProperties.SetName(panel, $"{name}. {summary}");
        ToolTipService.SetToolTip(panel, $"{name}\n{summary}");
        return panel;
    }

    private static Grid TimelineTrack(string title, double?[] samples, Brush tint, bool[] marks, double height)
    {
        var label = Heading(title);
        label.FontSize = 14;
        var value = ValueText(samples.LastOrDefault(), "%");
        var range = $"Avg {ValueText(samples.Average(), "%")}   •   Peak {ValueText(samples.Max(), "%")}";
        var reading = PulsePanel(Actions(Dot(tint), label), Figure(value, 22, tint), Hint(range));
        reading.Spacing = 4;
        reading.VerticalAlignment = VerticalAlignment.Center;
        var track = Across(reading, Plot(samples, 100, height, marks, tint));
        track.ColumnDefinitions[0].Width = new GridLength(182);
        AutomationProperties.SetName(track, $"{title}: {value}. {range}");
        return track;
    }

    private static StackPanel RateTrace(double?[] rates, double peak, Brush tint, double height)
    {
        var plot = Plot(rates, peak, height, color: tint);
        if (rates.Max() is not double highest) return PulsePanel(Hint("No samples"), plot);
        var range = AdaptiveTiles([Hint($"Avg {Size(rates.Average(), true)}"), Hint($"Peak {Size(highest, true)}")], 104, 2);
        range.RowSpacing = 1;
        var body = PulsePanel(Figure(Size(rates.LastOrDefault(), true), 16), plot, range);
        body.Spacing = 3;
        return body;
    }

    private sealed class CompactTrace(string title, Brush tint, double height, string unit = "%")
    {
        internal TextBlock Name { get; } = new()
        {
            Text = title, Style = StyleFor("SectionTitle"), FontSize = 13
        };
        internal Border Chart { get; } = new() { VerticalAlignment = VerticalAlignment.Center };
        internal TextBlock Value { get; } = Figure("N/A", 14);

        internal void Update(double?[] points, double scale)
        {
            Value.Text = ValueText(points.LastOrDefault(), unit);
            Chart.Child = Plot(points, scale, height, color: tint);
            AutomationProperties.SetName(Value, $"{title}: {Value.Text}");
        }
    }

    private static ProgressBar Meter(string title, double value, Brush? tint = null)
    {
        var bar = new ProgressBar { Value = Math.Clamp(value, 0, 100), Foreground = tint ?? Ink.Cpu };
        AutomationProperties.SetName(bar, title);
        return bar;
    }

    private static (Button card, Action<JsonElement, double> update) Gauge(string title, string glyph, int index, string key, Action show)
    {
        var tint = Ink.Resources[index];
        var value = Figure("--", 29);
        var peakLabel = Caption("");
        peakLabel.VerticalAlignment = VerticalAlignment.Center;
        var summary = Caption("Collecting readings…");
        var plot = new Border();
        var label = Label(title);
        label.FontSize = 14;
        var header = Row(new FontIcon { Glyph = glyph, FontSize = 17, Foreground = tint }, label,
            new FontIcon { Glyph = "\uE76C", FontSize = 11, Foreground = Ink.Muted });
        var body = PulsePanel(header, Between(value, peakLabel), plot, summary);
        body.Spacing = 8;
        var card = TileButton($"Inspect {title} hardware", Card(body), show, tint);
        void Update(JsonElement data, double height)
        {
            var sample = data.GetProperty("sample");
            var hw = data.GetProperty("hardware");
            value.Text = Unit(sample.GetProperty(key), "%");
            var points = Series(data.GetProperty("trend"), index);
            var context = key switch
            {
                "cpu" => $"{hw.GetProperty("cores").GetArrayLength()} logical   •   {GHz(hw.GetProperty("frequency"))}",
                "memory" => $"{Bytes(hw.GetProperty("available"))} available",
                "disk" => sample.GetProperty("busiest_disk").GetString() ?? "Average active time",
                _ => $"Hottest GPU   {Unit(sample.GetProperty("gpu_temperature"), " °C")}"
            };
            var range = data.GetProperty("peaks")[index];
            peakLabel.Text = range.ValueKind == JsonValueKind.Array ? $"Peak {range[1].GetDouble():N1}%" : "";
            summary.Text = range.ValueKind == JsonValueKind.Array ? context : "No counter available";
            var detail = range.ValueKind == JsonValueKind.Array ? $"{peakLabel.Text} at {Stamp(range[0])}" : "";
            AutomationProperties.SetName(card, $"Inspect {title}. {value.Text}. {detail}. {summary.Text}");
            ToolTipService.SetToolTip(card, $"{title}: {value.Text}\n{summary.Text}\n{detail}".TrimEnd());
            plot.Child = Plot(points, 100, height, color: tint);
        }
        return (card, Update);
    }

    private static string GHz(JsonElement value) => Reading(value) is double mhz ? $"{mhz / 1000:N2} GHz" : "N/A";

    private static void HeatStrip(StackPanel body, JsonElement hw)
    {
        var cores = hw.GetProperty("cores").EnumerateArray().ToArray();
        body.Children.Clear();
        var title = Heading(hw.GetProperty("processor").ToString());
        var subtitle = Caption($"{cores.Length} logical processors");
        subtitle.VerticalAlignment = VerticalAlignment.Center;
        body.Children.Add(Row(new FontIcon { Glyph = "\uE950", FontSize = 17, Foreground = Ink.Cpu },
            title, Line(subtitle, new FontIcon { Glyph = "\uE76C", FontSize = 11, Foreground = Ink.Muted })));
        for (int start = 0; start < cores.Length; start += 32)
        {
            var strip = Across(cores.Skip(start).Take(32).Select((core, i) =>
            {
                var use = Reading(core);
                var tile = new Border
                {
                    Background = use switch { null => Ink.Grid, >= 90 => Ink.Alert, >= 75 => Ink.Disk, _ => Ink.Cpu },
                    Opacity = .18 + .82 * Math.Clamp((use ?? 0) / 100, 0, 1),
                    CornerRadius = new CornerRadius(4), Height = 16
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
