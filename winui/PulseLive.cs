using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private Action? _refreshPanel;
    private Action? _refreshJobIndicator;
    private bool PanelsFit => Dashboard.ActualWidth >= ProcessTable.InlineWidth + Dashboard.OpenPaneLength;

    private void BuildLivePanel(Action<int, string?> navigate)
    {
        var tiles = PulsePanel();
        Awake.Click += (_, _) => navigate(5, null);
        _refreshJobIndicator = () =>
        {
            Awake.Visibility = _releaseRequest.Visibility;
            ToolTipService.SetToolTip(Awake, _powerTarget.Text);
        };
        var close = IconButton("\uE711", "Hide live panel");
        PanelBody.Children.Add(Between(Heading("Live panel"), close));
        PanelBody.Children.Add(tiles);
        PanelBody.Children.Add(ActionButton("Float monitor", ShowFloating));
        void Visit(int section, string? id)
        {
            if (Dashboard.DisplayMode == SplitViewDisplayMode.Overlay) Dashboard.IsPaneOpen = false;
            navigate(section, id);
        }
        _refreshPanel = () =>
        {
            if (!Dashboard.IsPaneOpen) return;
            tiles.Children.Clear();
            if (_current.ValueKind == JsonValueKind.Object) DrawPanel(tiles, _current, Visit);
            else tiles.Children.Add(Note("Waiting for a sample…"));
        };
        void Update()
        {
            PanelLabel.Text = Dashboard.IsPaneOpen ? "Hide panel" : "Live panel";
            AutomationProperties.SetName(PanelToggle, PanelLabel.Text);
            ToolTipService.SetToolTip(PanelToggle, PanelLabel.Text);
            if (Dashboard.IsPaneOpen) _refreshPanel();
            else tiles.Children.Clear();
        }
        Dashboard.SizeChanged += (_, args) =>
        {
            if (!PanelsFit && inspectedTable != null) Dashboard.IsPaneOpen = false;
            Dashboard.DisplayMode = args.NewSize.Width >= 960 ? SplitViewDisplayMode.Inline : SplitViewDisplayMode.Overlay;
            PanelLabel.Visibility = ShowIf(args.NewSize.Width >= 930);
        };
        Dashboard.PaneOpened += (_, _) => Update();
        Dashboard.PaneClosed += (_, _) => Update();
        PanelToggle.Click += (_, _) =>
        {
            if (!Dashboard.IsPaneOpen && !PanelsFit)
                inspectedTable?.CloseDetails(restoreFocus: false);
            Dashboard.IsPaneOpen = !Dashboard.IsPaneOpen;
        };
        close.Click += (_, _) => Dashboard.IsPaneOpen = false;
    }

    private void DrawPanel(StackPanel panel, JsonElement data, Action<int, string?> navigate)
    {
        var sample = data.GetProperty("sample");
        var hw = data.GetProperty("hardware");
        var traces = hw.GetProperty("traces");
        panel.Children.Add(Caption($"{(_pulseTimer.IsEnabled ? "Live" : "Paused")}   •   {Stamp(sample.GetProperty("at"))}"));
        void Add(string title, double?[] series, int section, string? id = null, bool network = false)
        {
            var color = section switch { 1 => Ink.Memory, 2 => Ink.Disk, 3 => Ink.Gpu, 4 => Ink.Network, _ => Ink.Cpu };
            var trace = new CompactTrace(title, color, 32, network ? "rate" : "%");
            trace.Value.Foreground = color;
            trace.Update(series, network ? series.Max() ?? 0 : 100);
            var visual = PulsePanel(Between(trace.Name, trace.Value), trace.Chart);
            visual.Spacing = 5;
            var tile = TileButton($"{title}   •   {trace.Value.Text}", visual, () => navigate(section, id));
            AutomationProperties.SetHelpText(tile, "Open hardware details");
            panel.Children.Add(tile);
        }
        Add("CPU", Series(data.GetProperty("trend"), 0), 0);
        Add("Memory", Series(data.GetProperty("trend"), 1), 1);
        foreach (var board in hw.GetProperty("boards").EnumerateArray().Select((item, i) => (item, i)))
        {
            var key = board.item.GetProperty("key").ToString();
            Add($"GPU {board.i}", GraphicsLoad(traces, key), 3, key);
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
