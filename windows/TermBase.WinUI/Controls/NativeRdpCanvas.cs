using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using TermBase.WinUI.Interop;
using TermBase.WinUI.Theme;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace TermBase.WinUI.Controls;

/// <summary>
/// Per-tab native RDP desktop canvas backed by Rust `tb-rdp` (zero-copy RGBA framebuffer,
/// dynamic DISP resize, XT Set 1 + Unicode keyboard, mouse/wheel, bidirectional clipboard sync,
/// connecting overlay, and error recovery card with "Retry without NLA").
/// Matches apple/Sources/TermBaseMac/NativeRdpCanvas.swift 1:1.
/// </summary>
public sealed class NativeRdpCanvas : UserControl, IDisposable
{
    private readonly string _address;
    private readonly ushort _port;
    private readonly string? _domain;
    private readonly string _username;
    private readonly string? _password;
    private readonly bool _enableTls;
    private bool _enableNla;

    private readonly Grid _root;
    private readonly ContentControl _focusHost;
    private readonly Image _image;
    private readonly Border _connectingOverlay;
    private readonly TextBlock _connectingText;
    private readonly Border _errorOverlay;
    private readonly TextBlock _errorText;
    private readonly DispatcherTimer _timer;

    private nint _handle = nint.Zero;
    private WriteableBitmap? _bitmap;
    private ulong _lastGen = ulong.MaxValue;
    private uint _remoteW = 1280;
    private uint _remoteH = 800;
    private ushort _lastResizeW;
    private ushort _lastResizeH;
    private bool _connected;
    private byte _pressedButton;
    private string _lastLocalClip = "";
    private int _clipTick;
    private bool _disposed;

    public event Action<string>? BannerUpdated;
    public event Action? EditCredentialsRequested;

    public NativeRdpCanvas(string address, ushort port, string? domain, string username, string? password, bool enableTls, bool enableNla)
    {
        _address = address;
        _port = port == 0 ? (ushort)3389 : port;
        _domain = domain;
        _username = username;
        _password = password;
        _enableTls = enableTls;
        _enableNla = enableNla;

        IsTabStop = false;
        AllowFocusOnInteraction = true;

        _root = new Grid { Background = PureNeutralTokens.Brush("#161616") };

        _image = new Image { Stretch = Stretch.Uniform };
        _image.PointerMoved += OnPointerMoved;
        _image.PointerPressed += OnPointerPressed;
        _image.PointerReleased += OnPointerReleased;
        _image.PointerWheelChanged += OnPointerWheelChanged;

        _focusHost = new ContentControl
        {
            IsTabStop = true,
            AllowFocusOnInteraction = true,
            UseSystemFocusVisuals = false,
            XYFocusKeyboardNavigation = XYFocusKeyboardNavigationMode.Disabled,
            TabFocusNavigation = KeyboardNavigationMode.Once,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            VerticalContentAlignment = VerticalAlignment.Stretch,
            Content = _image,
        };
        _focusHost.PreviewKeyDown += OnKeyDown;
        _focusHost.PreviewKeyUp += OnKeyUp;
        _focusHost.CharacterReceived += OnCharacterReceived;
        _focusHost.SizeChanged += (_, _) => SendResizeIfNeeded();

        _connectingText = new TextBlock
        {
            Text = $"Connecting RDP ({(_enableTls ? "TLS" : "RAW")}{(_enableNla ? " + NLA" : "")}) to {_address}:{_port}…",
            Foreground = PureNeutralTokens.Brush("#E5E5E5"),
            FontSize = 13,
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        var connStack = new StackPanel { Spacing = 10, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        connStack.Children.Add(new ProgressRing { IsActive = true, Width = 32, Height = 32, Foreground = PureNeutralTokens.Brush("#22C55E") });
        connStack.Children.Add(_connectingText);
        _connectingOverlay = new Border
        {
            Background = PureNeutralTokens.Brush("#CC161616"),
            Child = connStack,
        };

        _errorText = new TextBlock
        {
            Foreground = PureNeutralTokens.Brush("#E5E5E5"),
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            FontSize = 12,
            TextWrapping = TextWrapping.Wrap,
            IsTextSelectionEnabled = true,
            MaxWidth = 460,
        };
        var errBtns = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, HorizontalAlignment = HorizontalAlignment.Center };
        var editBtn = new Button { Content = "Edit Credentials", Background = PureNeutralTokens.Brush("#232323"), BorderBrush = PureNeutralTokens.Brush("#333333"), Foreground = PureNeutralTokens.Brush("#E5E5E5") };
        editBtn.Click += (_, _) => EditCredentialsRequested?.Invoke();
        var noNlaBtn = new Button { Content = "Retry without NLA", Background = PureNeutralTokens.Brush("#78350F"), Foreground = PureNeutralTokens.Brush("#FFFFFF") };
        noNlaBtn.Click += (_, _) => { _enableNla = false; Connect(); };
        var retryBtn = new Button { Content = "Reconnect", Background = PureNeutralTokens.Brush("#22C55E"), Foreground = PureNeutralTokens.Brush("#0D0D0D"), FontWeight = Microsoft.UI.Text.FontWeights.SemiBold };
        retryBtn.Click += (_, _) => Connect();
        errBtns.Children.Add(editBtn);
        errBtns.Children.Add(noNlaBtn);
        errBtns.Children.Add(retryBtn);

        var errCard = new Border
        {
            Background = PureNeutralTokens.Brush("#222222"),
            BorderBrush = PureNeutralTokens.Brush("#E5484D"),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(20),
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
        };
        var errStack = new StackPanel { Spacing = 12 };
        errStack.Children.Add(new TextBlock { Text = "RDP Session Disconnected", Foreground = PureNeutralTokens.Brush("#E5484D"), FontSize = 15, FontWeight = Microsoft.UI.Text.FontWeights.Bold, HorizontalAlignment = HorizontalAlignment.Center });
        errStack.Children.Add(_errorText);
        errStack.Children.Add(errBtns);
        errCard.Child = errStack;
        _errorOverlay = new Border
        {
            Background = PureNeutralTokens.Brush("#CC161616"),
            Visibility = Visibility.Collapsed,
            Child = errCard,
        };

        _root.Children.Add(_focusHost);
        _root.Children.Add(_connectingOverlay);
        _root.Children.Add(_errorOverlay);
        Content = _root;

        _timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(33) };
        _timer.Tick += OnTick;

        Loaded += (_, _) => { if (_handle == nint.Zero && !_disposed) Connect(); };
        Unloaded += (_, _) => _timer.Stop();
    }

    public void Connect()
    {
        CloseHandle();
        _connected = false;
        _lastResizeW = 0;
        _lastResizeH = 0;
        _connectingOverlay.Visibility = Visibility.Visible;
        _errorOverlay.Visibility = Visibility.Collapsed;
        _connectingText.Text = $"Connecting RDP ({(_enableTls ? "TLS" : "RAW")}{(_enableNla ? " + NLA" : "")}) to {_address}:{_port}…";
        BannerUpdated?.Invoke($"RDP · {_username}@{_address}:{_port} · Connecting…");

        _handle = NativeBridge.RdpSessionOpen(
            _address,
            _port,
            string.IsNullOrWhiteSpace(_domain) ? null : _domain,
            _username,
            _password,
            1280,
            800,
            _enableTls ? (byte)1 : (byte)0,
            _enableNla ? (byte)1 : (byte)0);

        if (_handle != nint.Zero)
        {
            _timer.Start();
            _focusHost.Focus(FocusState.Programmatic);
        }
        else
        {
            ShowError("Failed to create RDP session handle.");
        }
    }

    private void ShowError(string message)
    {
        _connectingOverlay.Visibility = Visibility.Collapsed;
        _errorOverlay.Visibility = Visibility.Visible;
        _errorText.Text = message;
        BannerUpdated?.Invoke($"RDP · {_username}@{_address}:{_port} · Disconnected");
    }

    private void SendResizeIfNeeded()
    {
        if (_handle == nint.Zero || !_connected) return;
        var w = (int)Math.Floor(_focusHost.ActualWidth) & ~1;
        var h = (int)Math.Floor(_focusHost.ActualHeight);
        if (w < 320 || h < 200) return;
        var cw = (ushort)Math.Clamp(w, 320, 7680);
        var ch = (ushort)Math.Clamp(h, 200, 4320);
        if (Math.Abs(cw - _lastResizeW) < 16 && Math.Abs(ch - _lastResizeH) < 16) return;
        _lastResizeW = cw;
        _lastResizeH = ch;
        NativeBridge.RdpSessionResize(_handle, cw, ch);
    }

    private async void SyncClipboardBidirectionalAsync()
    {
        if (_handle == nint.Zero || !_connected) return;
        // Remote -> Local
        var remoteClip = NativeBridge.ConsumeString(NativeBridge.RdpSessionTakeClipboard(_handle));
        if (!string.IsNullOrEmpty(remoteClip) && remoteClip != _lastLocalClip)
        {
            _lastLocalClip = remoteClip;
            try
            {
                var pkg = new DataPackage();
                pkg.SetText(remoteClip);
                Clipboard.SetContent(pkg);
            }
            catch { }
            return;
        }
        // Local -> Remote
        try
        {
            var view = Clipboard.GetContent();
            if (view.Contains(StandardDataFormats.Text))
            {
                var localText = await view.GetTextAsync();
                if (!string.IsNullOrEmpty(localText) && localText != _lastLocalClip)
                {
                    _lastLocalClip = localText;
                    _ = NativeBridge.RdpSessionSetClipboard(_handle, localText);
                }
            }
        }
        catch { }
    }

    private unsafe void OnTick(object? sender, object e)
    {
        if (_disposed || _handle == nint.Zero)
        {
            _timer.Stop();
            return;
        }

        var lease = NativeBridge.RdpSessionLockFrame(_handle);
        try
        {
            if (lease.Pixels != nint.Zero && lease.Width > 0 && lease.Height > 0 && lease.DirtyGen != _lastGen)
            {
                _lastGen = lease.DirtyGen;
                _remoteW = lease.Width;
                _remoteH = lease.Height;
                var w = (int)lease.Width;
                var h = (int)lease.Height;
                if (_bitmap is null || _bitmap.PixelWidth != w || _bitmap.PixelHeight != h)
                {
                    _bitmap = new WriteableBitmap(w, h);
                    _image.Source = _bitmap;
                }
                var byteCount = w * h * 4;
                var bgra = new byte[byteCount];
                var src = (byte*)lease.Pixels;
                var stride = (int)lease.Stride;
                for (var y = 0; y < h; y++)
                {
                    var rowSrc = src + y * stride;
                    var rowDst = y * w * 4;
                    for (var x = 0; x < w; x++)
                    {
                        var si = x * 4;
                        var di = rowDst + si;
                        bgra[di] = rowSrc[si + 2];     // B
                        bgra[di + 1] = rowSrc[si + 1]; // G
                        bgra[di + 2] = rowSrc[si];     // R
                        bgra[di + 3] = 255;            // A
                    }
                }
                using var stream = _bitmap.PixelBuffer.AsStream();
                stream.Position = 0;
                stream.Write(bgra, 0, byteCount);
                _bitmap.Invalidate();
            }
        }
        finally
        {
            NativeBridge.RdpSessionUnlockFrame(lease);
        }

        var statusJson = NativeBridge.ConsumeString(NativeBridge.RdpSessionStatusJson(_handle));
        if (!string.IsNullOrWhiteSpace(statusJson))
        {
            try
            {
                using var doc = JsonDocument.Parse(statusJson);
                var root = doc.RootElement;
                var conn = root.TryGetProperty("connected", out var cEl) && cEl.ValueKind == JsonValueKind.True;
                var closed = root.TryGetProperty("closed", out var clEl) && clEl.ValueKind == JsonValueKind.True;
                var err = root.TryGetProperty("error", out var eEl) && eEl.ValueKind == JsonValueKind.String ? eEl.GetString() : null;
                var fp = root.TryGetProperty("cert_fingerprint", out var fEl) && fEl.ValueKind == JsonValueKind.String ? fEl.GetString() : null;
                if (conn && !_connected)
                {
                    _connected = true;
                    _connectingOverlay.Visibility = Visibility.Collapsed;
                    _errorOverlay.Visibility = Visibility.Collapsed;
                    SendResizeIfNeeded();
                }
                if (conn)
                {
                    var fpTag = string.IsNullOrWhiteSpace(fp) ? "" : $" · {fp[..Math.Min(18, fp.Length)]}";
                    BannerUpdated?.Invoke($"RDP · {_username}@{_address}:{_port} · {_remoteW}×{_remoteH} · {(_enableTls ? "TLS" : "RAW")}{(_enableNla ? "+NLA" : "")}{fpTag}");
                }
                else if (closed)
                {
                    _timer.Stop();
                    ShowError(string.IsNullOrWhiteSpace(err) ? "Remote desktop connection closed." : err);
                }
            }
            catch { }
        }

        _clipTick++;
        if (_connected && _clipTick % 20 == 0)
        {
            SyncClipboardBidirectionalAsync();
        }
    }

    private (ushort x, ushort y) MapPoint(PointerRoutedEventArgs e)
    {
        var pt = e.GetCurrentPoint(_image).Position;
        var aw = Math.Max(1.0, _image.ActualWidth);
        var ah = Math.Max(1.0, _image.ActualHeight);
        var rx = (ushort)Math.Clamp(Math.Round(pt.X / aw * _remoteW), 0, Math.Max(1, (int)_remoteW - 1));
        var ry = (ushort)Math.Clamp(Math.Round(pt.Y / ah * _remoteH), 0, Math.Max(1, (int)_remoteH - 1));
        return (rx, ry);
    }

    private void OnPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (_handle == nint.Zero || !_connected) return;
        var (x, y) = MapPoint(e);
        NativeBridge.RdpSessionSendMouse(_handle, 0, x, y, 0, 0);
    }

    private void FocusRdpHost()
    {
        if (_disposed) return;
        _focusHost.Focus(FocusState.Programmatic);
        DispatcherQueue?.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
        {
            if (!_disposed) _focusHost.Focus(FocusState.Programmatic);
        });
    }

    private void OnPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        e.Handled = true;
        FocusRdpHost();
        if (_handle == nint.Zero || !_connected) return;
        var (x, y) = MapPoint(e);
        var props = e.GetCurrentPoint(_image).Properties;
        byte btn = props.IsRightButtonPressed ? (byte)2 : (props.IsMiddleButtonPressed ? (byte)3 : (byte)1);
        _pressedButton = btn;
        NativeBridge.RdpSessionSendMouse(_handle, 1, x, y, btn, 0);
    }

    private void OnPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        e.Handled = true;
        FocusRdpHost();
        if (_handle == nint.Zero || !_connected) return;
        var (x, y) = MapPoint(e);
        var btn = _pressedButton != 0 ? _pressedButton : (byte)1;
        _pressedButton = 0;
        NativeBridge.RdpSessionSendMouse(_handle, 2, x, y, btn, 0);
    }

    private void OnPointerWheelChanged(object sender, PointerRoutedEventArgs e)
    {
        if (_handle == nint.Zero || !_connected) return;
        var (x, y) = MapPoint(e);
        var props = e.GetCurrentPoint(_image).Properties;
        var kind = props.IsHorizontalMouseWheel ? (byte)4 : (byte)3;
        var delta = (short)Math.Clamp(props.MouseWheelDelta, short.MinValue, short.MaxValue);
        NativeBridge.RdpSessionSendMouse(_handle, kind, x, y, 0, delta);
    }

    private void OnKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (_handle == nint.Zero || !_connected) return;
        if (TryMapVirtualKeyToXt(e.Key, out var sc, out var ext))
        {
            NativeBridge.RdpSessionSendKey(_handle, sc, ext, 1);
            e.Handled = true;
        }
    }

    private void OnKeyUp(object sender, KeyRoutedEventArgs e)
    {
        if (_handle == nint.Zero || !_connected) return;
        if (TryMapVirtualKeyToXt(e.Key, out var sc, out var ext))
        {
            NativeBridge.RdpSessionSendKey(_handle, sc, ext, 0);
            e.Handled = true;
        }
    }

    private void OnCharacterReceived(UIElement sender, CharacterReceivedRoutedEventArgs args)
    {
        if (_handle == nint.Zero || !_connected) return;
        var cu = (ushort)args.Character;
        if (cu >= 0x80)
        {
            NativeBridge.RdpSessionSendUnicode(_handle, cu, 1);
            NativeBridge.RdpSessionSendUnicode(_handle, cu, 0);
            args.Handled = true;
        }
    }

    private static bool TryMapVirtualKeyToXt(VirtualKey key, out byte scancode, out byte extended)
    {
        extended = 0;
        switch (key)
        {
            case VirtualKey.Escape: scancode = 0x01; return true;
            case VirtualKey.Number1: scancode = 0x02; return true;
            case VirtualKey.Number2: scancode = 0x03; return true;
            case VirtualKey.Number3: scancode = 0x04; return true;
            case VirtualKey.Number4: scancode = 0x05; return true;
            case VirtualKey.Number5: scancode = 0x06; return true;
            case VirtualKey.Number6: scancode = 0x07; return true;
            case VirtualKey.Number7: scancode = 0x08; return true;
            case VirtualKey.Number8: scancode = 0x09; return true;
            case VirtualKey.Number9: scancode = 0x0A; return true;
            case VirtualKey.Number0: scancode = 0x0B; return true;
            case VirtualKey.Back: scancode = 0x0E; return true;
            case VirtualKey.Tab: scancode = 0x0F; return true;
            case VirtualKey.Q: scancode = 0x10; return true;
            case VirtualKey.W: scancode = 0x11; return true;
            case VirtualKey.E: scancode = 0x12; return true;
            case VirtualKey.R: scancode = 0x13; return true;
            case VirtualKey.T: scancode = 0x14; return true;
            case VirtualKey.Y: scancode = 0x15; return true;
            case VirtualKey.U: scancode = 0x16; return true;
            case VirtualKey.I: scancode = 0x17; return true;
            case VirtualKey.O: scancode = 0x18; return true;
            case VirtualKey.P: scancode = 0x19; return true;
            case VirtualKey.Enter: scancode = 0x1C; return true;
            case VirtualKey.Control:
            case VirtualKey.LeftControl: scancode = 0x1D; return true;
            case VirtualKey.RightControl: scancode = 0x1D; extended = 1; return true;
            case VirtualKey.A: scancode = 0x1E; return true;
            case VirtualKey.S: scancode = 0x1F; return true;
            case VirtualKey.D: scancode = 0x20; return true;
            case VirtualKey.F: scancode = 0x21; return true;
            case VirtualKey.G: scancode = 0x22; return true;
            case VirtualKey.H: scancode = 0x23; return true;
            case VirtualKey.J: scancode = 0x24; return true;
            case VirtualKey.K: scancode = 0x25; return true;
            case VirtualKey.L: scancode = 0x26; return true;
            case VirtualKey.Shift:
            case VirtualKey.LeftShift: scancode = 0x2A; return true;
            case VirtualKey.RightShift: scancode = 0x36; return true;
            case VirtualKey.Z: scancode = 0x2C; return true;
            case VirtualKey.X: scancode = 0x2D; return true;
            case VirtualKey.C: scancode = 0x2E; return true;
            case VirtualKey.V: scancode = 0x2F; return true;
            case VirtualKey.B: scancode = 0x30; return true;
            case VirtualKey.N: scancode = 0x31; return true;
            case VirtualKey.M: scancode = 0x32; return true;
            case VirtualKey.Menu:
            case VirtualKey.LeftMenu: scancode = 0x38; return true;
            case VirtualKey.RightMenu: scancode = 0x38; extended = 1; return true;
            case VirtualKey.Space: scancode = 0x39; return true;
            case VirtualKey.CapitalLock: scancode = 0x3A; return true;
            case VirtualKey.F1: scancode = 0x3B; return true;
            case VirtualKey.F2: scancode = 0x3C; return true;
            case VirtualKey.F3: scancode = 0x3D; return true;
            case VirtualKey.F4: scancode = 0x3E; return true;
            case VirtualKey.F5: scancode = 0x3F; return true;
            case VirtualKey.F6: scancode = 0x40; return true;
            case VirtualKey.F7: scancode = 0x41; return true;
            case VirtualKey.F8: scancode = 0x42; return true;
            case VirtualKey.F9: scancode = 0x43; return true;
            case VirtualKey.F10: scancode = 0x44; return true;
            case VirtualKey.F11: scancode = 0x57; return true;
            case VirtualKey.F12: scancode = 0x58; return true;
            case VirtualKey.Home: scancode = 0x47; extended = 1; return true;
            case VirtualKey.Up: scancode = 0x48; extended = 1; return true;
            case VirtualKey.PageUp: scancode = 0x49; extended = 1; return true;
            case VirtualKey.Left: scancode = 0x4B; extended = 1; return true;
            case VirtualKey.Right: scancode = 0x4D; extended = 1; return true;
            case VirtualKey.End: scancode = 0x4F; extended = 1; return true;
            case VirtualKey.Down: scancode = 0x50; extended = 1; return true;
            case VirtualKey.PageDown: scancode = 0x51; extended = 1; return true;
            case VirtualKey.Insert: scancode = 0x52; extended = 1; return true;
            case VirtualKey.Delete: scancode = 0x53; extended = 1; return true;
            case VirtualKey.LeftWindows: scancode = 0x5B; extended = 1; return true;
            case VirtualKey.RightWindows: scancode = 0x5C; extended = 1; return true;
            case (VirtualKey)0xBD: scancode = 0x0C; return true;
            case (VirtualKey)0xBB: scancode = 0x0D; return true;
            case (VirtualKey)0xDB: scancode = 0x1A; return true;
            case (VirtualKey)0xDD: scancode = 0x1B; return true;
            case (VirtualKey)0xDC: scancode = 0x2B; return true;
            case (VirtualKey)0xBA: scancode = 0x27; return true;
            case (VirtualKey)0xDE: scancode = 0x28; return true;
            case (VirtualKey)0xC0: scancode = 0x29; return true;
            case (VirtualKey)0xBC: scancode = 0x33; return true;
            case (VirtualKey)0xBE: scancode = 0x34; return true;
            case (VirtualKey)0xBF: scancode = 0x35; return true;
            default: scancode = 0; return false;
        }
    }

    private void CloseHandle()
    {
        _timer.Stop();
        if (_handle != nint.Zero)
        {
            NativeBridge.RdpSessionFree(_handle);
            _handle = nint.Zero;
        }
        _connected = false;
        _lastGen = ulong.MaxValue;
    }

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        CloseHandle();
    }
}
