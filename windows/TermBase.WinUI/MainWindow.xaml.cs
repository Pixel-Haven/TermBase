using Microsoft.UI.Xaml;
using TermBase.WinUI.Interop;

namespace TermBase.WinUI;

public sealed partial class MainWindow : Window
{
    public MainWindow()
    {
        InitializeComponent();
        var abi = NativeBridge.AbiVersion();
        TerminalStatusText.Text = $"TermBase WinUI 3 Native AOT · Zero-Copy Terminal ABI v{abi} · Pure-Neutral Charcoal";
    }
}
