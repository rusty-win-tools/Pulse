using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using System.Globalization;
using System.Text.Json;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private async Task EditUsage(string title, StackPanel form, Func<Task> save)
    {
        var error = new InfoBar { Severity = InfoBarSeverity.Error, IsClosable = false };
        form.Children.Add(error);
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = title, PrimaryButtonText = "Save", CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            Content = new ScrollViewer { Content = form, MaxHeight = 480 }
        };
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var wait = args.GetDeferral();
            try { await save(); }
            catch (Exception ex)
            {
                error.Message = ex.Message;
                error.IsOpen = true;
                args.Cancel = true;
            }
            finally { wait.Complete(); }
        };
        await dialog.ShowAsync();
    }

    private (FrameworkElement content, Func<Task> refresh, Func<string[], Task> review, Func<Task> tick) BuildUsage()
    {
        var plans = new ListView();
        var detail = PulsePanel();
        var totals = Note("");
        JsonElement[] rows = [];
        string today = "";
        DateOnly? lastRead = null;
        void Populate(JsonElement data, string? selected = null)
        {
            today = data.GetProperty("today").ToString();
            lastRead = DateOnly.ParseExact(today, "yyyy-MM-dd", CultureInfo.InvariantCulture);
            rows = data.GetProperty("plans").EnumerateArray().ToArray();
            var lines = data.GetProperty("totals").EnumerateArray().Select(x => x.ToString()).ToArray();
            totals.Text = lines.Length > 0 ? $"Fixed fees {data.GetProperty("fees")} / month   •   Totals include only plans reporting this cycle\n" + string.Join("\n", lines)
                : "Add a subscription, then enter daily totals or import a usage file.";
            plans.Items.Clear();
            detail.Children.Clear();
            foreach (var p in rows)
                plans.Items.Add($"{p.GetProperty("name")}\n{p.GetProperty("spent")} used  •  {p.GetProperty("remaining")} left  •  {p.GetProperty("unit")}");
            if (rows.Length > 0) plans.SelectedIndex = Math.Max(0, Array.FindIndex(rows, p => p.GetProperty("name").ToString() == selected));
        }
        Task Refresh() => PulseAction(async () =>
        {
            int i = plans.SelectedIndex;
            var previous = i >= 0 && i < rows.Length ? rows[i].GetProperty("name").ToString() : null;
            lastRead = DateOnly.FromDateTime(DateTime.Now);
            Populate(await CallAsync(new { op = "usage", action = "list" }), previous);
        });
        Task Configure(JsonElement? row = null) => PulseAction(async () =>
        {
            string? original = row?.GetProperty("name").ToString();
            var name = new TextBox { Header = "Subscription name", MaxLength = 48, Text = original ?? "" };
            var unit = Choices("Monthly unit", "Requests", "Tokens", "Credits", "USD");
            if (row is JsonElement item)
            {
                unit.SelectedItem = item.GetProperty("unit").ToString();
                unit.IsEnabled = item.GetProperty("records").GetInt32() == 0;
            }
            var limit = new TextBox { Header = "Monthly allowance", Text = row?.GetProperty("limit").ToString() ?? "" };
            var fee = new TextBox { Header = "Fixed monthly fee (USD)", Text = row?.GetProperty("fee").ToString() ?? "0" };
            var day = new TextBox { Header = "Reset day (1–31)", Text = row?.GetProperty("day").ToString() ?? "1" };
            await EditUsage(original is null ? "Add subscription" : "Edit subscription",
                PulsePanel(name, unit, limit, fee, day, Caption("Reset dates clamp to shorter months. Clear all usage before changing units.")),
                async () => Populate(await CallAsync(new
                {
                    op = "usage", action = "configure", original, name = name.Text, unit = unit.SelectedItem?.ToString(),
                    limit = limit.Text, fee = fee.Text, day = day.Text
                }), name.Text.Trim()));
        });
        Task Entry(JsonElement plan, string day, string used) => PulseAction(async () =>
        {
            string original = plan.GetProperty("name").ToString();
            var date = new TextBox { Header = "Date (YYYY-MM-DD)", Text = day };
            var amount = new TextBox { Header = $"Daily total ({plan.GetProperty("unit")})", Text = used };
            var previous = Note(used.Length == 0 ? "No saved total for this day." : $"Saved total: {used}");
            date.TextChanged += async (_, _) =>
            {
                string selected = date.Text.Trim();
                if (!DateOnly.TryParseExact(selected, "yyyy-MM-dd", CultureInfo.InvariantCulture, DateTimeStyles.None, out _))
                {
                    previous.Text = "Enter a date such as 2026-04-07.";
                    return;
                }
                previous.Text = "Checking saved totals…";
                try
                {
                    var current = await CallAsync(new { op = "usage", action = "previous", original, date = selected });
                    if (selected != date.Text.Trim()) return;
                    previous.Text = current.GetString() is string value ? $"Saved total: {value}" : "No saved total for this day.";
                }
                catch (PreviewException error) { if (selected == date.Text.Trim()) previous.Text = error.Message; }
                catch (OperationCanceledException) when (_pulseClosed) { }
            };
            await EditUsage($"{original} • Daily usage", PulsePanel(date, previous, amount,
                Note("Enter the total for one day. Saving replaces any total for the same date.")),
                async () => Populate(await CallAsync(new { op = "usage", action = "entry", original, date = date.Text, used = amount.Text }), original));
        });
        Task Delete(string original, bool remove) => PulseAction(async () =>
        {
            string action = remove ? "Remove subscription" : "Clear all usage";
            var records = rows.First(r => r.GetProperty("name").ToString() == original).GetProperty("records");
            if (!await ConfirmAsync($"{action}?", $"{original}\nThis permanently deletes {(remove ? "this subscription and " : "")}{records} saved days in this preview. No provider account is changed.", action)) return;
            Populate(await CallAsync(new { op = "usage", action = remove ? "remove" : "clear", original, confirmed = true }), original);
        });
        plans.SelectionChanged += (_, _) =>
        {
            detail.Children.Clear();
            if (plans.SelectedIndex < 0 || plans.SelectedIndex >= rows.Length) return;
            var p = rows[plans.SelectedIndex];
            string name = p.GetProperty("name").ToString();
            detail.Children.Add(Heading(name));
            var updated = p.GetProperty("updated");
            var age = Reading(p.GetProperty("age"));
            detail.Children.Add(Note($"Cycle {p.GetProperty("start")}   →   Reset {p.GetProperty("reset")}\n" +
                $"{p.GetProperty("spent")} used of {p.GetProperty("allowance")} {p.GetProperty("unit")}   •   Overage {p.GetProperty("overage")}\n" +
                $"Fixed fee ${p.GetProperty("fee")} / month\nLatest day: {p.GetProperty("latest").GetString() ?? "N/A"}" +
                (age.HasValue ? $"   •   {age:N0} days old" : "") + $"\nSaved: {(Reading(updated) is null ? "N/A" : Stamp(updated))}"));
            if (Reading(p.GetProperty("percent")) is double percent)
            {
                detail.Children.Add(Meter("Monthly allowance used", percent));
                detail.Children.Add(Note($"{percent:N1}% of allowance used"));
            }
            else detail.Children.Add(Note("No daily totals recorded in this cycle."));
            var last = p.GetProperty("days").EnumerateArray().FirstOrDefault(d => d[0].ToString() == today);
            detail.Children.Add(ActionButton("Record daily total", () => Entry(p, today, last.ValueKind == JsonValueKind.Array ? last[1].ToString() : ""), true));
            detail.Children.Add(ActionButton("Edit subscription", () => Configure(p)));
            detail.Children.Add(ActionButton("Clear all usage", () => Delete(name, false)));
            detail.Children.Add(ActionButton("Remove subscription", () => Delete(name, true)));
            detail.Children.Add(Heading("Recent entries • select to correct"));
            foreach (var day in p.GetProperty("days").EnumerateArray())
                detail.Children.Add(ActionButton($"{day[0]}     {day[1]}", () => Entry(p, day[0].ToString(), day[1].ToString())));
        };
        Task Review(string[] inputs) => PulseAction(async () =>
        {
            var report = await CallAsync(new { op = "usage", action = "review", inputs });
            var preview = new ContentDialog
            {
                Title = "Apply daily usage?", XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, PrimaryButtonText = "Apply import",
                CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Close,
                Content = new ScrollViewer
                {
                    MaxHeight = 380, Content = Note("Matching days are replaced; other days are unchanged. Totals cover the incoming dates only.\n\n" +
                        string.Join("\n\n", report.EnumerateArray().Select(r => r.ToString())))
                }
            };
            if (await preview.ShowAsync() != ContentDialogResult.Primary)
            {
                await CallAsync(new { op = "usage", action = "discard" });
                return;
            }
            Populate(await CallAsync(new { op = "usage", action = "apply", confirmed = true }));
            GoTo(7);
            Notify("Daily usage saved in the Pulse preview profile.", InfoBarSeverity.Success);
        });
        async Task Import()
        {
            if (await OpenFileAsync(".json") is string input) await Review([input]);
        }
        var import = ActionButton("Import JSON", Import);
        var add = ActionButton("Add subscription", () => Configure(), true);
        add.KeyboardAccelerators.Add(new KeyboardAccelerator { Key = VirtualKey.N, Modifiers = VirtualKeyModifiers.Control });
        import.KeyboardAccelerators.Add(new KeyboardAccelerator { Key = VirtualKey.O, Modifiers = VirtualKeyModifiers.Control });
        var tools = PulsePanel(Across(add, import, ActionButton("Refresh", Refresh)),
            Note("Stored only in this preview. Do not enter credentials. Drop one UTF-8 JSON file (≤1 MiB) with an array of daily totals: subscription, date and used."), totals);
        var content = WithTools(tools, Inspector("Local subscriptions", plans, detail));
        content.AllowDrop = true;
        content.DragOver += (_, args) =>
        {
            if (args.DataView.Contains(StandardDataFormats.StorageItems)) args.AcceptedOperation = DataPackageOperation.Copy;
        };
        content.Drop += async (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            var wait = args.GetDeferral();
            try { await GuardAsync(async () => await Review((await args.DataView.GetStorageItemsAsync()).Select(i => i.Path).ToArray())); }
            finally { wait.Complete(); }
        };
        return (content, Refresh, Review, () =>
            lastRead.HasValue && lastRead.Value != DateOnly.FromDateTime(DateTime.Now) ? Refresh() : Task.CompletedTask);
    }
}
