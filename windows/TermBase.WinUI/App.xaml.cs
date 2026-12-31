using System.Runtime.InteropServices;
using Microsoft.UI.Xaml;

namespace TermBase.WinUI;

public partial class App : Application
{
    private Window? _window;
    private bool _launched;

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int MessageBoxW(nint hWnd, string text, string caption, uint type);

    public App()
    {
        AppDomain.CurrentDomain.UnhandledException += (_, e) =>
            LogCrash("AppDomain.UnhandledException", e.ExceptionObject as Exception ?? new Exception(e.ExceptionObject?.ToString() ?? "Unknown"));
        TaskScheduler.UnobservedTaskException += (_, e) =>
        {
            LogCrash("TaskScheduler.UnobservedTaskException", e.Exception);
            e.SetObserved();
        };
        UnhandledException += (_, e) =>
        {
            LogCrash("Application.UnhandledException", e.Exception);
            if (_launched)
            {
                e.Handled = true;
            }
        };

        try
        {
            InitializeComponent();
        }
        catch (Exception ex)
        {
            LogCrash("App.InitializeComponent", ex);
            ShowFatalDialog("TermBase failed to initialize UI resources.", ex);
            throw;
        }
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        try
        {
            _window = new MainWindow();
            _window.Activate();
            _launched = true;
        }
        catch (Exception ex)
        {
            LogCrash("App.OnLaunched", ex);
            ShowFatalDialog("TermBase failed to start its main window.", ex);
            throw;
        }
    }

    private static void LogCrash(string source, Exception ex)
    {
        try
        {
            var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TermBase");
            Directory.CreateDirectory(dir);
            var line = $"[{DateTimeOffset.UtcNow:O}] [{source}] {ex}\n\n";
            File.AppendAllText(Path.Combine(dir, "crash.log"), line);
        }
        catch { }
    }

    private static void ShowFatalDialog(string headline, Exception ex)
    {
        if (string.Equals(Environment.GetEnvironmentVariable("TERMBASE_SMOKE_TEST"), "1", StringComparison.Ordinal))
            return;
        try
        {
            var logPath = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TermBase", "crash.log");
            _ = MessageBoxW(
                nint.Zero,
                $"{headline}\n\n{ex.GetType().Name}: {ex.Message}\n\nDetails were logged to:\n{logPath}",
                "TermBase Startup Error",
                0x00000010); // MB_ICONERROR
        }
        catch { }
    }
}
