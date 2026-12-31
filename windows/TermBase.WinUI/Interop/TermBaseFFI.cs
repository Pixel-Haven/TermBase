using System.Runtime.InteropServices;

namespace TermBase.WinUI.Interop;

/// <summary>
/// Exact 16-byte packed zero-copy terminal cell matching Rust `tb_term::TermCell`
/// and `core/crates/tb-ffi/include/termbase_ffi.h` (ABI v2).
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

[StructLayout(LayoutKind.Sequential)]
public struct TbRdpFrameLease
{
    public nint Pixels;
    public uint Width;
    public uint Height;
    public uint Stride;
    public ulong DirtyGen;
    public nint GuardPtr;
}

/// <summary>
/// Source-generated P/Invoke bindings to Rust `tb_ffi.dll` (ABI v2).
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

    [LibraryImport(LibName, EntryPoint = "tb_term_lock_frame_out")]
    public static partial int TermLockFrameOut(nint handle, out TbTermFrameLease outLease);

    [LibraryImport(LibName, EntryPoint = "tb_term_unlock_frame_ptr")]
    public static partial void TermUnlockFramePtr(ref TbTermFrameLease lease);

    [LibraryImport(LibName, EntryPoint = "tb_pty_spawn", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint PtySpawn(string? shellUtf8, ushort cols, ushort rows);

    [LibraryImport(LibName, EntryPoint = "tb_pty_read")]
    public static unsafe partial nint PtyRead(nint handle, byte* outBuf, nuint cap);

    [LibraryImport(LibName, EntryPoint = "tb_pty_write")]
    public static unsafe partial int PtyWrite(nint handle, byte* data, nuint len);

    [LibraryImport(LibName, EntryPoint = "tb_pty_resize")]
    public static partial int PtyResize(nint handle, ushort cols, ushort rows);

    [LibraryImport(LibName, EntryPoint = "tb_pty_is_closed")]
    public static partial byte PtyIsClosed(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_pty_free")]
    public static partial void PtyFree(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_safemode_evaluate_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SafeModeEvaluateJson(string commandUtf8, byte envTier, byte safeModeLevel, byte biometricPolicy);

    [LibraryImport(LibName, EntryPoint = "tb_storage_default_path")]
    public static partial nint StorageDefaultPath();

    [LibraryImport(LibName, EntryPoint = "tb_storage_load_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint StorageLoadJson(string? pathUtf8);

    [LibraryImport(LibName, EntryPoint = "tb_storage_save_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint StorageSaveJson(string? pathUtf8, string jsonUtf8);

    [LibraryImport(LibName, EntryPoint = "tb_secret_set_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SecretSetJson(string? vaultPathUtf8, string namespaceUtf8, string accountUtf8, string valueUtf8);

    [LibraryImport(LibName, EntryPoint = "tb_secret_get_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SecretGetJson(string? vaultPathUtf8, string namespaceUtf8, string accountUtf8);

    [LibraryImport(LibName, EntryPoint = "tb_secret_delete_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SecretDeleteJson(string? vaultPathUtf8, string namespaceUtf8, string accountUtf8);

    [LibraryImport(LibName, EntryPoint = "tb_import_formats_json")]
    public static partial nint ImportFormatsJson();

    [LibraryImport(LibName, EntryPoint = "tb_import_discover_local_json")]
    public static partial nint ImportDiscoverLocalJson();

    [LibraryImport(LibName, EntryPoint = "tb_import_parse_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint ImportParseJson(string formatUtf8, string contentUtf8, string? filenameUtf8, string? vaultIdUtf8);

    [LibraryImport(LibName, EntryPoint = "tb_serial_list_ports_json")]
    public static partial nint SerialListPortsJson();

    [LibraryImport(LibName, EntryPoint = "tb_ssh_session_open", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SshSessionOpen(string host, ushort port, string user, string? password, string? keyPem, ushort cols, ushort rows);

    [LibraryImport(LibName, EntryPoint = "tb_ssh_session_read")]
    public static unsafe partial nint SshSessionRead(nint handle, byte* outBuf, nuint cap);

    [LibraryImport(LibName, EntryPoint = "tb_ssh_session_write")]
    public static unsafe partial int SshSessionWrite(nint handle, byte* data, nuint len);

    [LibraryImport(LibName, EntryPoint = "tb_ssh_session_resize")]
    public static partial int SshSessionResize(nint handle, ushort cols, ushort rows);

    [LibraryImport(LibName, EntryPoint = "tb_ssh_session_is_closed")]
    public static partial byte SshSessionIsClosed(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_ssh_session_status_json")]
    public static partial nint SshSessionStatusJson(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_ssh_session_free")]
    public static partial void SshSessionFree(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_sftp_list_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SftpListJson(string host, ushort port, string user, string? password, string remotePath);

    [LibraryImport(LibName, EntryPoint = "tb_sftp_list_auth_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SftpListAuthJson(string host, ushort port, string user, string? password, string? keyPem, string remotePath);

    [LibraryImport(LibName, EntryPoint = "tb_ssh_keygen_ed25519_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SshKeygenEd25519Json(string? commentUtf8);

    [LibraryImport(LibName, EntryPoint = "tb_sftp_mkdir_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SftpMkdirJson(string host, ushort port, string user, string? password, string? keyPem, string remotePath);

    [LibraryImport(LibName, EntryPoint = "tb_sftp_remove_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SftpRemoveJson(string host, ushort port, string user, string? password, string? keyPem, string remotePath);

    [LibraryImport(LibName, EntryPoint = "tb_sftp_upload_file_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SftpUploadFileJson(string host, ushort port, string user, string? password, string? keyPem, string localPath, string remotePath);

    [LibraryImport(LibName, EntryPoint = "tb_sftp_download_file_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint SftpDownloadFileJson(string host, ushort port, string user, string? password, string? keyPem, string remotePath, string localPath);

    [LibraryImport(LibName, EntryPoint = "tb_tunnel_start", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint TunnelStart(string host, ushort port, string user, string? password, string? keyPem, string bindAddr, string? targetHost, ushort targetPort);

    [LibraryImport(LibName, EntryPoint = "tb_tunnel_stats_json")]
    public static partial nint TunnelStatsJson(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_tunnel_free")]
    public static partial void TunnelFree(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_ai_complete_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint AiCompleteJson(string provider, string? apiKey, string? baseUrl, string prompt, byte envTier);

    [LibraryImport(LibName, EntryPoint = "tb_pkce_generate_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint PkceGenerateJson(string apiOrigin, string clientId, string redirectUri, string? provider);

    [LibraryImport(LibName, EntryPoint = "tb_pkce_exchange_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint PkceExchangeJson(string apiOrigin, string clientId, string code, string redirectUri, string verifier);

    [LibraryImport(LibName, EntryPoint = "tb_oauth_refresh_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint OAuthRefreshJson(string apiOrigin, string clientId, string refreshToken);

    [LibraryImport(LibName, EntryPoint = "tb_updates_check_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint UpdatesCheckJson(string apiOrigin, string platform, string arch, string currentVersion);

    [LibraryImport(LibName, EntryPoint = "tb_updates_check_verified_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint UpdatesCheckVerifiedJson(string apiOrigin, string platform, string arch, string currentVersion, ulong currentBuild, string? preferredFormat);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_auth_providers_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudAuthProvidersJson(string apiOrigin);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_get_me_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudGetMeJson(string apiOrigin, string bearer);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_probe_server_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudProbeServerJson(string apiOrigin);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_list_linked_servers_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudListLinkedServersJson(string apiOrigin, string bearer);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_add_linked_server_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudAddLinkedServerJson(string apiOrigin, string bearer, string serverOrigin, string label, byte includePersonalVault);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_update_linked_server_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudUpdateLinkedServerJson(string apiOrigin, string bearer, string serverId, string? label, sbyte includePersonalVault);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_delete_linked_server_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudDeleteLinkedServerJson(string apiOrigin, string bearer, string serverId);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_list_orgs_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudListOrgsJson(string apiOrigin, string bearer);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_get_org_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudGetOrgJson(string apiOrigin, string bearer, string orgId);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_list_invitations_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudListInvitationsJson(string apiOrigin, string bearer);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_accept_invitation_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudAcceptInvitationJson(string apiOrigin, string bearer, string kind, string invitationId);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_decline_invitation_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudDeclineInvitationJson(string apiOrigin, string bearer, string kind, string invitationId);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_list_sync_scopes_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudListSyncScopesJson(string apiOrigin, string bearer);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_generate_device_keys_json")]
    public static partial nint CloudGenerateDeviceKeysJson();

    [LibraryImport(LibName, EntryPoint = "tb_cloud_ensure_device_identity_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudEnsureDeviceIdentityJson(string? existingJson);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_list_scope_recipients_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudListScopeRecipientsJson(string apiOrigin, string bearer, string scope);

    [LibraryImport(LibName, EntryPoint = "tb_crypto_generate_vault_key_json")]
    public static partial nint CryptoGenerateVaultKeyJson();

    [LibraryImport(LibName, EntryPoint = "tb_crypto_wrap_vault_key_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CryptoWrapVaultKeyJson(string vkB64, uint kv, string recipientDekPubB64, string senderDskSeedB64, string scope, string origin);

    [LibraryImport(LibName, EntryPoint = "tb_crypto_unwrap_vault_key_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CryptoUnwrapVaultKeyJson(string wrapJson, string recipientDekSeedB64, string senderDskPubB64, string scope, string origin);

    [LibraryImport(LibName, EntryPoint = "tb_crypto_seal_keychain_secret_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CryptoSealKeychainSecretJson(string vkB64, uint kv, string origin, string scope, string recordId, string kind, string secret);

    [LibraryImport(LibName, EntryPoint = "tb_crypto_open_keychain_secret_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CryptoOpenKeychainSecretJson(string vkB64, string origin, string scope, string recordId, string kind, string envelopeJson);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_register_device_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudRegisterDeviceJson(string apiOrigin, string bearer, string payloadJson);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_create_org_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudCreateOrgJson(string apiOrigin, string bearer, string name, string slug);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_create_team_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudCreateTeamJson(string apiOrigin, string bearer, string orgId, string name, string slug, string? parentTeamId);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_sync_pull_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudSyncPullJson(string apiOrigin, string bearer, string scope, string? cursor);

    [LibraryImport(LibName, EntryPoint = "tb_cloud_sync_push_json", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint CloudSyncPushJson(string apiOrigin, string bearer, string dskSeedB64, string scope, string payloadJson);

    [LibraryImport(LibName, EntryPoint = "tb_string_free")]
    public static partial void StringFree(nint ptr);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_open", StringMarshalling = StringMarshalling.Utf8)]
    public static partial nint RdpSessionOpen(string host, ushort port, string? domain, string user, string? password, ushort width, ushort height, byte enableTls, byte enableNla);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_lock_frame")]
    public static partial TbRdpFrameLease RdpSessionLockFrame(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_unlock_frame")]
    public static partial void RdpSessionUnlockFrame(TbRdpFrameLease lease);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_send_mouse")]
    public static partial int RdpSessionSendMouse(nint handle, byte kind, ushort x, ushort y, byte button, short wheelDelta);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_send_key")]
    public static partial int RdpSessionSendKey(nint handle, byte scancode, byte extended, byte pressed);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_send_unicode")]
    public static partial int RdpSessionSendUnicode(nint handle, ushort codeUnit, byte pressed);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_resize")]
    public static partial int RdpSessionResize(nint handle, ushort width, ushort height);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_set_clipboard", StringMarshalling = StringMarshalling.Utf8)]
    public static partial int RdpSessionSetClipboard(nint handle, string textUtf8);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_take_clipboard")]
    public static partial nint RdpSessionTakeClipboard(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_is_closed")]
    public static partial byte RdpSessionIsClosed(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_status_json")]
    public static partial nint RdpSessionStatusJson(nint handle);

    [LibraryImport(LibName, EntryPoint = "tb_rdp_session_free")]
    public static partial void RdpSessionFree(nint handle);

    public static string? ConsumeString(nint ptr)
    {
        if (ptr == nint.Zero) return null;
        try
        {
            return Marshal.PtrToStringUTF8(ptr);
        }
        finally
        {
            StringFree(ptr);
        }
    }
}
