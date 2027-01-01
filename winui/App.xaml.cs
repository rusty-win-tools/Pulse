using Microsoft.UI.Xaml;
using Microsoft.Windows.AppLifecycle;
using System.Runtime.InteropServices;

namespace RustyPreview;

public partial class App : Application
{
    private MainWindow? window;
    private AppInstance? primary;

    public App() => InitializeComponent();

    protected override async void OnLaunched(LaunchActivatedEventArgs args)
    {
        // A new version must not activate an older build still running in the tray.
        var build = typeof(App).Assembly.GetName();
        string key = $"Rusty.Pulse.Dashboard.{build.Name}.{build.Version}";
        primary = AppInstance.FindOrRegisterForKey(key);
        if (!primary.IsCurrent && Environment.GetCommandLineArgs().Length == 1)
        {
            try
            {
                NotificationIcon.AllowSetForegroundWindow(primary.ProcessId);
                await primary.RedirectActivationToAsync(AppInstance.GetCurrent().GetActivatedEventArgs());
                Exit();
                return;
            }
            catch (COMException)
            {
                // The previous instance may have exited during activation.
                primary = AppInstance.FindOrRegisterForKey(key);
            }
        }
        if (primary.IsCurrent)
        {
            var dispatcher = Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread();
            primary.Activated += (_, _) => dispatcher.TryEnqueue(() => window?.ShowDashboard());
        }
        // File handoffs retain their own input review, but never add a second background monitor.
        window = new MainWindow(primary.IsCurrent);
        window.Activate();
    }
}
