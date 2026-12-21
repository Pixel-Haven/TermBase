using System.Runtime.InteropServices;

namespace TermBase.WinUI.Interop;

/// <summary>
/// Exact 16-byte packed zero-copy terminal cell matching Rust `tb_term::TermCell`
/// and `core/crates/tb-ffi/include/termbase_ffi.h`.
/// </summary>
[StructLayout(LayoutKind.Sequential, Size = 16)]
public struct TbTermCell
{
    public uint Codepoint;
    public uint FgRgb;
    public uint BgRgb;
    public ushort Flags;
    public byte ColorMode;
    public byte Reserved;
}

[StructLayout(LayoutKind.Sequential)]
public struct TbTermFrameLease
{
    public nint Cells;
    public ushort Cols;
    public ushort Rows;
    public ushort CursorCol;
    public ushort CursorRow;
    public byte CursorVisible;
    public byte InAltScreen;
    public ulong DirtyGen;
    public nint GuardPtr;
}

/// <summary>
/// Native AOT-compatible source-generated P/Invoke bindings to Rust `tb_ffi.dll`.
/// </summary>
public static partial class NativeBridge
{
    private const string LibName = "tb_ffi";

    [LibraryImport(LibName, EntryPoint = "tb_abi_version")]
    public static partial uint AbiVersion();

    [LibraryImport(LibName, EntryPoint = "tb_term_new")]
    public static partial nint TermNew(ushort cols, ushort rows);

    [LibraryImport(LibName, EntryPoint = "tb_term_free")]
    public static partial void TermFree(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_term_feed")]
    public static unsafe partial void TermFeed(nint handle, byte* data, nuint len);

    [LibraryImport(LibName, EntryPoint = "tb_term_resize")]
    public static partial void TermResize(nint handle, ushort cols, ushort rows);

    [LibraryImport(LibName, EntryPoint = "tb_term_lock_frame")]
    public static partial TbTermFrameLease TermLockFrame(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_term_unlock_frame")]
    public static partial void TermUnlockFrame(TbTermFrameLease lease);

    [LibraryImport(LibName, EntryPoint = "tb_safemode_evaluate_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SafeModeEvaluateJson(string commandUtf8, byte envTier, byte safeModeLevel, byte biometricPolicy);

    [LibraryImport(LibName, EntryPoint = "tb_string_free")]
    public static partial void StringFree(nint ptr);
}
