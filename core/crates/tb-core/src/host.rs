//! Host, protocol transport, environment tier, Safe Mode, AI privacy, serial, and hook models.

use serde::{Deserialize, Serialize};

/// Supported connection protocols compiled into `termbase-core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// SSHv2 (`russh` over `aws-lc-rs`).
    Ssh,
    /// Mobile Shell (SSP/UDP roaming bootstrapped over SSH).
    Mosh,
    /// Legacy RFC 854/855/1073/1091 Telnet (plaintext, displays amber warning badge).
    Telnet,
    /// RS-232 / USB-UART serial console.
    Serial,
    /// Local OS PTY (`zsh`, `bash`, `fish`, PowerShell, WSL2).
    LocalPty,
    /// AWS Systems Manager Session Manager transport.
    AwsSsm,
    /// Kubernetes `kubectl exec` interactive container transport.
    KubectlExec,
    /// Native Remote Desktop Protocol (MS-RDPBCGR / TLS / CredSSP-NLA).
    Rdp,
}

impl Protocol {
    /// Returns the default network port for network protocols, if applicable.
    pub const fn default_port(self) -> Option<u16> {
        match self {
            Self::Ssh | Self::Mosh => Some(22),
            Self::Telnet => Some(23),
            Self::Rdp => Some(3389),
            Self::Serial | Self::LocalPty | Self::AwsSsm | Self::KubectlExec => None,
        }
    }

    /// Returns `true` when the transport carries plaintext traffic and must display a warning badge.
    pub const fn is_plaintext(self) -> bool {
        matches!(self, Self::Telnet)
    }
}

/// Environment classification driving dynamic tab/banner chrome and default Safe Mode policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentTier {
    /// Neutral pure-charcoal chrome (`#191919`–`#232323`).
    #[default]
    Default,
    /// Local / development environment (emerald `#22C55E`).
    Local,
    /// Staging / pre-production environment (amber `#D97706`).
    Staging,
    /// Production environment (crimson `#E5484D` / `#7A0909`).
    Production,
}

impl EnvironmentTier {
    /// Returns the default Production Safe Mode level for this environment tier.
    pub const fn default_safe_mode(self) -> SafeModeLevel {
        match self {
            Self::Production => SafeModeLevel::Guarded,
            Self::Staging => SafeModeLevel::Alert,
            Self::Local | Self::Default => SafeModeLevel::Off,
        }
    }

    /// Returns the default AI privacy policy for this environment tier.
    pub const fn default_ai_policy(self) -> AiPolicy {
        match self {
            Self::Production => AiPolicy::Ask,
            Self::Staging | Self::Local | Self::Default => AiPolicy::Always,
        }
    }
}

/// Production Safe Mode destructive command guard level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeModeLevel {
    /// Safe Mode disabled for this host.
    #[default]
    Off,
    /// Intercepts destructive commands and requires explicit confirmation.
    Alert,
    /// Intercepts destructive commands and requires confirmation plus OS biometric verification when enabled.
    Guarded,
}

/// Per-host / per-environment AI Shell Composer privacy policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiPolicy {
    /// AI composer allowed with standard host metadata.
    #[default]
    Always,
    /// Prompt user before sending any context; never include scrollback without explicit opt-in.
    Ask,
    /// Inline AI composer and MCP agent execution disabled on this host.
    Never,
}

/// Single hop in a multi-hop ProxyJump / bastion chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JumpHop {
    /// Optional reference to another saved `Host` ID in the same vault.
    pub host_id: Option<String>,
    /// Target hostname or IP address for this hop.
    pub hostname: String,
    /// Target SSH port for this hop.
    pub port: u16,
    /// Optional override username for this hop.
    pub username: Option<String>,
}

/// Serial port parity mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialParity {
    /// No parity bit.
    #[default]
    None,
    /// Even parity bit.
    Even,
    /// Odd parity bit.
    Odd,
}

/// Serial port stop bits configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialStopBits {
    /// 1 stop bit.
    #[default]
    One,
    /// 1.5 stop bits.
    OnePointFive,
    /// 2 stop bits.
    Two,
}

/// Serial port flow control mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialFlowControl {
    /// No flow control.
    #[default]
    None,
    /// Hardware RTS/CTS flow control.
    HardwareRtsCts,
    /// Software XON/XOFF flow control.
    SoftwareXonXoff,
}

/// RS-232 / USB-UART serial port parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialConfig {
    /// Device path (`/dev/cu.usbserial-*`, `/dev/ttyUSB0`, `COM3`).
    pub device_path: String,
    /// Baud rate (`9600` to `4000000`).
    pub baud_rate: u32,
    /// Data bits (`5`, `6`, `7`, or `8`).
    pub data_bits: u8,
    /// Parity configuration.
    pub parity: SerialParity,
    /// Stop bits configuration.
    pub stop_bits: SerialStopBits,
    /// Flow control mode.
    pub flow_control: SerialFlowControl,
    /// Local echo toggle.
    pub local_echo: bool,
}

impl Default for SerialConfig {
    fn default() -> Self {
        Self {
            device_path: String::new(),
            baud_rate: 115_200,
            data_bits: 8,
            parity: SerialParity::None,
            stop_bits: SerialStopBits::One,
            flow_control: SerialFlowControl::None,
            local_echo: false,
        }
    }
}

/// Remote Desktop Protocol (RDP) session parameters.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RdpConfig {
    /// Optional Active Directory / Windows logon domain.
    pub domain: Option<String>,
    /// Requested initial desktop width in pixels (`320..=7680`).
    pub width: u16,
    /// Requested initial desktop height in pixels (`200..=4320`).
    pub height: u16,
    /// Enables TLS enhanced security (default `true`).
    pub enable_tls: bool,
    /// Enables CredSSP / NLA pre-authentication (default `true`).
    pub enable_nla: bool,
    /// Allows legacy Standard RDP Security fallback only when explicitly opted in.
    #[serde(default)]
    pub allow_standard_security: bool,
    /// Enables bidirectional text clipboard synchronization (`CLIPRDR`).
    #[serde(default = "default_true")]
    pub clipboard_enabled: bool,
    /// Enables dynamic desktop resize requests (`DISP` channel).
    #[serde(default = "default_true")]
    pub dynamic_resize: bool,
}

const fn default_true() -> bool {
    true
}

impl Default for RdpConfig {
    fn default() -> Self {
        Self {
            domain: None,
            width: 1280,
            height: 800,
            enable_tls: true,
            enable_nla: true,
            allow_standard_security: false,
            clipboard_enabled: true,
            dynamic_resize: true,
        }
    }
}

/// Local pre-connect or post-disconnect hook command specification (`ApprovalRequired` when synced).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookSpec {
    /// Shell command or executable line to run locally.
    pub command: String,
    /// Maximum runtime in seconds before the hook process group is terminated.
    pub timeout_seconds: u32,
    /// Whether failure of a pre-connect hook aborts session startup.
    pub abort_on_failure: bool,
}

/// Saved Host connection entry inside a Vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    /// Stable host identifier.
    pub id: String,
    /// Owning vault identifier.
    pub vault_id: String,
    /// Optional parent group identifier.
    pub group_id: Option<String>,
    /// Display label in the Vaults list and tab strip.
    pub label: String,
    /// Transport protocol.
    pub protocol: Protocol,
    /// Hostname, IP address, SSM target ID, or serial path.
    pub address: String,
    /// Network port when applicable.
    pub port: Option<u16>,
    /// Login username (may inherit from group when `None`).
    pub username: Option<String>,
    /// Referenced Keychain item ID for authentication.
    pub keychain_item_id: Option<String>,
    /// Environment classification (`PRODUCTION`, `STAGING`, `LOCAL`, `DEFAULT`).
    pub environment: EnvironmentTier,
    /// Production Safe Mode level override (falls back to environment default when `None`).
    pub safe_mode: Option<SafeModeLevel>,
    /// AI privacy policy override (falls back to environment default when `None`).
    pub ai_policy: Option<AiPolicy>,
    /// Multi-hop ProxyJump chain.
    pub jump_chain: Vec<JumpHop>,
    /// Whether SSH agent forwarding is enabled (`ApprovalRequired` when synced).
    pub agent_forwarding: bool,
    /// Optional startup snippet ID (`ApprovalRequired` when synced).
    pub startup_snippet_id: Option<String>,
    /// Optional pre-connect hook (`ApprovalRequired` when synced).
    pub pre_connect_hook: Option<HookSpec>,
    /// Optional post-disconnect hook (`ApprovalRequired` when synced).
    pub post_disconnect_hook: Option<HookSpec>,
    /// Optional serial port parameters when `protocol == Protocol::Serial`.
    pub serial: Option<SerialConfig>,
    /// Optional RDP parameters when `protocol == Protocol::Rdp`.
    #[serde(default)]
    pub rdp: Option<RdpConfig>,
    /// Optional keepalive interval in seconds.
    pub keepalive_seconds: Option<u16>,
    /// User-defined tags for fuzzy search.
    pub tags: Vec<String>,
    /// Whether pinned as a favorite host.
    pub favorite: bool,
    /// Free-form non-secret notes.
    pub notes: Option<String>,
}

impl Host {
    /// Resolves the effective Safe Mode guard level, falling back to the environment tier default.
    pub const fn effective_safe_mode(&self) -> SafeModeLevel {
        match self.safe_mode {
            Some(level) => level,
            None => self.environment.default_safe_mode(),
        }
    }

    /// Resolves the effective AI privacy policy, falling back to the environment tier default.
    pub const fn effective_ai_policy(&self) -> AiPolicy {
        match self.ai_policy {
            Some(policy) => policy,
            None => self.environment.default_ai_policy(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_defaults_guard_production_and_staging() {
        assert_eq!(
            EnvironmentTier::Production.default_safe_mode(),
            SafeModeLevel::Guarded
        );
        assert_eq!(
            EnvironmentTier::Staging.default_safe_mode(),
            SafeModeLevel::Alert
        );
        assert_eq!(
            EnvironmentTier::Local.default_safe_mode(),
            SafeModeLevel::Off
        );
        assert_eq!(
            EnvironmentTier::Production.default_ai_policy(),
            AiPolicy::Ask
        );
    }

    #[test]
    fn protocol_defaults_and_plaintext_flags() {
        assert_eq!(Protocol::Ssh.default_port(), Some(22));
        assert_eq!(Protocol::Telnet.default_port(), Some(23));
        assert_eq!(Protocol::Rdp.default_port(), Some(3389));
        assert!(Protocol::Telnet.is_plaintext());
        assert!(!Protocol::Ssh.is_plaintext());
        assert!(!Protocol::Rdp.is_plaintext());
        assert_eq!(Protocol::Serial.default_port(), None);
        assert_eq!(RdpConfig::default().width, 1280);
        assert!(RdpConfig::default().enable_tls);
        assert!(RdpConfig::default().enable_nla);
    }
}
