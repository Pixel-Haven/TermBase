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

public sealed record CloudOrgRecord(string Id, string Name, string Slug, string Role);
public sealed record CloudTeamRecord(string Id, string OrgId, string? ParentTeamId, string Name, string Role);
public sealed record CloudScopeRecord(string Scope, string Role, long Epoch, long Horizon, bool Stopped);
public sealed record CloudInvitationRecord(string Id, string Kind, string TargetName, string Role, string InviterEmail);
public sealed record CloudUiCache(
    string Origin,
    string Email,
    List<CloudOrgRecord>? Orgs = null,
    List<CloudTeamRecord>? Teams = null,
    string? DisplayName = null,
    bool AutoCheckUpdates = true);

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
