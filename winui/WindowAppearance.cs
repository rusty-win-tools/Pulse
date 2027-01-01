using Microsoft.UI.Xaml;

namespace RustyPreview;

internal sealed record WindowPreferences(string Theme, bool Compact, bool Background = true);

internal sealed class WindowAppearance(FrameworkElement root, Action<bool> setCompact,
    Action<string> markTheme, Func<object, Task<WindowPreferences>> send, Action<string> warn)
{
    private WindowPreferences preferences = new("Dark", false);
    private bool changed, compact, narrow;

    internal bool KeepRunning => preferences.Background;

    internal Task SetBackgroundAsync(bool enabled)
    {
        preferences = preferences with { Background = enabled };
        return SaveAsync();
    }

    internal async Task RestoreAsync()
    {
        try
        {
            var stored = await send(new { op = "__appearance" });
            if (changed) return;
            preferences = stored;
            ApplyTheme();
            Fit(narrow);
        }
        catch (PreviewException error) { warn($"Could not load window preferences. {error.Message}"); }
    }

    internal void Fit(bool isNarrow)
    {
        narrow = isNarrow;
        compact = narrow || preferences.Compact;
        setCompact(compact);
    }

    internal Task TogglePaneAsync()
    {
        compact = !compact;
        setCompact(compact);
        preferences = preferences with { Compact = compact };
        return SaveAsync();
    }

    internal Task SelectThemeAsync(string theme)
    {
        preferences = preferences with { Theme = theme };
        ApplyTheme();
        return SaveAsync();
    }

    private void ApplyTheme()
    {
        root.RequestedTheme = preferences.Theme switch
        {
            "Light" => ElementTheme.Light,
            "Dark" => ElementTheme.Dark,
            _ => ElementTheme.Default
        };
        markTheme(preferences.Theme);
    }

    private async Task SaveAsync()
    {
        changed = true;
        try
        {
            await send(new { op = "__appearance", save = new
            {
                theme = preferences.Theme, compact = preferences.Compact, background = preferences.Background
            } });
        }
        catch (OperationCanceledException error) when (error.CancellationToken.IsCancellationRequested) { }
        catch (PreviewException error) { warn($"Could not save window preferences. {error.Message}"); }
    }
}
