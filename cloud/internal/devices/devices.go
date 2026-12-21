// Package devices manages installed TermBase device registrations, Suite v1 public keys,
// and remote device revocation.
package devices

// Device represents an installed TermBase client bound to a Suite v1 key_device_id.
type Device struct {
	ID            string
	AccountID     string
	MachineIDHash string
	Platform      string
	Name          string
	KeyDeviceID   string
}
