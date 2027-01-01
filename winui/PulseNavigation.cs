using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using System.Text.Json;
using Windows.System;

namespace RustyPreview;

public sealed record JumpEntry(string Title, string Context, string Glyph, Action Open)
{
    public override string ToString() => $"{Title}, {Context}";
}

public sealed partial class MainWindow
{
    private enum PageId
    {
        Overview, Processes, Details, History, AppHistory, Usage, Startup, Users, Services,
        Cpu, Memory, Gpu, Storage, Network, Calls, Power, Inventory
    }

    private sealed record Route(PageId Id, string Title, string Glyph, int Shortcut,
        Button Button, FrameworkElement Body, Func<Task> Load);

    private readonly List<Route> routes = [];
    private readonly List<PageId> previousPages = [];
    private readonly Dictionary<PageId, TextBox> pageSearch = [];
    private readonly List<FrameworkElement> fullRail = [];
    private readonly Dictionary<PageId, TextBlock> counters = [];
    private readonly Dictionary<string, Button> themeButtons = [];
    private readonly Grid themeSelector = new() { ColumnSpacing = 2 };
    private readonly ToggleMenuFlyoutItem _keepRunning = new() { Text = "Keep running when closed" };
    private Route? activePage;
    private FrameworkElement? _activeView => activePage?.Body;
    private ProcessTable? inspectedTable;
    private Func<bool>? backInDevice;
    private bool IsDevice => activePage?.Id is PageId.Memory or PageId.Storage or PageId.Gpu or PageId.Network or PageId.Power;

    private void BuildNavigation()
    {
        bool editing = false;
        void SearchLayout()
        {
            bool compact = PageArea.ActualWidth < 870;
            QuickSearch.Visibility = ShowIf(!compact || editing);
            SearchToggle.Visibility = ShowIf(compact && !editing);
            QuickSearch.Width = compact ? Math.Clamp(PageArea.ActualWidth - 376, 192, 276) : 284;
            JumpKey.Visibility = ShowIf(!compact && !editing && QuickSearch.Text.Length == 0);
            PageHeading.Visibility = ShowIf(!compact || !editing);
            LiveStatus.Visibility = ShowIf(PageArea.ActualWidth >= 630);
        }
        void Find()
        {
            editing = true;
            SearchLayout();
            if (FocusManager.FindFirstFocusableElement(QuickSearch) is TextBox box)
            {
                box.Focus(FocusState.Keyboard);
                box.SelectAll();
            }
            else QuickSearch.Focus(FocusState.Keyboard);
        }
        void GoBack()
        {
            if (inspectedTable != null) { inspectedTable.CloseDetails(); return; }
            if (IsDevice && backInDevice?.Invoke() == true) return;
            if (previousPages.Count == 0) return;
            var previous = previousPages[^1];
            previousPages.RemoveAt(previousPages.Count - 1);
            GoTo(previous, returning: true);
        }
        Back.Click += (_, _) => GoBack();
        SearchToggle.Click += (_, _) => Find();
        Root.KeyDown += (_, args) =>
        {
            if (args.Key != VirtualKey.Escape || hostDialog || editing || inspectedTable == null) return;
            inspectedTable.CloseDetails();
            args.Handled = true;
        };
        AddAccelerator(VirtualKey.Left, VirtualKeyModifiers.Menu, GoBack);
        AddAccelerator(VirtualKey.K, VirtualKeyModifiers.Control, Find);
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () =>
        {
            if (activePage != null && pageSearch.TryGetValue(activePage.Id, out var input) && input.IsLoaded && input.ActualWidth > 0)
            {
                input.Focus(FocusState.Keyboard);
                input.SelectAll();
            }
            else Find();
        });
        PageArea.SizeChanged += (_, _) => SearchLayout();
        QuickSearch.GotFocus += (_, _) => { editing = true; SearchLayout(); };
        QuickSearch.LostFocus += (_, _) => { editing = false; SearchLayout(); };
        QuickSearch.PreviewKeyDown += (_, args) =>
        {
            if (args.Key != VirtualKey.Escape) return;
            QuickSearch.Text = "";
            QuickSearch.ItemsSource = null;
            activePage?.Button.Focus(FocusState.Programmatic);
            args.Handled = true;
        };
        QuickSearch.TextChanged += (box, args) =>
        {
            SearchLayout();
            if (args.Reason != AutoSuggestionBoxTextChangeReason.UserInput) return;
            var query = box.Text.Trim();
            box.ItemsSource = query.Length == 0 ? null : JumpResults(query).Take(9).ToArray();
        };
        QuickSearch.QuerySubmitted += (box, args) =>
        {
            if (string.IsNullOrWhiteSpace(args.QueryText)) return;
            var jump = args.ChosenSuggestion as JumpEntry ?? JumpResults(args.QueryText.Trim()).FirstOrDefault();
            if (jump == null)
            {
                Notify("No matching page or process. Try an app name or PID.");
                return;
            }
            box.Text = "";
            box.ItemsSource = null;
            jump.Open();
            if (inspectedTable != null) inspectedTable.Rows.Focus(FocusState.Programmatic);
            else activePage?.Button.Focus(FocusState.Programmatic);
        };
        SearchLayout();
    }

    private IEnumerable<JumpEntry> JumpResults(string query)
    {
        bool Match(string value) => value.Contains(query, StringComparison.OrdinalIgnoreCase);
        foreach (var page in routes.Where(r => Match(r.Title)).OrderByDescending(r => r.Title.StartsWith(query, StringComparison.OrdinalIgnoreCase)))
            yield return new(page.Title, page.Shortcut > 0 ? $"Ctrl+{page.Shortcut}" : "Page", page.Glyph, () => GoTo(page.Id));
        if (_current.ValueKind != JsonValueKind.Object) yield break;
        bool byPid = uint.TryParse(query, out var pid);
        if (!byPid)
        {
            foreach (var app in _current.GetProperty("apps").EnumerateArray()
                .Where(t => Match(t.GetProperty("name").ToString()) && t.GetProperty("count").GetInt32() > 1).Take(3))
            {
                var name = app.GetProperty("name").ToString();
                yield return new(name, $"{app.GetProperty("count")} processes", "\uE8A9",
                    () => _openProcesses?.Invoke(name, null, null, null));
            }
        }
        var matches = _current.GetProperty("tasks").EnumerateArray().Where(t =>
            Match(t.GetProperty(byPid ? "pid" : "name").ToString()));
        foreach (var task in matches.OrderByDescending(t => byPid && t.GetProperty("pid").GetUInt32() == pid)
            .ThenByDescending(t => Reading(t.GetProperty("cpu"))))
            yield return new(task.GetProperty("name").ToString(), $"PID {task.GetProperty("pid")}", "\uE9D9", () => FocusProcess(task));
    }

    private void RailSection(string text)
    {
        var label = new TextBlock { Text = text, Style = StyleFor("RailLabel") };
        fullRail.Add(label);
        Navigation.Children.Add(label);
    }

    private Button RailLink(string title, string glyph, TextBlock? counter = null)
    {
        var label = new TextBlock
        {
            Text = title, TextTrimming = TextTrimming.CharacterEllipsis, VerticalAlignment = VerticalAlignment.Center
        };
        var line = Row(new FontIcon { Glyph = glyph, Width = 18, FontSize = 16 }, label, counter ?? new TextBlock());
        var button = new Button { Content = line, Style = StyleFor("RailButton") };
        fullRail.Add(label);
        if (counter != null) fullRail.Add(counter);
        AutomationProperties.SetName(button, title);
        ToolTipService.SetToolTip(button, title);
        return button;
    }

    private void FitRail(bool compact)
    {
        Rail.Width = compact ? 63 : 226;
        Brand.Visibility = ShowIf(!compact);
        RailToggle.Glyph = compact ? "\uE700" : "\uE76B";
        foreach (var part in fullRail) part.Visibility = ShowIf(!compact);
        foreach (var item in Navigation.Children.OfType<Button>())
            if (item.Content is Grid line) line.ColumnSpacing = compact ? 0 : 9;
        FitRailHeight();
    }

    private void FitRailHeight()
    {
        bool compact = Brand.Visibility == Visibility.Collapsed;
        bool shortWindow = Root.ActualHeight < 950;
        bool icons = shortWindow || compact;
        RailFooter.Orientation = shortWindow && !compact ? Orientation.Horizontal : Orientation.Vertical;
        RailFooter.HorizontalAlignment = icons ? HorizontalAlignment.Center : HorizontalAlignment.Stretch;
        RailFooter.Spacing = shortWindow && !compact ? 4 : 3;
        themeSelector.Visibility = ShowIf(!icons);
        compactTheme?.Visibility = ShowIf(icons);
        foreach (var item in RailFooter.Children.OfType<Button>())
        {
            if (item.Content is not Grid line) continue;
            item.Padding = new Thickness(icons ? 8 : 10, 0, icons ? 8 : 10, 0);
            line.Children[1].Visibility = ShowIf(!icons);
            line.ColumnSpacing = icons ? 0 : 9;
        }
        foreach (var page in routes) page.Button.MinHeight = Root.ActualHeight < 835 ? 32 : 36;
    }

    private void AddPage(PageId id, string title, string glyph, FrameworkElement body, Func<Task> load,
        int shortcut = 0, Brush? color = null)
    {
        TextBlock? counter = null;
        if (color != null)
        {
            counter = Caption("...");
            counter.Foreground = color;
            counter.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
            Microsoft.UI.Xaml.Documents.Typography.SetNumeralAlignment(counter, FontNumeralAlignment.Tabular);
            counter.VerticalAlignment = VerticalAlignment.Center;
            counters.Add(id, counter);
        }
        var button = RailLink(title, glyph, counter);
        button.Click += (_, _) => GoTo(id);
        Navigation.Children.Add(button);
        routes.Add(new(id, title, glyph, shortcut, button, body, load));
        if (shortcut == 0) return;
        AddAccelerator(VirtualKey.Number0 + shortcut, VirtualKeyModifiers.Control, () => GoTo(id));
        ToolTipService.SetToolTip(button, $"{title} (Ctrl+{shortcut})");
    }

    private Button? compactTheme;

    private void MarkTheme(string current)
    {
        foreach (var (theme, button) in themeButtons)
        {
            button.Style = StyleFor(theme == current ? "ActiveSegment" : "Segment");
            button.Padding = new Thickness(2, 5, 2, 5);
            AutomationProperties.SetItemStatus(button, theme == current ? "Selected" : "");
        }
        if (compactTheme?.Flyout is MenuFlyout choices)
            foreach (var item in choices.Items.OfType<ToggleMenuFlyoutItem>())
                item.IsChecked = item.Text == current;
    }

    private void BuildFooter()
    {
        var monitor = RailLink("Float monitor", "\uE8A7");
        monitor.Click += async (_, _) => await GuardAsync(ShowFloating);
        var work = RailLink("Worksets & guide", "\uE8F1");
        work.Click += (_, _) => ShowWorksets();
        ToolTipService.SetToolTip(work, "Worksets and guide (Ctrl+Alt+J)");
        RailFooter.Children.Add(monitor);
        RailFooter.Children.Add(work);
        var updates = RailLink("App updates", "\uE895");
        var appUpdates = new Rusty.Updates.AppUpdates(this, updates, UpdateBanner);
        updates.Click += (_, _) => appUpdates.Show();
        RailFooter.Children.Add(updates);
        var choices = new MenuFlyout();
        foreach (var theme in new[] { "Dark", "Light", "System" })
        {
            var button = new Button { Content = theme, HorizontalAlignment = HorizontalAlignment.Stretch };
            AutomationProperties.SetName(button, $"{theme} theme");
            ToolTipService.SetToolTip(button, theme == "System" ? "Follow the Windows app theme" : $"Use {theme.ToLowerInvariant()} theme");
            Grid.SetColumn(button, themeSelector.ColumnDefinitions.Count);
            themeSelector.ColumnDefinitions.Add(new ColumnDefinition());
            themeSelector.Children.Add(button);
            themeButtons.Add(theme, button);
            button.Click += async (_, _) => await GuardAsync(() => hostAppearance.SelectThemeAsync(theme));
            var item = new ToggleMenuFlyoutItem { Text = theme };
            item.Click += async (_, _) => await GuardAsync(() => hostAppearance.SelectThemeAsync(theme));
            choices.Items.Add(item);
        }
        RailFooter.Children.Add(themeSelector);
        compactTheme = IconButton("\uE790", "Appearance");
        compactTheme.Flyout = choices;
        RailFooter.Children.Add(compactTheme);
        MarkTheme("Dark");

        var settings = RailLink("Settings", "\uE713");
        var menu = new MenuFlyout();
        _keepRunning.IsEnabled = false;
        _keepRunning.Click += async (_, _) =>
        {
            var saving = hostAppearance.SetBackgroundAsync(_keepRunning.IsChecked);
            UpdateBackgroundSetting();
            await GuardAsync(() => saving);
        };
        ToolTipService.SetToolTip(_keepRunning, "Keep Pulse in the system tray after the last window closes.");
        if (ownsMonitor)
        {
            menu.Items.Add(_keepRunning);
            menu.Items.Add(new MenuFlyoutSeparator());
        }
        var quit = new MenuFlyoutItem { Text = ownsMonitor ? "Exit Pulse" : "Close this window" };
        quit.Click += async (_, _) => await RequestCloseAsync(exit: true);
        menu.Items.Add(quit);
        settings.Flyout = menu;
        RailFooter.Children.Add(settings);
    }

    private async void GoTo(PageId id, bool returning = false)
    {
        if (hostClosing || hostCheckingClose || hostDialog) return;
        var next = routes.First(p => p.Id == id);
        if (activePage != null && activePage != next)
        {
            inspectedTable?.CloseDetails(restoreFocus: false);
            if (!returning)
            {
                if (previousPages.Count == 32) previousPages.RemoveAt(0);
                previousPages.Add(activePage.Id);
            }
            activePage.Button.Style = StyleFor("RailButton");
            AutomationProperties.SetItemStatus(activePage.Button, "");
        }
        activePage = next;
        Back.Visibility = ShowIf(previousPages.Count > 0);
        next.Button.Style = StyleFor("SelectedRailButton");
        next.Button.StartBringIntoView();
        AutomationProperties.SetItemStatus(next.Button, "Current page");
        PageHeading.Text = next.Title;
        if (!ReferenceEquals(PageSurface.Content, next.Body)) PageSurface.Content = next.Body;
        HostMessage.IsOpen = false;
        await GuardAsync(next.Load);
    }

    private void RefreshRail(JsonElement sample)
    {
        void Counter(PageId id, string value)
        {
            var field = counters[id];
            if (field.Text == value) return;
            field.Text = value;
            var page = routes.First(p => p.Id == id);
            AutomationProperties.SetHelpText(page.Button, value);
            var shortcut = page.Shortcut > 0 ? $" (Ctrl+{page.Shortcut})" : "";
            ToolTipService.SetToolTip(page.Button, $"{page.Title}{shortcut}   {value}");
        }
        string Load(string key) => Reading(sample.GetProperty(key)) is double n ? $"{n:N0}%" : "N/A";
        Counter(PageId.Cpu, Load("cpu"));
        Counter(PageId.Memory, Load("memory"));
        Counter(PageId.Gpu, Load("gpu"));
        Counter(PageId.Storage, Load("disk"));
        Counter(PageId.Network, Size(Reading(sample.GetProperty("rx")) + Reading(sample.GetProperty("tx")), true));
    }
}
