using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private FrameworkElement? _activeView;
    private Action? _refreshPanel;
    private Action? _refreshJobIndicator;
    private bool _showPanel;

    private void AddPulsePage(string title, string glyph, FrameworkElement body, Func<Task> load,
        Action<int, string?> navigate, Button? action = null)
    {
        var tiles = PulsePanel();
        var open = new Button { Content = "Live panel" };
        var active = IconButton("\uE945", "Keep awake is active. Open Power");
        active.Click += (_, _) => navigate(5, null);
        void Indicator()
        {
            active.Visibility = _releaseRequest.Visibility;
            ToolTipService.SetToolTip(active, _powerTarget.Text);
        }
        var close = IconButton("\uE711", "Hide live panel");
        var panel = PulsePanel(Row(Heading("Live panel"), new StackPanel(), close),
            ActionButton("Float monitor", ShowFloating), tiles);
        panel.Margin = new Thickness(12, 0, 12, 10);
        var split = new SplitView
        {
            Content = body,
            Pane = new ScrollViewer { Content = panel },
            PanePlacement = SplitViewPanePlacement.Right,
            OpenPaneLength = 248
        };
        void Visit(int section, string? id)
        {
            if (split.DisplayMode == SplitViewDisplayMode.Overlay) split.IsPaneOpen = _showPanel = false;
            navigate(section, id);
        }
        void Refresh()
        {
            if (!split.IsPaneOpen) return;
            tiles.Children.Clear();
            if (_current.ValueKind == JsonValueKind.Object) DrawPanel(tiles, _current, Visit);
            else tiles.Children.Add(Note("Waiting for a sample…"));
        }
        void Update()
        {
            _showPanel = split.IsPaneOpen;
            open.Content = _showPanel ? "Hide panel" : "Live panel";
            if (_showPanel) Refresh();
            else tiles.Children.Clear();
        }
        split.SizeChanged += (_, args) => split.DisplayMode = args.NewSize.Width >= 975
            ? SplitViewDisplayMode.Inline : SplitViewDisplayMode.Overlay;
        split.PaneOpened += (_, _) => { if (_activeView == body) Update(); };
        split.PaneClosed += (_, _) => { if (_activeView == body) Update(); };
        open.Click += (_, _) => split.IsPaneOpen = !split.IsPaneOpen;
        close.Click += (_, _) => split.IsPaneOpen = false;
        var commands = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        if (action != null) commands.Children.Add(action);
        commands.Children.Add(active);
        commands.Children.Add(open);
        AddPage(title, glyph, split, async () =>
        {
            _activeView = body;
            _refreshPanel = Refresh;
            _refreshJobIndicator = Indicator;
            split.IsPaneOpen = _showPanel;
            Indicator();
            Update();
            await load();
        }, commands);
    }

    private void DrawPanel(StackPanel panel, JsonElement data, Action<int, string?> navigate)
    {
        var sample = data.GetProperty("sample");
        var hw = data.GetProperty("hardware");
        var traces = hw.GetProperty("traces");
        panel.Children.Add(Caption($"{(_pulseTimer.IsEnabled ? "Live" : "Paused")}   •   {Stamp(sample.GetProperty("at"))}"));
        void Add(string title, double?[] series, int section, string? id = null, bool network = false)
        {
            string summary = $"{title}   •   {ValueText(series.LastOrDefault(), network ? "rate" : "%")}";
            var plot = Plot(series, network ? series.Max() ?? 0 : 100, 32);
            var visual = PulsePanel(NoteLine(summary), plot);
            visual.Spacing = 2;
            var tile = TileButton(summary, visual, () => navigate(section, id));
            AutomationProperties.SetHelpText(tile, "Open hardware details");
            panel.Children.Add(tile);
        }
        Add("CPU", Series(data.GetProperty("trend"), 0), 0);
        Add("Memory", Series(data.GetProperty("trend"), 1), 1);
        foreach (var board in hw.GetProperty("boards").EnumerateArray().Select((item, i) => (item, i)))
        {
            var key = board.item.GetProperty("key").ToString();
            var queues = traces.EnumerateObject().Where(p => p.Name.StartsWith($"engine:{key}_phys_", StringComparison.Ordinal))
                .Select(p => Series(p.Value, 0)).ToArray();
            var values = queues.Length == 0 ? [] :
                Enumerable.Range(0, queues[0].Length).Select(i => queues.Max(q => q[i])).ToArray();
            Add($"GPU {board.i}", values, 3, key);
        }
        if (hw.GetProperty("boards").GetArrayLength() == 0) Add("GPU", Series(data.GetProperty("trend"), 3), 3);
        var disks = DiskKeys(hw, ProviderRows("inventory"));
        if (disks.Length == 0) Add("Disk", Series(data.GetProperty("trend"), 2), 2);
        foreach (var disk in disks) Add($"Disk {disk.key}", Series(hw, $"disk:{disk.key}", 0), 2, disk.id);
        foreach (var item in hw.GetProperty("adapters").EnumerateArray().Where(t => t.GetProperty("connected").GetBoolean()))
        {
            var id = item.GetProperty("id").ToString();
            var rates = traces.GetProperty($"interface:{id}").EnumerateArray()
                .Select(p => p.ValueKind == JsonValueKind.Array ? Reading(p[0]) + Reading(p[1]) : null).ToArray();
            Add(item.GetProperty("name").ToString(), rates, 4, id, true);
        }
    }
}
