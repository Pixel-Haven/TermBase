using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Text;
using System.Text.Json;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using TermBase.WinUI.Interop;
using TermBase.WinUI.Theme;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;
using Windows.UI.Core;

namespace TermBase.WinUI.Controls;

/// <summary>
/// Unified native Rust terminal I/O backend driving either Windows ConPTY (`tb-pty`)
/// or live interactive SSHv2 (`tb-ssh`) paired with Rust VT100/xterm-256color/truecolor `tb-term`.
/// Matches apple/Sources/TermBaseMac/NativeTerminalCanvas.swift 1:1.
/// </summary>
public sealed class LiveTerminalBackend : IDisposable
{
    public nint TermHandle { get; private set; }
    public nint PtyHandle { get; private set; }
    public nint SshHandle { get; private set; }
    public bool IsRemote { get; }
    public string Protocol { get; }
    private bool _disposed;

    public LiveTerminalBackend(string protocol, string address, ushort port, string username, string? password, string? keyPem, ushort cols, ushort rows)
    {
        Protocol = protocol;
        TermHandle = NativeBridge.TermNew(cols, rows);
        if (string.Equals(protocol, "local_pty", StringComparison.OrdinalIgnoreCase))
        {
            IsRemote = false;
            PtyHandle = NativeBridge.PtySpawn(null, cols, rows);
            if (PtyHandle == nint.Zero)
            {
                FeedText("\x1B[38;2;229;72;77mFailed to spawn local ConPTY shell.\r\n\x1B[0m");
            }
        }
        else if (string.Equals(protocol, "ssh", StringComparison.OrdinalIgnoreCase))
        {
            IsRemote = true;
            var actualPort = port == 0 ? (ushort)22 : port;
            var actualUser = string.IsNullOrWhiteSpace(username) ? Environment.UserName : username;
            FeedText($"\x1B[38;2;142;142;142mConnecting SSHv2 to {actualUser}@{address}:{actualPort}…\r\n\x1B[0m");
            SshHandle = NativeBridge.SshSessionOpen(address, actualPort, actualUser, password, keyPem, cols, rows);
            if (SshHandle == nint.Zero)
            {
                FeedText("\x1B[38;2;229;72;77mFailed to allocate SSH session handle.\r\n\x1B[0m");
            }
        }
        else
        {
            IsRemote = true;
            FeedText($"\x1B[38;2;217;119;6mProtocol {protocol} session configured for {address}.\r\nUse `termbase` CLI (in cli\\termbase.exe) for external SSM/kubectl/Mosh/Serial attach.\r\n\x1B[0m");
        }
    }

    public unsafe void FeedBytes(byte[] data, int len)
    {
        if (_disposed || TermHandle == nint.Zero || len <= 0) return;
        fixed (byte* ptr = data)
        {
            NativeBridge.TermFeed(TermHandle, ptr, (nuint)len);
        }
    }

    public void FeedText(string text)
    {
        var bytes = Encoding.UTF8.GetBytes(text);
        FeedBytes(bytes, bytes.Length);
    }

    public unsafe int ReadIntoTerm(byte[] scratch)
    {
        if (_disposed) return 0;
        nint n = 0;
        fixed (byte* ptr = scratch)
        {
            if (PtyHandle != nint.Zero)
                n = NativeBridge.PtyRead(PtyHandle, ptr, (nuint)scratch.Length);
            else if (SshHandle != nint.Zero)
                n = NativeBridge.SshSessionRead(SshHandle, ptr, (nuint)scratch.Length);
        }
        if (n > 0)
        {
            FeedBytes(scratch, (int)n);
            return (int)n;
        }
        return 0;
    }

    public unsafe void WriteBytes(byte[] data)
    {
        if (_disposed || data.Length == 0) return;
        fixed (byte* ptr = data)
        {
            if (PtyHandle != nint.Zero)
                _ = NativeBridge.PtyWrite(PtyHandle, ptr, (nuint)data.Length);
            else if (SshHandle != nint.Zero)
                _ = NativeBridge.SshSessionWrite(SshHandle, ptr, (nuint)data.Length);
        }
    }

    public void WriteText(string text) => WriteBytes(Encoding.UTF8.GetBytes(text));

    public void Resize(ushort cols, ushort rows)
    {
        if (_disposed || TermHandle == nint.Zero) return;
        NativeBridge.TermResize(TermHandle, cols, rows);
        if (PtyHandle != nint.Zero) _ = NativeBridge.PtyResize(PtyHandle, cols, rows);
        if (SshHandle != nint.Zero) _ = NativeBridge.SshSessionResize(SshHandle, cols, rows);
    }

    public bool IsLocalPtyClosed => PtyHandle != nint.Zero && NativeBridge.PtyIsClosed(PtyHandle) != 0;

    public (bool closed, string? fingerprint, string? error)? GetRemoteStatus()
    {
        if (_disposed || SshHandle == nint.Zero) return null;
        var closed = NativeBridge.SshSessionIsClosed(SshHandle) != 0;
        string? fp = null;
        string? err = null;
        var raw = NativeBridge.ConsumeString(NativeBridge.SshSessionStatusJson(SshHandle));
        if (!string.IsNullOrWhiteSpace(raw))
        {
            try
            {
                using var doc = JsonDocument.Parse(raw);
                if (doc.RootElement.TryGetProperty("fingerprint", out var fpEl) && fpEl.ValueKind == JsonValueKind.String)
                    fp = fpEl.GetString();
                if (doc.RootElement.TryGetProperty("error", out var errEl) && errEl.ValueKind == JsonValueKind.String)
                    err = errEl.GetString();
            }
            catch { }
        }
        return (closed, fp, err);
    }

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        if (PtyHandle != nint.Zero) { NativeBridge.PtyFree(PtyHandle); PtyHandle = nint.Zero; }
        if (SshHandle != nint.Zero) { NativeBridge.SshSessionFree(SshHandle); SshHandle = nint.Zero; }
        if (TermHandle != nint.Zero) { NativeBridge.TermFree(TermHandle); TermHandle = nint.Zero; }
    }
}

/// <summary>
/// Zero-dependency native WinUI 3 + Win32 GDI ClearType zero-copy VT100/xterm-256color/truecolor
/// terminal canvas locking Rust `tb-term` cells directly.
/// Supports full keyboard input, Ctrl+A..Z, arrows, Home/End/Delete/Tab/Esc, mouse drag selection,
/// Ctrl+Shift+C / Ctrl+Shift+V copy &amp; paste, dynamic resize, and Dark/Light pure-neutral palettes.
/// </summary>
public sealed class NativeTerminalCanvas : UserControl, IDisposable
{
    private static readonly uint[] Ansi16 =
    [
        0x1E1E1E, 0xE5484D, 0x22C55E, 0xD97706, 0x3B82F6, 0xA855F7, 0x06B6D4, 0xD4D4D4,
        0x666666, 0xFF6B6E, 0x4ADE80, 0xFBBF24, 0x60A5FA, 0xC084FC, 0x22D3EE, 0xFFFFFF,
    ];

    // Match macOS NativeTerminalCanvas 1:1 (13.0pt monospace, 18.5pt line height, 12x10 padding)
    private const double FontSizeDip = 13.0;
    private const double LineHeightDip = 18.5;
    private const double PadXDip = 12.0;
    private const double PadYDip = 10.0;

    private readonly LiveTerminalBackend _backend;
    private readonly Image _surface;
    private readonly Border _hitSurface;
    private readonly ContentControl _focusHost;
    private readonly DispatcherTimer _timer;
    private readonly byte[] _readBuf = new byte[16384];
    private ThemePalette _palette;
    private WriteableBitmap? _bitmap;
    private byte[]? _pixelStaging;
    private int[] _dxBuf = new int[512];
    private nint _hFontReg;
    private nint _hFontBold;
    private double _fontScale = 0.0;
    private int _cellWPx = 8;
    private int _cellHPx = 19;
    private int _textOffsetYPx = 2;
    private double _cellWDip = 7.8;
    private double _cellHDip = LineHeightDip;
    private int _bmpW;
    private int _bmpH;
    private ushort _lastCols = 100;
    private ushort _lastRows = 32;
    private ulong _lastRenderedGen = ulong.MaxValue;
    private bool _forceRedraw = true;
    private bool _isFocused;
    private bool _reportedClosed;
    private bool _disposed;
    private bool _xamlRootHooked;
    private long _lastPointerInteractMs;
    private (int row, int col)? _selStart;
    private (int row, int col)? _selEnd;
    private bool _selecting;

    public event Action<string>? FingerprintReceived;
    public event Action<ushort, ushort>? DimensionsChanged;
    public event Action<string?>? SessionClosed;

    public LiveTerminalBackend Backend => _backend;

    public NativeTerminalCanvas(LiveTerminalBackend backend, ThemePalette palette)
    {
        _backend = backend;
        _palette = palette;

        IsTabStop = false;
        AllowFocusOnInteraction = true;

        _surface = new Image
        {
            Stretch = Stretch.Fill,
            HorizontalAlignment = HorizontalAlignment.Left,
            VerticalAlignment = VerticalAlignment.Top,
            IsHitTestVisible = false,
        };
        _hitSurface = new Border
        {
            Background = PureNeutralTokens.Brush(palette.Canvas),
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalAlignment = VerticalAlignment.Stretch,
            Child = _surface,
        };
        _focusHost = new ContentControl
        {
            IsTabStop = true,
            AllowFocusOnInteraction = true,
            UseSystemFocusVisuals = false,
            XYFocusKeyboardNavigation = XYFocusKeyboardNavigationMode.Disabled,
            TabFocusNavigation = KeyboardNavigationMode.Once,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            VerticalContentAlignment = VerticalAlignment.Stretch,
            Background = PureNeutralTokens.Brush(palette.Canvas),
            Content = _hitSurface,
        };

        _focusHost.SizeChanged += OnSurfaceSizeChanged;
        _focusHost.GotFocus += (_, _) => { _isFocused = true; _forceRedraw = true; };
        _focusHost.LostFocus += (_, _) => { _isFocused = false; _forceRedraw = true; };
        _focusHost.LosingFocus += (_, args) =>
        {
            // Prevent WinUI 3's pointer-click focus unwind from clearing focus right after clicking the terminal.
            if (!_disposed && (_selecting || Environment.TickCount64 - _lastPointerInteractMs < 250) && args.NewFocusedElement is null)
            {
                args.TryCancel();
            }
        };
        _focusHost.PointerPressed += OnPointerPressed;
        _focusHost.PointerMoved += OnPointerMoved;
        _focusHost.PointerReleased += OnPointerReleased;
        _focusHost.PointerCanceled += OnPointerCanceled;
        _focusHost.PreviewKeyDown += OnKeyDown;
        _focusHost.CharacterReceived += OnCharacterReceived;

        Content = _focusHost;

        _timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(16) };
        _timer.Tick += OnPollTick;
        Loaded += (_, _) =>
        {
            if (!_xamlRootHooked && _focusHost.XamlRoot is not null)
            {
                _xamlRootHooked = true;
                _focusHost.XamlRoot.Changed += (_, _) =>
                {
                    _forceRedraw = true;
                    SyncResizeIfNeeded();
                };
            }
            if (!_disposed && !_reportedClosed) _timer.Start();
            SyncResizeIfNeeded();
            FocusTerminal();
        };
        Unloaded += (_, _) => _timer.Stop();
    }

    public void UpdateTheme(ThemePalette palette)
    {
        _palette = palette;
        var bg = PureNeutralTokens.Brush(palette.Canvas);
        _hitSurface.Background = bg;
        _focusHost.Background = bg;
        _forceRedraw = true;
    }

    public void FocusTerminal()
    {
        if (_disposed) return;
        _focusHost.Focus(FocusState.Programmatic);
        DispatcherQueue?.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low, () =>
        {
            if (!_disposed) _focusHost.Focus(FocusState.Programmatic);
        });
    }

    private void OnSurfaceSizeChanged(object sender, SizeChangedEventArgs e)
    {
        SyncResizeIfNeeded();
    }

    private void SyncResizeIfNeeded()
    {
        var aw = _focusHost.ActualWidth;
        var ah = _focusHost.ActualHeight;
        if (double.IsNaN(aw) || double.IsInfinity(aw) || double.IsNaN(ah) || double.IsInfinity(ah)) return;
        if (aw < 60 || ah < 40) return;

        var cellW = Math.Max(6.0, _cellWDip);
        var cellH = Math.Max(12.0, _cellHDip);
        var cols = (ushort)Math.Clamp((int)Math.Floor((aw - PadXDip * 2.0) / cellW), 20, 400);
        var rows = (ushort)Math.Clamp((int)Math.Floor((ah - PadYDip * 2.0) / cellH), 6, 160);
        if (cols != _lastCols || rows != _lastRows)
        {
            _lastCols = cols;
            _lastRows = rows;
            _backend.Resize(cols, rows);
            DimensionsChanged?.Invoke(cols, rows);
            _forceRedraw = true;
        }
        var scale = Math.Max(1.0, _focusHost.XamlRoot?.RasterizationScale ?? 1.0);
        var physW = Math.Clamp((int)Math.Round(aw * scale), 64, 8192);
        var physH = Math.Clamp((int)Math.Round(ah * scale), 64, 8192);
        if (physW != _bmpW || physH != _bmpH || Math.Abs(scale - _fontScale) > 0.01)
        {
            _forceRedraw = true;
        }
    }

    private void OnPointerPressed(object sender, PointerRoutedEventArgs e)
    {
        e.Handled = true;
        _lastPointerInteractMs = Environment.TickCount64;
        _focusHost.CapturePointer(e.Pointer);
        FocusTerminal();
        var pt = e.GetCurrentPoint(_focusHost).Position;
        var col = Math.Max(0, (int)Math.Floor((pt.X - PadXDip) / Math.Max(6.0, _cellWDip)));
        var row = Math.Max(0, (int)Math.Floor((pt.Y - PadYDip) / Math.Max(12.0, _cellHDip)));
        _selStart = (row, col);
        _selEnd = (row, col);
        _selecting = true;
        _forceRedraw = true;
    }

    private void OnPointerMoved(object sender, PointerRoutedEventArgs e)
    {
        if (!_selecting) return;
        e.Handled = true;
        var pt = e.GetCurrentPoint(_focusHost).Position;
        var col = Math.Max(0, (int)Math.Floor((pt.X - PadXDip) / Math.Max(6.0, _cellWDip)));
        var row = Math.Max(0, (int)Math.Floor((pt.Y - PadYDip) / Math.Max(12.0, _cellHDip)));
        _selEnd = (row, col);
        _forceRedraw = true;
    }

    private void OnPointerReleased(object sender, PointerRoutedEventArgs e)
    {
        e.Handled = true;
        _lastPointerInteractMs = Environment.TickCount64;
        _selecting = false;
        try { _focusHost.ReleasePointerCapture(e.Pointer); } catch { }
        FocusTerminal();
    }

    private void OnPointerCanceled(object sender, PointerRoutedEventArgs e)
    {
        _selecting = false;
        try { _focusHost.ReleasePointerCapture(e.Pointer); } catch { }
    }

    private async void OnKeyDown(object sender, KeyRoutedEventArgs e)
    {
        var ctrl = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(CoreVirtualKeyStates.Down);
        var shift = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(CoreVirtualKeyStates.Down);

        if (ctrl && shift && e.Key == VirtualKey.C)
        {
            CopySelectionToClipboard();
            e.Handled = true;
            return;
        }
        if (ctrl && shift && e.Key == VirtualKey.V)
        {
            await PasteClipboardAsync();
            e.Handled = true;
            return;
        }

        string? seq = e.Key switch
        {
            VirtualKey.Up => "\x1B[A",
            VirtualKey.Down => "\x1B[B",
            VirtualKey.Right => "\x1B[C",
            VirtualKey.Left => "\x1B[D",
            VirtualKey.Escape => "\x1B",
            VirtualKey.Tab => "\t",
            VirtualKey.Back => "\x7F",
            VirtualKey.Delete => "\x1B[3~",
            VirtualKey.Home => "\x1B[H",
            VirtualKey.End => "\x1B[F",
            VirtualKey.PageUp => "\x1B[5~",
            VirtualKey.PageDown => "\x1B[6~",
            VirtualKey.Enter => "\r",
            VirtualKey.F1 => "\x1BOP",
            VirtualKey.F2 => "\x1BOQ",
            VirtualKey.F3 => "\x1BOR",
            VirtualKey.F4 => "\x1BOS",
            VirtualKey.F5 => "\x1B[15~",
            VirtualKey.F6 => "\x1B[17~",
            VirtualKey.F7 => "\x1B[18~",
            VirtualKey.F8 => "\x1B[19~",
            VirtualKey.F9 => "\x1B[20~",
            VirtualKey.F10 => "\x1B[21~",
            VirtualKey.F11 => "\x1B[23~",
            VirtualKey.F12 => "\x1B[24~",
            _ => null,
        };
        if (seq is not null)
        {
            _backend.WriteText(seq);
            e.Handled = true;
            return;
        }

        if (ctrl && !shift && e.Key >= VirtualKey.A && e.Key <= VirtualKey.Z)
        {
            // Keep app shortcuts Ctrl+K / Ctrl+W / Ctrl+T / Ctrl+B / Ctrl+D / Ctrl+N / Ctrl+, working unless terminal wants Ctrl+C/D/Z/L/R/A/E/U/W
            // Wait: standard terminal Ctrl+A..Z sends 0x01..0x1A so users can Ctrl+C, Ctrl+D, Ctrl+L, Ctrl+Z, Ctrl+R in shell!
            var code = (byte)(e.Key - VirtualKey.A + 1);
            if (e.Key != VirtualKey.K && e.Key != VirtualKey.B && e.Key != VirtualKey.T && e.Key != VirtualKey.N)
            {
                _backend.WriteBytes([code]);
                e.Handled = true;
            }
        }
    }

    private void OnCharacterReceived(UIElement sender, CharacterReceivedRoutedEventArgs args)
    {
        var ch = args.Character;
        if (ch < 0x20 || ch == 0x7F) return;
        _backend.WriteText(ch.ToString());
        args.Handled = true;
    }

    public unsafe void CopySelectionToClipboard()
    {
        if (_selStart is null || _selEnd is null || _selStart == _selEnd || _backend.TermHandle == nint.Zero) return;
        var (s, e) = NormalizeSelection(_selStart.Value, _selEnd.Value);
        var metricsChanged = false;
        if (NativeBridge.TermLockFrameOut(_backend.TermHandle, out var lease) != 0)
        {
            NativeBridge.TermUnlockFramePtr(ref lease);
            return;
        }
        try
        {
            if (lease.Cells == nint.Zero || lease.Cols == 0 || lease.Rows == 0) return;
            var cells = (TbTermCell*)lease.Cells;
            var sb = new StringBuilder();
            var rMax = Math.Min(e.row, lease.Rows - 1);
            for (var r = Math.Max(0, s.row); r <= rMax; r++)
            {
                var cStart = r == s.row ? Math.Clamp(s.col, 0, lease.Cols) : 0;
                var cEnd = r == e.row ? Math.Clamp(e.col, 0, lease.Cols) : lease.Cols;
                var line = new StringBuilder();
                for (var c = cStart; c < cEnd; c++)
                {
                    var cp = cells[r * lease.Cols + c].Codepoint;
                    line.Append(cp >= 0x20 && cp <= 0x10FFFF ? char.ConvertFromUtf32((int)cp) : " ");
                }
                if (sb.Length > 0) sb.Append('\n');
                sb.Append(line.ToString().TrimEnd());
            }
            var text = sb.ToString();
            if (!string.IsNullOrEmpty(text))
            {
                var pkg = new DataPackage();
                pkg.SetText(text);
                Clipboard.SetContent(pkg);
            }
        }
        catch { }
        finally
        {
            NativeBridge.TermUnlockFramePtr(ref lease);
        }

        // Resize terminal AFTER releasing the frame lock (prevents re-entrant Rust mutex deadlock!)
        if (metricsChanged)
        {
            SyncResizeIfNeeded();
        }
    }

    public async Task PasteClipboardAsync()
    {
        try
        {
            var view = Clipboard.GetContent();
            if (view.Contains(StandardDataFormats.Text))
            {
                var text = await view.GetTextAsync();
                if (!string.IsNullOrEmpty(text))
                {
                    _backend.WriteText(text);
                }
            }
        }
        catch { }
    }

    private void OnPollTick(object? sender, object e)
    {
        if (_disposed) return;
        try
        {
            var totalRead = 0;
            for (var i = 0; i < 4; i++)
            {
                var n = _backend.ReadIntoTerm(_readBuf);
                if (n <= 0) break;
                totalRead += n;
            }
            if (totalRead > 0) _forceRedraw = true;

            if (_backend.PtyHandle != nint.Zero && _backend.IsLocalPtyClosed && !_reportedClosed)
            {
                _backend.ReadIntoTerm(_readBuf);
                _reportedClosed = true;
                _timer.Stop();
                RenderFrame();
                SessionClosed?.Invoke(null);
                return;
            }

            var st = _backend.GetRemoteStatus();
            if (st is not null)
            {
                if (!string.IsNullOrWhiteSpace(st.Value.fingerprint))
                    FingerprintReceived?.Invoke(st.Value.fingerprint!);
                if (st.Value.closed && !_reportedClosed)
                {
                    _reportedClosed = true;
                    _timer.Stop();
                    if (!string.IsNullOrWhiteSpace(st.Value.error))
                    {
                        _backend.FeedText($"\r\n\x1B[38;2;229;72;77m[SSH closed: {st.Value.error}]\x1B[0m\r\n");
                        _forceRedraw = true;
                        RenderFrame();
                        SessionClosed?.Invoke(st.Value.error);
                    }
                    else
                    {
                        RenderFrame();
                        SessionClosed?.Invoke(null);
                    }
                    return;
                }
            }

            RenderFrame();
        }
        catch { }
    }

    private unsafe bool EnsureScaledFonts(nint hdc, double scale)
    {
        if (_hFontReg != nint.Zero && _hFontBold != nint.Zero && Math.Abs(scale - _fontScale) <= 0.01)
            return false;

        if (_hFontReg != nint.Zero) { Gdi32.DeleteObject(_hFontReg); _hFontReg = nint.Zero; }
        if (_hFontBold != nint.Zero) { Gdi32.DeleteObject(_hFontBold); _hFontBold = nint.Zero; }

        // Negative height in Win32 GDI = exact character em-height in physical pixels (matches macOS 13.0pt 1:1)
        var fontHeightPx = -Math.Max(10, (int)Math.Round(FontSizeDip * scale));
        string chosenFace = "Consolas";
        string[] preferredFaces = ["JetBrains Mono", "Cascadia Mono", "Consolas"];
        var faceBuf = stackalloc char[64];
        foreach (var candidate in preferredFaces)
        {
            var probe = Gdi32.CreateFontW(fontHeightPx, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0x31, candidate);
            if (probe == nint.Zero) continue;
            var prev = Gdi32.SelectObject(hdc, probe);
            var n = Gdi32.GetTextFaceW(hdc, 64, faceBuf);
            Gdi32.SelectObject(hdc, prev);
            Gdi32.DeleteObject(probe);
            if (n > 0 && new string(faceBuf, 0, n).TrimEnd('\0').Equals(candidate, StringComparison.OrdinalIgnoreCase))
            {
                chosenFace = candidate;
                break;
            }
        }

        // ClearType (5) + FIXED_PITCH | FF_MODERN (0x31)
        _hFontReg = Gdi32.CreateFontW(fontHeightPx, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0x31, chosenFace);
        _hFontBold = Gdi32.CreateFontW(fontHeightPx, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0x31, chosenFace);
        _fontScale = scale;

        var prevFont = Gdi32.SelectObject(hdc, _hFontReg);
        const string sample = "MMMMMMMMMM";
        fixed (char* sPtr = sample)
        {
            if (Gdi32.GetTextExtentPoint32W(hdc, sPtr, sample.Length, out var sz10) && sz10.cx > 0 && sz10.cy > 0)
            {
                _cellWPx = Math.Max(6, (int)Math.Round(sz10.cx / (double)sample.Length));
                _cellHPx = Math.Max(sz10.cy + (int)Math.Round(3.0 * scale), (int)Math.Round(LineHeightDip * scale));
                _textOffsetYPx = Math.Max(0, (_cellHPx - sz10.cy) / 2);
            }
            else
            {
                _cellWPx = Math.Max(6, (int)Math.Round(7.8 * scale));
                _cellHPx = Math.Max(14, (int)Math.Round(LineHeightDip * scale));
                _textOffsetYPx = Math.Max(1, (int)Math.Round(2.0 * scale));
            }
        }
        Gdi32.SelectObject(hdc, prevFont);

        var prevWDip = _cellWDip;
        var prevHDip = _cellHDip;
        _cellWDip = _cellWPx / scale;
        _cellHDip = _cellHPx / scale;
        return Math.Abs(_cellWDip - prevWDip) > 0.05 || Math.Abs(_cellHDip - prevHDip) > 0.05;
    }

    private unsafe void RenderFrame()
    {
        if (_disposed || _backend.TermHandle == nint.Zero) return;
        var aw = _focusHost.ActualWidth;
        var ah = _focusHost.ActualHeight;
        if (double.IsNaN(aw) || double.IsInfinity(aw) || double.IsNaN(ah) || double.IsInfinity(ah)) return;
        if (aw < 64 || ah < 40) return;

        var scale = Math.Max(1.0, _focusHost.XamlRoot?.RasterizationScale ?? 1.0);
        var w = Math.Clamp((int)Math.Round(aw * scale), 64, 8192);
        var h = Math.Clamp((int)Math.Round(ah * scale), 64, 8192);

        var metricsChanged = false;
        if (NativeBridge.TermLockFrameOut(_backend.TermHandle, out var lease) != 0)
        {
            NativeBridge.TermUnlockFramePtr(ref lease);
            return;
        }
        try
        {
            if (lease.Cells == nint.Zero || lease.Cols == 0 || lease.Rows == 0) return;
            if (!_forceRedraw && lease.DirtyGen == _lastRenderedGen && w == _bmpW && h == _bmpH && Math.Abs(scale - _fontScale) <= 0.01)
                return;
            _lastRenderedGen = lease.DirtyGen;
            _forceRedraw = false;

            if (_bitmap is null || _bmpW != w || _bmpH != h)
            {
                _bitmap = new WriteableBitmap(w, h);
                _bmpW = w;
                _bmpH = h;
                _surface.Source = _bitmap;
            }
            _surface.Width = aw;
            _surface.Height = ah;

            var bgRgb = PureNeutralTokens.ParseRgb24(_palette.Canvas);
            var fgRgb = PureNeutralTokens.ParseRgb24(_palette.Text);
            var selRgb = _palette.IsDark ? 0x4A4A4Au : 0xC8C8C8u;
            var cursorRgb = 0x22C55Eu;

            var hdc = Gdi32.CreateCompatibleDC(nint.Zero);
            if (hdc == nint.Zero) return;

            var bmi = new Gdi32.BITMAPINFO
            {
                biSize = Marshal.SizeOf<Gdi32.BITMAPINFOHEADER>(),
                biWidth = w,
                biHeight = -h, // top-down DIB
                biPlanes = 1,
                biBitCount = 32,
                biCompression = 0, // BI_RGB
            };
            var hDib = Gdi32.CreateDIBSection(hdc, ref bmi, 0, out var dibBits, nint.Zero, 0);
            if (hDib == nint.Zero || dibBits == nint.Zero)
            {
                Gdi32.DeleteDC(hdc);
                return;
            }

            var oldBmp = Gdi32.SelectObject(hdc, hDib);
            metricsChanged = EnsureScaledFonts(hdc, scale);
            var oldFont = Gdi32.SelectObject(hdc, _hFontReg);
            Gdi32.SetBkMode(hdc, 1); // TRANSPARENT

            var padXPx = (int)Math.Round(PadXDip * scale);
            var padYPx = (int)Math.Round(PadYDip * scale);
            var cellW = _cellWPx;
            var cellH = _cellHPx;
            var strokePx = Math.Max(1, (int)Math.Round(scale));

            try
            {
                FillGdiRect(hdc, 0, 0, w, h, bgRgb);

                var cells = (TbTermCell*)lease.Cells;
                var cols = (int)lease.Cols;
                var rows = (int)lease.Rows;
                var totalCells = cols * rows;
                (int row, int col)? normStart = null;
                (int row, int col)? normEnd = null;
                if (_selStart is not null && _selEnd is not null && _selStart != _selEnd)
                {
                    var (ns, ne) = NormalizeSelection(_selStart.Value, _selEnd.Value);
                    normStart = ns;
                    normEnd = ne;
                }

                if (_dxBuf.Length < cols)
                    _dxBuf = new int[Math.Max(cols, 512)];
                for (var i = 0; i < cols; i++) _dxBuf[i] = cellW;

                for (var r = 0; r < rows; r++)
                {
                    var y = padYPx + r * cellH;
                    if (y >= h) break;
                    var rowBase = r * cols;
                    if (rowBase + cols > totalCells) break;

                    // Draw cell backgrounds, selection, and cursor
                    for (var c = 0; c < cols; c++)
                    {
                        var x = padXPx + c * cellW;
                        if (x >= w) break;
                        var cell = cells[rowBase + c];
                        var isSel = normStart is not null && normEnd is not null
                            && !(r < normStart.Value.row || r > normEnd.Value.row
                                || (r == normStart.Value.row && c < normStart.Value.col)
                                || (r == normEnd.Value.row && c >= normEnd.Value.col));
                        var isCursor = lease.CursorVisible != 0 && r == lease.CursorRow && c == lease.CursorCol;

                        if (isCursor)
                        {
                            if (_isFocused)
                            {
                                FillGdiRect(hdc, x, y + strokePx, cellW, cellH - strokePx * 2, cursorRgb);
                            }
                            else
                            {
                                FillGdiRect(hdc, x, y + strokePx, cellW, strokePx, cursorRgb);
                                FillGdiRect(hdc, x, y + cellH - strokePx * 2, cellW, strokePx, cursorRgb);
                                FillGdiRect(hdc, x, y + strokePx, strokePx, cellH - strokePx * 2, cursorRgb);
                                FillGdiRect(hdc, x + cellW - strokePx, y + strokePx, strokePx, cellH - strokePx * 2, cursorRgb);
                            }
                        }
                        else if (isSel)
                        {
                            FillGdiRect(hdc, x, y, cellW, cellH, selRgb);
                        }
                        else
                        {
                            var bgMode = (byte)((cell.ColorMode >> 4) & 0x0F);
                            if (bgMode != 0)
                            {
                                var cellBg = ResolveRgb(cell.BgRgb, bgMode, bgRgb);
                                FillGdiRect(hdc, x, y, cellW, cellH, cellBg);
                            }
                        }
                    }

                    // Batch contiguous same-style text runs with explicit lpDx locking EVERY glyph to exact cellW!
                    var cIdx = 0;
                    while (cIdx < cols)
                    {
                        var first = cells[rowBase + cIdx];
                        var fgMode = (byte)(first.ColorMode & 0x0F);
                        var bold = (first.Flags & 1) != 0;
                        var sb = new StringBuilder();
                        var endIdx = cIdx;
                        while (endIdx < cols)
                        {
                            var cur = cells[rowBase + endIdx];
                            if ((byte)(cur.ColorMode & 0x0F) != fgMode || cur.FgRgb != first.FgRgb || ((cur.Flags & 1) != 0) != bold)
                                break;
                            var cp = cur.Codepoint;
                            sb.Append(cp >= 0x20 && cp <= 0xFFFF ? (char)cp : ' ');
                            endIdx++;
                        }
                        var runStr = sb.ToString().TrimEnd();
                        if (runStr.Length > 0)
                        {
                            var fgColor = ResolveRgb(first.FgRgb, fgMode, fgRgb);
                            Gdi32.SelectObject(hdc, bold ? _hFontBold : _hFontReg);
                            Gdi32.SetTextColor(hdc, RgbToColorRef(fgColor));
                            fixed (char* strPtr = runStr)
                            fixed (int* dxPtr = _dxBuf)
                            {
                                Gdi32.ExtTextOutW(hdc, padXPx + cIdx * cellW, y + _textOffsetYPx, 0, nint.Zero, strPtr, (uint)runStr.Length, dxPtr);
                            }
                        }
                        cIdx = endIdx;
                    }
                }

                Gdi32.GdiFlush();

                // Set alpha byte = 0xFF across DIB so WinUI premultiplied BGRA renders crisply opaque
                var pixelCount = w * h;
                var px = (uint*)dibBits;
                for (var i = 0; i < pixelCount; i++)
                {
                    px[i] |= 0xFF000000u;
                }

                var byteLen = pixelCount * 4;
                if (_pixelStaging is null || _pixelStaging.Length != byteLen)
                    _pixelStaging = new byte[byteLen];
                Marshal.Copy(dibBits, _pixelStaging, 0, byteLen);
                using (var stream = _bitmap.PixelBuffer.AsStream())
                {
                    stream.Position = 0;
                    stream.Write(_pixelStaging, 0, byteLen);
                }
                _bitmap.Invalidate();
            }
            finally
            {
                Gdi32.SelectObject(hdc, oldFont);
                Gdi32.SelectObject(hdc, oldBmp);
                Gdi32.DeleteObject(hDib);
                Gdi32.DeleteDC(hdc);
            }
        }
        catch { }
        finally
        {
            NativeBridge.TermUnlockFramePtr(ref lease);
        }

        // Resize terminal AFTER releasing the frame lock (prevents re-entrant Rust mutex deadlock!)
        if (metricsChanged)
        {
            SyncResizeIfNeeded();
        }
    }

    private static uint ResolveRgb(uint val, byte mode, uint fallback)
    {
        if (mode == 2) return val & 0x00FFFFFFu;
        if (mode == 1)
        {
            var idx = (int)(val & 0xFF);
            if (idx < 16) return Ansi16[idx];
            if (idx < 232)
            {
                var n = idx - 16;
                var r = n / 36;
                var g = (n % 36) / 6;
                var b = n % 6;
                var rc = r == 0 ? 0u : (uint)(55 + r * 40);
                var gc = g == 0 ? 0u : (uint)(55 + g * 40);
                var bc = b == 0 ? 0u : (uint)(55 + b * 40);
                return (rc << 16) | (gc << 8) | bc;
            }
            var gray = (uint)(8 + (idx - 232) * 10);
            return (gray << 16) | (gray << 8) | gray;
        }
        return fallback;
    }

    private static uint RgbToColorRef(uint rgb)
    {
        var r = (rgb >> 16) & 0xFF;
        var g = (rgb >> 8) & 0xFF;
        var b = rgb & 0xFF;
        return r | (g << 8) | (b << 16);
    }

    private static void FillGdiRect(nint hdc, int x, int y, int w, int h, uint rgb)
    {
        var brush = Gdi32.CreateSolidBrush(RgbToColorRef(rgb));
        var rect = new Gdi32.RECT { left = x, top = y, right = x + w, bottom = y + h };
        Gdi32.FillRect(hdc, ref rect, brush);
        Gdi32.DeleteObject(brush);
    }

    private static ((int row, int col), (int row, int col)) NormalizeSelection((int row, int col) a, (int row, int col) b)
        => (a.row < b.row || (a.row == b.row && a.col <= b.col)) ? (a, b) : (b, a);

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        _timer.Stop();
        if (_hFontReg != nint.Zero) { Gdi32.DeleteObject(_hFontReg); _hFontReg = nint.Zero; }
        if (_hFontBold != nint.Zero) { Gdi32.DeleteObject(_hFontBold); _hFontBold = nint.Zero; }
        _pixelStaging = null;
        _backend.Dispose();
    }

    private static class Gdi32
    {
        [StructLayout(LayoutKind.Sequential)]
        public struct BITMAPINFOHEADER
        {
            public int biSize;
            public int biWidth;
            public int biHeight;
            public ushort biPlanes;
            public ushort biBitCount;
            public uint biCompression;
            public uint biSizeImage;
            public int biXPelsPerMeter;
            public int biYPelsPerMeter;
            public uint biClrUsed;
            public uint biClrImportant;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct BITMAPINFO
        {
            public int biSize;
            public int biWidth;
            public int biHeight;
            public ushort biPlanes;
            public ushort biBitCount;
            public uint biCompression;
            public uint biSizeImage;
            public int biXPelsPerMeter;
            public int biYPelsPerMeter;
            public uint biClrUsed;
            public uint biClrImportant;
            public uint bmiColors;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct RECT
        {
            public int left;
            public int top;
            public int right;
            public int bottom;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct SIZE
        {
            public int cx;
            public int cy;
        }

        [DllImport("gdi32.dll")]
        public static extern nint CreateCompatibleDC(nint hdc);

        [DllImport("gdi32.dll")]
        public static extern bool DeleteDC(nint hdc);

        [DllImport("gdi32.dll")]
        public static extern nint CreateDIBSection(nint hdc, ref BITMAPINFO pbmi, uint usage, out nint ppvBits, nint hSection, uint offset);

        [DllImport("gdi32.dll")]
        public static extern nint SelectObject(nint hdc, nint h);

        [DllImport("gdi32.dll")]
        public static extern bool DeleteObject(nint ho);

        [DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
        public static extern nint CreateFontW(int cHeight, int cWidth, int cEscapement, int cOrientation, int cWeight, uint bItalic, uint bUnderline, uint bStrikeOut, uint iCharSet, uint iOutPrecision, uint iClipPrecision, uint iQuality, uint iPitchAndFamily, string pszFaceName);

        [DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
        public static extern unsafe int GetTextFaceW(nint hdc, int c, char* lpName);

        [DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
        public static extern unsafe bool GetTextExtentPoint32W(nint hdc, char* lpString, int c, out SIZE psizl);

        [DllImport("gdi32.dll")]
        public static extern uint SetTextColor(nint hdc, uint color);

        [DllImport("gdi32.dll")]
        public static extern int SetBkMode(nint hdc, int mode);

        [DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
        public static extern unsafe bool ExtTextOutW(nint hdc, int x, int y, uint options, nint lprect, char* lpString, uint c, int* lpDx);

        [DllImport("gdi32.dll")]
        public static extern nint CreateSolidBrush(uint color);

        [DllImport("gdi32.dll")]
        public static extern bool GdiFlush();

        [DllImport("user32.dll")]
        public static extern int FillRect(nint hDC, ref RECT lprc, nint hbr);
    }
}
