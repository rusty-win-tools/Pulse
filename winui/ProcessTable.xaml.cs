using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Windows.System;

namespace RustyPreview;

public enum RowKind { Plain, App, ExpandedApp, Member }

internal enum CellKind { Text, Name, Status, Number }
internal sealed record TableColumn(string Title, double Weight, CellKind Kind = CellKind.Text);
internal sealed record RecordLine(string[] Cells, Brush Tint, string Description)
{
    public override string ToString() => Description;
}

public sealed record ProcessLine(string Name, string Id, string First, string Second,
    string Third, string Fourth, string Fifth, string Description, RowKind Kind = RowKind.Plain,
    double CpuShare = 0, double MemoryShare = 0)
{
    public Visibility Group => MainWindow.ShowIf(Kind is RowKind.App or RowKind.ExpandedApp);
    public Visibility Individual => MainWindow.ShowIf(Kind is RowKind.Plain or RowKind.Member);
    public Visibility Child => MainWindow.ShowIf(Kind == RowKind.Member);
    public Visibility Expanded => MainWindow.ShowIf(Kind == RowKind.ExpandedApp);
    public Windows.UI.Text.FontWeight NameWeight => Kind == RowKind.Member
        ? Microsoft.UI.Text.FontWeights.Normal : Microsoft.UI.Text.FontWeights.SemiBold;
    public string Chevron => Kind == RowKind.ExpandedApp ? "\uE70D" : "\uE76C";
    public double CpuHeat => Math.Min(.28, .5 * Math.Sqrt(CpuShare));
    public double MemoryHeat => Math.Min(.28, .5 * Math.Sqrt(MemoryShare));
}

public sealed partial class ProcessTable : UserControl
{
    internal const double InlineWidth = 990;

    public ProcessTable()
    {
        InitializeComponent();
        ProcessList.ItemContainerTransitions = new();
        SetHeaders([new("", 2.4), new("", .95, CellKind.Number), .. Enumerable.Repeat(new TableColumn("", 1, CellKind.Number), 5)]);
        SizeChanged += (_, args) =>
        {
            var width = args.NewSize.Width;
            Inspection.OpenPaneLength = Math.Min(width, Math.Clamp(width * .35, 360, 500));
            Inspection.DisplayMode = width >= InlineWidth ? SplitViewDisplayMode.Inline : SplitViewDisplayMode.Overlay;
        };
        Dismiss.Click += (_, _) => CloseDetails();
        Inspection.PaneClosed += (_, _) =>
        {
            if (!Inspection.IsPaneOpen) ClearDetails();
        };
        PreviewKeyDown += (_, args) =>
        {
            if (args.Key != VirtualKey.Escape || !Inspection.IsPaneOpen) return;
            args.Handled = true;
            CloseDetails();
        };
    }

    private Action? onDismiss;
    private bool updating;
    private TableColumn[] columns = [];
    internal ListView Rows => ProcessList;
    internal IEnumerable<Button> Headers => Columns.Children.OfType<Button>();
    internal bool IsInspecting => Inspection.IsPaneOpen;

    internal void InspectOnActivation(Action inspect)
    {
        Rows.ItemClick += (_, args) =>
        {
            int index = Rows.Items.IndexOf(args.ClickedItem);
            if (index < 0) return;
            bool changed = Rows.SelectedIndex != index;
            Rows.SelectedIndex = index;
            if (!changed || !IsInspecting) inspect();
        };
        Rows.SelectionChanged += (_, _) =>
        {
            if (!updating && IsInspecting && Rows.SelectedIndex >= 0) inspect();
        };
    }

    internal void UseRecords(TableColumn[] fields)
    {
        SetHeaders(fields);
        Rows.ItemTemplate = (DataTemplate)Resources["RecordTemplate"];
    }

    private static ColumnDefinition Column(TableColumn field) => new()
    {
        Width = new GridLength(field.Weight, GridUnitType.Star),
        MinWidth = field.Kind == CellKind.Status ? 96 : 0
    };

    private void SetHeaders(TableColumn[] fields)
    {
        columns = fields;
        Columns.Children.Clear();
        Columns.ColumnDefinitions.Clear();
        foreach (var field in fields)
        {
            var header = new Button
            {
                Content = field.Title, Style = (Style)Resources["ColumnAction"],
                HorizontalContentAlignment = field.Kind == CellKind.Number ? HorizontalAlignment.Right : HorizontalAlignment.Left
            };
            Grid.SetColumn(header, Columns.Children.Count);
            Columns.ColumnDefinitions.Add(Column(field));
            Columns.Children.Add(header);
        }
    }

    private void BindRecord(FrameworkElement sender, DataContextChangedEventArgs args)
    {
        if (args.NewValue is not RecordLine row || sender is not Grid grid) return;
        if (grid.Children.Count == 0)
        {
            foreach (var field in columns)
            {
                grid.ColumnDefinitions.Add(Column(field));
                var text = new TextBlock
                {
                    Style = (Style)Resources["Counter"], TextWrapping = TextWrapping.NoWrap,
                    TextAlignment = field.Kind == CellKind.Number ? TextAlignment.Right : TextAlignment.Left
                };
                if (field.Kind is CellKind.Name or CellKind.Status) text.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
                FrameworkElement cell = text;
                if (field.Kind == CellKind.Status)
                {
                    text.Margin = new Thickness(15, 0, 0, 0);
                    cell = new Grid { Children = { new Ellipse { Width = 7, Height = 7, HorizontalAlignment = HorizontalAlignment.Left }, text } };
                }
                Grid.SetColumn(cell, grid.Children.Count);
                grid.Children.Add(cell);
            }
        }
        for (int i = 0; i < row.Cells.Length; i++)
        {
            if (grid.Children[i] is Grid badge)
            {
                ((Ellipse)badge.Children[0]).Fill = row.Tint;
                var text = (TextBlock)badge.Children[1];
                text.Foreground = row.Tint;
                text.Text = row.Cells[i];
            }
            else ((TextBlock)grid.Children[i]).Text = row.Cells[i];
        }
        AutomationProperties.SetName(grid, row.Description);
        ToolTipService.SetToolTip(grid, row.Description);
    }

    internal void ShowDetails(string title, FrameworkElement detail, Action closed)
    {
        onDismiss = closed;
        DetailTitle.Text = title;
        DetailScroll.Content = detail;
        DetailScroll.ChangeView(null, 0, null, true);
        Inspection.IsPaneOpen = true;
    }

    internal void CloseDetails(bool restoreFocus = true)
    {
        if (!IsInspecting) return;
        Inspection.IsPaneOpen = false;
        ClearDetails();
        if (restoreFocus) Rows.Focus(FocusState.Programmatic);
    }

    private void ClearDetails()
    {
        DetailScroll.Content = null;
        onDismiss?.Invoke();
        onDismiss = null;
    }

    internal void UpdateRows<T>(int count, Func<int, T> render, int selected) where T : class
    {
        updating = true;
        try
        {
            while (Rows.Items.Count > count) Rows.Items.RemoveAt(Rows.Items.Count - 1);
            for (int i = 0; i < count; i++)
            {
                var line = render(i);
                if (i == Rows.Items.Count) Rows.Items.Add(line);
                else if (!Equals(Rows.Items[i], line)) Rows.Items[i] = line;
            }
            if (Rows.SelectedIndex != selected) Rows.SelectedIndex = selected;
        }
        finally { updating = false; }
    }
}
