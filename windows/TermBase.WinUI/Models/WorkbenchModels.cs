namespace TermBase.WinUI.Models;

public enum WorkspaceTabKind
{
    Terminal,
    Rdp,
    Sftp,
    PortForwarding,
}

public sealed class OpenWorkspaceTab
{
    public required string Id { get; init; }
    public required WorkspaceTabKind Kind { get; init; }
    public string Title { get; set; } = "Session";
    public string? HostId { get; set; }
    public string? SplitHostId { get; set; }
    public string Protocol { get; set; } = "local_pty";
    public string Environment { get; set; } = "local";
    public string Address { get; set; } = "localhost";
    public ushort Port { get; set; } = 22;
    public string Username { get; set; } = "";
    public string Domain { get; set; } = "";
    public string SafeModeLevel { get; set; } = "guarded";
    public bool RdpEnableTls { get; set; } = true;
    public bool RdpEnableNla { get; set; } = true;
    public string? PreConnectHook { get; set; }
    public string? PostDisconnectHook { get; set; }
    public string? Fingerprint { get; set; }
    public bool ShowCommandBar { get; set; }
}

public sealed record LinkedServerRecord(
    string Id,
    string Origin,
    string Label,
    bool IncludePersonalVault = false,
    bool Reachable = false,
    bool IsPrivateOrUnreachable = false,
    string ReachabilityLabel = "Checking…",
    string? ReachabilityDetail = null,
    bool SignedIn = false,
    string? AccountEmail = null,
    bool AuthExpired = false)
{
    public string ScopedVaultId(string wireScope) => $"server:{Id}::{wireScope}";
}

public sealed record CloudOrgRecord(
    string Id,
    string Name,
    string Slug,
    string Role,
    string? ServerId = null,
    string? ServerLabel = null,
    string? ServerOrigin = null)
{
    public string VaultScope => string.IsNullOrEmpty(ServerId) ? $"org:{Id}" : $"server:{ServerId}::org:{Id}";
}

public sealed record CloudTeamRecord(
    string Id,
    string OrgId,
    string? ParentTeamId,
    string Name,
    string Role,
    string? ServerId = null,
    string? ServerLabel = null,
    string? ServerOrigin = null)
{
    public string VaultScope => string.IsNullOrEmpty(ServerId) ? $"team:{Id}" : $"server:{ServerId}::team:{Id}";
}

public sealed record CloudScopeRecord(
    string Scope,
    string Role,
    long Epoch,
    long Horizon,
    bool Stopped,
    string? WireScope = null,
    string? ServerId = null,
    string? ServerOrigin = null)
{
    public string EffectiveWireScope
    {
        get
        {
            if (!string.IsNullOrEmpty(WireScope)) return WireScope;
            if (Scope.StartsWith("server:", StringComparison.Ordinal))
            {
                var idx = Scope.IndexOf("::", StringComparison.Ordinal);
                if (idx >= 0) return Scope[(idx + 2)..];
            }
            return Scope;
        }
    }
}

public sealed record CloudInvitationRecord(
    string Id,
    string Kind,
    string TargetName,
    string Role,
    string InviterEmail,
    string? ServerId = null,
    string? ServerLabel = null,
    string? ServerOrigin = null);

public sealed record CloudUiCache(
    string Origin,
    string Email,
    List<CloudOrgRecord>? Orgs = null,
    List<CloudTeamRecord>? Teams = null,
    string? DisplayName = null,
    bool AutoCheckUpdates = true,
    List<LinkedServerRecord>? LinkedServers = null);

public sealed class ActiveTunnelRuntime
{
    public required string RuleId { get; init; }
    public nint Handle { get; set; }
    public ulong RxBytes { get; set; }
    public ulong TxBytes { get; set; }
    public ulong ActiveConnections { get; set; }
    public string? LastError { get; set; }
}

public sealed record SafeModeChallengeInfo(string RuleName, string Command, bool RequiresBiometric);
