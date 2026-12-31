using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private void ShowDetails(ProcessTable table, string title, FrameworkElement detail)
    {
        if (!PanelsFit) Dashboard.IsPaneOpen = false;
        if (inspectedTable != table) inspectedTable?.CloseDetails(restoreFocus: false);
        inspectedTable = table;
        table.ShowDetails(title, detail, () =>
        {
            if (inspectedTable != table) return;
            inspectedTable = null;
            _watch = null;
            _paintInspector = null;
        });
    }

    private sealed record ReadingColumn<T>(string Title, double Weight, Func<T, string> Format,
        Brush? Tint = null, bool AlignLeft = false, Func<T, FrameworkElement>? Content = null);

    private static Grid FillBar(double fraction, Brush tint)
    {
        var track = new Grid { Height = 5, CornerRadius = new CornerRadius(3), Background = Ink.Grid };
        track.Children.Add(new Border
        {
            Background = tint, CornerRadius = new CornerRadius(3),
            RenderTransform = new ScaleTransform { ScaleX = Math.Clamp(fraction, 0, 1) }
        });
        return track;
    }

    private static StackPanel ReadingTable<T>(T[] rows, ReadingColumn<T>[] columns,
        Action<T>? open = null, Func<T, double?>? compare = null, bool wrap = false, int? compareColumn = null)
    {
        var table = PulsePanel();
        table.Spacing = 0;
        double peak = compare == null ? 0 : rows.Max(compare) ?? 0;
        bool richRows = columns.Any(c => c.Content != null);
        Grid LineOf(string[] values, int index = -1)
        {
            bool header = index < 0;
            var row = new Grid { ColumnSpacing = richRows ? 18 : 10, Padding = new Thickness(8, 5, 8, 5), MinHeight = header ? 27 : 32 };
            if (richRows && !header)
            {
                row.Padding = new Thickness(8, 10, 8, 10);
                row.BorderBrush = Ink.Grid;
                row.BorderThickness = new Thickness(0, 0, 0, index == rows.Length - 1 ? 0 : 1);
            }
            for (int i = 0; i < columns.Length; i++)
            {
                var column = columns[i];
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(column.Weight, GridUnitType.Star) });
                if (!header && column.Content != null)
                {
                    var custom = column.Content(rows[index]);
                    Grid.SetColumn(custom, i);
                    row.Children.Add(custom);
                    continue;
                }
                var field = header ? Caption(values[i]) : Figure(values[i], 13, column.Tint);
                field.VerticalAlignment = VerticalAlignment.Center;
                if (header && richRows && column.Tint != null)
                {
                    field.Foreground = column.Tint;
                    field.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
                }
                if (wrap)
                {
                    field.TextTrimming = TextTrimming.None;
                    field.TextWrapping = TextWrapping.Wrap;
                }
                if (i > 0 && !column.AlignLeft) field.TextAlignment = TextAlignment.Right;
                if (!header && i > 0 && column.Tint == null) field.FontWeight = Microsoft.UI.Text.FontWeights.Normal;
                FrameworkElement cell = field;
                if (i == (compareColumn ?? columns.Length - 1) && compare != null && !header)
                {
                    var amount = compare(rows[index]);
                    var bar = FillBar(peak > 0 ? (amount ?? 0) / peak : 0, column.Tint ?? Ink.Cpu);
                    field.MinWidth = column.Title switch { "CPU" or "GPU" or "Avg CPU" => 54, "I/O" or "I/O rate" => 94, _ => 80 };
                    cell = Between(bar, field);
                }
                Grid.SetColumn(cell, i);
                row.Children.Add(cell);
            }
            if (open != null)
            {
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(12) });
                if (!header)
                {
                    var arrow = new FontIcon { Glyph = "\uE76C", FontSize = 10, Foreground = Ink.Muted };
                    Grid.SetColumn(arrow, columns.Length);
                    row.Children.Add(arrow);
                }
            }
            return row;
        }

        var head = Inset(LineOf(columns.Select(c => c.Title).ToArray()));
        head.Padding = new Thickness(0);
        table.Children.Add(head);
        for (int i = 0; i < rows.Length; i++)
        {
            var entry = rows[i];
            var cells = columns.Select(c => c.Format(entry) is { Length: > 0 } value ? value : "N/A").ToArray();
            var description = string.Join("   •   ", cells.Select((v, j) => $"{columns[j].Title}: {v}"));
            var row = LineOf(cells, i);
            if (open != null) table.Children.Add(TileButton(description, row, () => open(entry)));
            else
            {
                ToolTipService.SetToolTip(row, description);
                AutomationProperties.SetName(row, description);
                table.Children.Add(row);
            }
        }
        return table;
    }

    private static string PropertyValue(JsonElement item, string key)
    {
        foreach (var field in item.GetProperty("fields").EnumerateArray())
            if (field[0].GetString() == key) return field[1].ToString();
        return "N/A";
    }

    private static StackPanel PropertyTable(string title, JsonElement[] rows)
    {
        var columns = new List<ReadingColumn<JsonElement>> { new(title, 2, item => item.GetProperty("name").ToString()) };
        foreach (var field in rows[0].GetProperty("fields").EnumerateArray())
        {
            string name = field[0].ToString();
            double weight = name switch
            {
                "Description" => 3.5, "Part number" => 2.2, "Manufacturer" or "Driver" => 1.6, _ => 1.2
            };
            bool number = name is "Capacity" or "Size" or "Offset" or "Free" or "Formatted" or "In use" or "Peak" or "Speed";
            columns.Add(new(name, weight, item => PropertyValue(item, name), AlignLeft: !number));
        }
        return ReadingTable(rows, columns.ToArray(), wrap: true);
    }

    private static Border PagedReadings(string title, JsonElement[] rows, ReadingColumn<JsonElement>[] columns,
        Action<JsonElement> open, int page, Action<int> selectPage, string empty, Func<JsonElement, double?>? compare = null)
    {
        const int pageSize = 10;
        if (rows.Length == 0) return Card(PulsePanel(Heading(title), Hint(empty)));
        int last = (rows.Length - 1) / pageSize;
        page = Math.Clamp(page, 0, last);
        int start = page * pageSize;
        int end = Math.Min(start + pageSize, rows.Length);
        var range = Hint(last == 0 ? $"{rows.Length:N0} total" : $"{start + 1:N0}–{end:N0} of {rows.Length:N0}");
        var controls = Actions(range);
        if (last > 0)
        {
            var previous = IconButton("\uE76B", "Previous page");
            var next = IconButton("\uE76C", "Next page");
            previous.IsEnabled = page > 0;
            next.IsEnabled = page < last;
            previous.Click += (_, _) => selectPage(page - 1);
            next.Click += (_, _) => selectPage(page + 1);
            controls.Children.Add(previous);
            controls.Children.Add(next);
        }
        return Card(PulsePanel(Row(new Grid(), Heading(title), controls),
            ReadingTable(rows[start..end], columns, open, compare)));
    }

    private Border LeaderCard(string title, JsonElement data, string metric, string? note = null, int limit = 12)
    {
        var panel = PulsePanel(Row(Heading(title), new Grid(), PageLink("All processes", () =>
            _openProcesses?.Invoke("", null, null, null))));
        if (note != null) panel.Children.Add(Hint(note));
        panel.Children.Add(ProcessLeaders(data, metric, limit));
        return Card(panel);
    }

    private StackPanel ProcessLeaders(JsonElement data, string metric, int limit, bool compact = false, uint? session = null)
    {
        var rows = data.GetProperty("tasks").EnumerateArray()
            .Where(t => session.HasValue ? Reading(t.GetProperty("session")) == session : Reading(t.GetProperty(metric)) > 0)
            .OrderByDescending(t => Reading(t.GetProperty(metric))).ThenBy(t => t.GetProperty("pid").GetUInt32())
            .Take(limit).ToArray();
        if (rows.Length == 0) return PulsePanel(Hint("No activity attributed to processes in this sample."));
        var (name, tint) = metric switch
        {
            "ram" => ("Working set", Ink.Memory),
            "io" => ("I/O rate", Ink.Disk),
            "gpu" => ("GPU", Ink.Gpu),
            "avg_cpu" => ("Avg CPU", Ink.Cpu),
            _ => ("CPU", Ink.Cpu)
        };
        var columns = new List<ReadingColumn<JsonElement>>
        {
            new("Process", 2.8, t => t.GetProperty("name").ToString()),
            new("PID", .9, t => t.GetProperty("pid").ToString(), Ink.Muted)
        };
        if (metric == "avg_cpu")
        {
            columns.Add(new("Samples", 1, t => t.GetProperty("observed").ToString()));
            columns.Add(new("Avg GPU", 1, t => Metric(t, "avg_gpu")));
        }
        else if (metric == "ram") columns.Add(new("CPU", 1, t => Metric(t, "cpu")));
        else columns.Add(new("Memory", 1.5, t => Metric(t, "ram")));
        columns.Add(new(name, compact ? 1 : 2.8, t => Metric(t, metric), tint));
        return ReadingTable(rows, columns.ToArray(), FocusProcess, compact ? null : t => Reading(t.GetProperty(metric)));
    }
}
