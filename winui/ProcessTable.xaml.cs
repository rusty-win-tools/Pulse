using Microsoft.UI.Xaml.Controls;

namespace RustyPreview;

public sealed record ProcessLine(string Name, string Id, string First, string Second,
    string Third, string Fourth, string Fifth, string Description);

public sealed partial class ProcessTable : UserControl
{
    public ProcessTable() => InitializeComponent();

    internal ListView Rows => ProcessList;
    internal IEnumerable<Button> Headers => Columns.Children.OfType<Button>();

    internal void UpdateRows(int count, Func<int, ProcessLine> render, int selected)
    {
        while (Rows.Items.Count > count) Rows.Items.RemoveAt(Rows.Items.Count - 1);
        for (int i = 0; i < count; i++)
        {
            var line = render(i);
            if (i == Rows.Items.Count) Rows.Items.Add(line);
            else if (Rows.Items[i] as ProcessLine != line) Rows.Items[i] = line;
        }
        Rows.SelectedIndex = selected;
    }
}
