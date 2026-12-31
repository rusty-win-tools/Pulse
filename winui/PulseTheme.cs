using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Windows.UI;
using Windows.UI.ViewManagement;

namespace RustyPreview;

public sealed partial class MainWindow
{
    // Charts, the floating monitor and the rail share brushes, including when monitoring is paused.
    private static class Ink
    {
        internal static readonly SolidColorBrush Cpu = new(), Memory = new(), Disk = new(),
            Gpu = new(), Network = new(), Power = new(), Text = new(), Muted = new(), Grid = new(), Alert = new();
        internal static readonly SolidColorBrush[] Resources = [Cpu, Memory, Disk, Gpu];
        internal static readonly Dictionary<SolidColorBrush, LinearGradientBrush> Areas = [];
    }

    private readonly Microsoft.UI.System.ThemeSettings contrast;

    private void ContrastChanged(Microsoft.UI.System.ThemeSettings sender, object args) =>
        DispatcherQueue.TryEnqueue(() => { if (!hostClosing) ApplyColors(); });

    private void ApplyColors()
    {
        bool light = Root.ActualTheme == ElementTheme.Light;
        bool highContrast = contrast.HighContrast;
        var text = new UISettings().GetColorValue(UIColorType.Foreground);
        Color ColorFor(uint dark, uint day)
        {
            if (highContrast) return text;
            uint rgb = light ? day : dark;
            return Color.FromArgb(255, (byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb);
        }
        Ink.Cpu.Color = ColorFor(0x56E0C3, 0x007363);
        Ink.Memory.Color = ColorFor(0xB6A1FF, 0x7047BC);
        Ink.Disk.Color = ColorFor(0xFFB76E, 0xA05509);
        Ink.Gpu.Color = ColorFor(0x71BFFF, 0x1767BA);
        Ink.Network.Color = ColorFor(0xF79BC2, 0xA5316E);
        Ink.Power.Color = ColorFor(0xAEDE77, 0x47730A);
        Ink.Text.Color = ColorFor(0xF2F6FA, 0x152332);
        Ink.Muted.Color = ColorFor(0xA7B6C4, 0x516478);
        Ink.Grid.Color = ColorFor(0x34404B, 0xDCE5EB);
        Ink.Alert.Color = ColorFor(0xFF8295, 0xB52645);
        foreach (var stroke in new[] { Ink.Cpu, Ink.Memory, Ink.Disk, Ink.Gpu, Ink.Network, Ink.Power, Ink.Alert })
        {
            if (!Ink.Areas.TryGetValue(stroke, out var area))
            {
                area = new LinearGradientBrush { StartPoint = new(0, 0), EndPoint = new(0, 1) };
                Ink.Areas.Add(stroke, area);
            }
            var c = stroke.Color;
            area.GradientStops.Clear();
            area.GradientStops.Add(new GradientStop { Color = Color.FromArgb(highContrast ? (byte)0 : (byte)65, c.R, c.G, c.B) });
            area.GradientStops.Add(new GradientStop { Offset = 1, Color = Color.FromArgb(0, c.R, c.G, c.B) });
        }
        ThemeTitleBar(this);
        if (_floating != null) ThemeTitleBar(_floating);
        _refreshFloating?.Invoke();
    }

    private static void ThemeTitleBar(Window window)
    {
        var bar = window.AppWindow.TitleBar;
        bar.ButtonBackgroundColor = Colors.Transparent;
        bar.ButtonInactiveBackgroundColor = Colors.Transparent;
        bar.ButtonForegroundColor = Ink.Text.Color;
        bar.ButtonInactiveForegroundColor = Ink.Muted.Color;
    }

    private static Ellipse Dot(Brush color) => new() { Width = 8, Height = 8, Fill = color };

    private static StackPanel Line(params UIElement[] controls)
    {
        var row = PulsePanel(controls);
        row.Orientation = Orientation.Horizontal;
        row.Spacing = 8;
        return row;
    }

    private static StackPanel Actions(params FrameworkElement[] controls)
    {
        foreach (var control in controls) control.VerticalAlignment = VerticalAlignment.Center;
        return Line(controls);
    }

    private static Grid Between(FrameworkElement content, FrameworkElement action)
    {
        var grid = Across(content, action);
        grid.ColumnDefinitions[1].Width = GridLength.Auto;
        return grid;
    }

    private static Grid StackedPair(FrameworkElement first, FrameworkElement second)
    {
        var grid = new Grid { RowSpacing = 12 };
        grid.RowDefinitions.Add(new RowDefinition());
        grid.RowDefinitions.Add(new RowDefinition());
        Grid.SetRow(second, 1);
        grid.Children.Add(first);
        grid.Children.Add(second);
        return grid;
    }

    private static Grid ResponsivePair(FrameworkElement first, FrameworkElement second, double sideBySideWidth,
        double secondWeight = 0)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        grid.ColumnDefinitions.Add(new ColumnDefinition());
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = secondWeight > 0
            ? new GridLength(secondWeight, GridUnitType.Star) : GridLength.Auto });
        grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        grid.Children.Add(first);
        grid.Children.Add(second);
        void Fit(double width)
        {
            bool stacked = width < sideBySideWidth;
            Grid.SetColumnSpan(first, stacked ? 2 : 1);
            Grid.SetColumn(second, stacked ? 0 : 1);
            Grid.SetColumnSpan(second, stacked ? 2 : 1);
            Grid.SetRow(second, stacked ? 1 : 0);
            second.Margin = new Thickness(0, stacked ? 12 : 0, 0, 0);
        }
        Fit(sideBySideWidth);
        grid.SizeChanged += (_, args) => Fit(args.NewSize.Width);
        return grid;
    }

    private const double DashboardSplit = 1160;

    private static Grid DashboardColumns(StackPanel activity, StackPanel details, StackPanel footer)
    {
        activity.Spacing = details.Spacing = footer.Spacing = 12;
        activity.VerticalAlignment = details.VerticalAlignment = VerticalAlignment.Top;
        var grid = ResponsivePair(activity, details, DashboardSplit, .96);
        grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        Grid.SetRow(footer, 2);
        Grid.SetColumnSpan(footer, 2);
        footer.Margin = new Thickness(0, 12, 0, 0);
        grid.Children.Add(footer);
        grid.Padding = new Thickness(0, 0, 8, 4);
        return grid;
    }

    private static ComboBox InlineChoice(ComboBox choice, double width = 144)
    {
        var name = choice.Header?.ToString() ?? "";
        AutomationProperties.SetName(choice, name);
        ToolTipService.SetToolTip(choice, name);
        choice.Header = null;
        choice.Width = width;
        return choice;
    }

    private static StackPanel Field(Control input)
    {
        string title = input switch
        {
            ComboBox box => box.Header?.ToString() ?? "",
            TextBox text => text.Header?.ToString() ?? "",
            _ => throw new ArgumentException("Expected a filter field.", nameof(input))
        };
        if (input is ComboBox choice) choice.Header = null;
        if (input is TextBox search) search.Header = null;
        AutomationProperties.SetName(input, title);
        input.HorizontalAlignment = HorizontalAlignment.Stretch;
        var stack = PulsePanel(Caption(title), input);
        stack.Spacing = 5;
        return stack;
    }

    private static Border Toolbar(params UIElement[] rows)
    {
        var card = Card(PulsePanel(rows));
        card.Padding = new Thickness(12, 10, 12, 10);
        return card;
    }

    private Grid SearchField(PageId page, TextBox input, string name)
    {
        pageSearch.Add(page, input);
        input.Header = null;
        input.Padding = new Thickness(34, 5, 10, 6);
        AutomationProperties.SetName(input, name);
        ToolTipService.SetToolTip(input, $"{name} (Ctrl+F)");
        return new Grid
        {
            Children =
            {
                input,
                new FontIcon
                {
                    Glyph = "\uE721", FontSize = 14, Foreground = Ink.Muted, HorizontalAlignment = HorizontalAlignment.Left,
                    Margin = new Thickness(11, 0, 0, 0), IsHitTestVisible = false
                }
            }
        };
    }

    private static TextBlock Hint(string text)
    {
        var note = Caption(text);
        note.VerticalAlignment = VerticalAlignment.Center;
        note.TextWrapping = TextWrapping.Wrap;
        note.TextTrimming = TextTrimming.None;
        return note;
    }

    private static Grid StatusRow(FrameworkElement left, TextBlock text, FrameworkElement? right = null)
    {
        text.VerticalAlignment = VerticalAlignment.Center;
        var line = Row(left, text, right ?? new Grid());
        line.ColumnSpacing = 14;
        return line;
    }

    private static TextBlock Figure(string value, double size = 22, Brush? color = null)
    {
        var field = Label(value);
        field.FontSize = size;
        if (color != null) field.Foreground = color;
        Microsoft.UI.Xaml.Documents.Typography.SetNumeralAlignment(field, Microsoft.UI.Xaml.FontNumeralAlignment.Tabular);
        return field;
    }

    private static Grid Fact(string title, string text, Brush? color = null) =>
        Fact(title, Figure(string.IsNullOrWhiteSpace(text) ? "N/A" : text, 14, color));

    private static Grid Fact(string title, TextBlock value)
    {
        var label = Hint(title);
        label.FontSize = 13;
        value.TextTrimming = TextTrimming.None;
        value.TextWrapping = TextWrapping.Wrap;
        value.IsTextSelectionEnabled = true;
        var grid = Across(label, value);
        grid.ColumnDefinitions[0].Width = new GridLength(.78, GridUnitType.Star);
        grid.ColumnDefinitions[0].MaxWidth = 156;
        return grid;
    }

    private static Border Inset(UIElement content) => new() { Child = content, Style = StyleFor("Inset") };

    private static StackPanel Stat(string name, string text, Brush? tint = null, double size = 17)
    {
        var value = Figure(string.IsNullOrWhiteSpace(text) ? "N/A" : text, size, tint);
        value.TextWrapping = TextWrapping.Wrap;
        value.TextTrimming = TextTrimming.None;
        value.IsTextSelectionEnabled = true;
        var column = PulsePanel(Hint(name), value);
        column.Spacing = 3;
        return column;
    }

    private static Grid ReadoutGroup(string glyph, string title, Brush tint, FrameworkElement content)
    {
        var label = Heading(title);
        label.FontSize = 14;
        var heading = Actions(new FontIcon { Glyph = glyph, FontSize = 16, Foreground = tint }, label);
        heading.VerticalAlignment = VerticalAlignment.Top;
        heading.Margin = new Thickness(0, 1, 0, 0);
        var group = ResponsivePair(heading, content, 740, 1);
        group.ColumnDefinitions[0].Width = new GridLength(156);
        return group;
    }

    private static Border PropertySheet(params (string glyph, string title, Brush tint, (string key, string value)[] fields)[] groups)
    {
        var body = PulsePanel();
        body.Spacing = 14;
        var unavailable = new List<string>();
        foreach (var (glyph, title, tint, fields) in groups)
        {
            var items = new List<FrameworkElement>();
            foreach (var (key, value) in fields)
            {
                if (string.IsNullOrWhiteSpace(value) || value == "N/A") unavailable.Add(key);
                else items.Add(Stat(key, value, size: 14));
            }
            if (items.Count == 0) continue;
            if (body.Children.Count > 0) body.Children.Add(new Border { Height = 1, Background = Ink.Grid });
            body.Children.Add(ReadoutGroup(glyph, title, tint, AdaptiveTiles(items.ToArray(), 196, 4, alignColumns: true)));
        }
        if (unavailable.Count > 0) body.Children.Add(Hint($"Not reported: {string.Join(", ", unavailable)}"));
        return Card(body);
    }

    private static StackPanel Facts((string title, string value)[] fields)
    {
        var panel = PulsePanel();
        panel.Spacing = 7;
        foreach (var (title, value) in fields) panel.Children.Add(Fact(title, value));
        return panel;
    }

    private static StackPanel FactGroup(string title, Brush tint, (string title, string value)[] fields)
    {
        var header = Label(title);
        header.FontSize = 14;
        return PulsePanel(Line(Dot(tint), header), Facts(fields));
    }

    private static Grid Metrics((string title, string value)[] fields, int columns = 3, double width = 156) =>
        AdaptiveTiles(fields.Select(f => Inset(Stat(f.title, f.value))).ToArray(), width, columns, fillLast: false);

    private static Border EmptyState(string glyph, string title, string message, FrameworkElement? action = null)
    {
        var heading = Heading(title);
        heading.HorizontalAlignment = HorizontalAlignment.Center;
        heading.TextWrapping = TextWrapping.Wrap;
        heading.TextAlignment = TextAlignment.Center;
        var text = Note(message);
        text.Foreground = Ink.Muted;
        text.TextAlignment = TextAlignment.Center;
        text.MaxWidth = 420;
        var icon = Inset(new FontIcon { Glyph = glyph, FontSize = 24, Foreground = Ink.Cpu });
        icon.HorizontalAlignment = HorizontalAlignment.Center;
        icon.Padding = new Thickness(14);
        var panel = PulsePanel(icon, heading, text);
        if (action != null)
        {
            action.Margin = new Thickness(0, 8, 0, 0);
            action.HorizontalAlignment = HorizontalAlignment.Center;
            panel.Children.Add(action);
        }
        panel.VerticalAlignment = VerticalAlignment.Center;
        panel.Margin = new Thickness(16);
        var card = Card(panel);
        card.MaxWidth = 540;
        card.VerticalAlignment = VerticalAlignment.Center;
        return card;
    }

    private static void MarkSegment(Border strip, int selected)
    {
        var panel = (StackPanel)strip.Child;
        for (int i = 0; i < panel.Children.Count; i++)
        {
            var button = (Button)panel.Children[i];
            button.Style = StyleFor(i == selected ? "ActiveSegment" : "Segment");
            AutomationProperties.SetItemStatus(button, i == selected ? "Selected" : "");
        }
    }

    private static Border Segments(string name, string[] labels, int selected, Action<int> select)
    {
        var strip = Line();
        strip.Spacing = 2;
        var track = new Border { Style = StyleFor("SegmentTrack"), Child = strip };
        for (int i = 0; i < labels.Length; i++)
        {
            int index = i;
            var button = new Button { Content = labels[i] };
            button.Click += (_, _) => { MarkSegment(track, index); select(index); };
            strip.Children.Add(button);
        }
        MarkSegment(track, selected);
        AutomationProperties.SetName(strip, name);
        return track;
    }

    private static Grid AdaptiveTiles(FrameworkElement[] items, double minWidth, int maxColumns, bool fillLast = true,
        bool alignColumns = false)
    {
        const double gap = 12;
        var grid = new Grid { RowSpacing = gap, ColumnSpacing = gap };
        foreach (var item in items) grid.Children.Add(item);
        void Arrange(double width)
        {
            int limit = Math.Clamp((int)((width + gap) / (minWidth + gap)), 1, maxColumns);
            int columns = limit;
            if (!alignColumns)
            {
                columns = Math.Min(limit, items.Length);
                for (int n = columns; n > limit / 2; n--)
                    if (items.Length % n == 0) { columns = n; break; }
            }
            if (columns == grid.ColumnDefinitions.Count) return;
            grid.ColumnDefinitions.Clear();
            grid.RowDefinitions.Clear();
            for (int i = 0; i < columns; i++) grid.ColumnDefinitions.Add(new ColumnDefinition());
            for (int i = 0; i < items.Length; i++)
            {
                if (i % columns == 0) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                Grid.SetColumn(items[i], i % columns);
                Grid.SetColumnSpan(items[i], fillLast && i == items.Length - 1 && i % columns == 0 ? columns : 1);
                Grid.SetRow(items[i], i / columns);
            }
        }
        Arrange(minWidth);
        grid.SizeChanged += (_, args) => Arrange(args.NewSize.Width);
        return grid;
    }
}
