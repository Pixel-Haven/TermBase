package httpapi

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"strings"
	"time"

	"github.com/Pixel-Haven/TermBase/cloud/internal/identity"
	"github.com/Pixel-Haven/TermBase/cloud/internal/problem"
)

func handleResendEmailVerification(d *Dependencies, w http.ResponseWriter, r *http.Request, accountID string) {
	if d.Mailer == nil || !d.Mailer.Enabled() {
		problem.ServiceUnavailable(w, r, "mail_disabled", "outbound email is not configured on this server")
		return
	}
	acc, err := d.Accounts.GetByID(r.Context(), accountID)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: "account unavailable", Instance: r.URL.Path})
		return
	}
	if acc.EmailVerified {
		writeJSON(w, http.StatusOK, map[string]any{"verified": true, "sent": false})
		return
	}
	code, waitSec, err := d.Accounts.CreateEmailOTP(r.Context(), &acc.ID, acc.Email, identity.OTPPurposeVerifyEmail, 15*time.Minute, 60*time.Second)
	if err != nil {
		if errors.Is(err, identity.ErrOTPCooldown) {
			w.Header().Set("Retry-After", fmt.Sprintf("%d", waitSec))
			problem.Write(w, problem.Details{Status: http.StatusTooManyRequests, Code: "otp_cooldown", Detail: fmt.Sprintf("Please wait %d seconds before requesting another code.", waitSec), Instance: r.URL.Path})
			return
		}
		problem.Write(w, problem.Details{Status: http.StatusInternalServerError, Code: "internal_error", Detail: "failed to generate verification code", Instance: r.URL.Path})
		return
	}
	if err := d.Mailer.SendVerificationOTP(r.Context(), acc.Email, acc.DisplayName, code, 15*time.Minute); err != nil {
		slog.Warn("send_verification_otp_failed", "error", err.Error())
		problem.Write(w, problem.Details{Status: http.StatusBadGateway, Code: "mail_delivery_failed", Detail: "could not deliver verification email right now", Instance: r.URL.Path})
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"verified": false, "sent": true, "retry_after": 60})
}

func handleVerifyEmailOTP(d *Dependencies, w http.ResponseWriter, r *http.Request, accountID string) {
	var req struct {
		Code string `json:"code"`
	}
	if err := json.NewDecoder(io.LimitReader(r.Body, 4*1024)).Decode(&req); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_json", Detail: "invalid verification payload", Instance: r.URL.Path})
		return
	}
	acc, err := d.Accounts.GetByID(r.Context(), accountID)
	if err != nil {
		problem.Write(w, problem.Details{Status: http.StatusUnauthorized, Code: "unauthorized", Detail: "account unavailable", Instance: r.URL.Path})
		return
	}
	if acc.EmailVerified {
		writeJSON(w, http.StatusOK, map[string]any{"verified": true})
		return
	}
	if _, err := d.Accounts.VerifyEmailOTP(r.Context(), acc.Email, identity.OTPPurposeVerifyEmail, req.Code); err != nil {
		problem.Write(w, problem.Details{Status: http.StatusBadRequest, Code: "invalid_otp", Detail: "Invalid or expired verification code.", Instance: r.URL.Path})
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"verified": true})
}

func dispatchInvitationEmailAsync(d *Dependencies, toEmail, targetName, inviterName, role string) {
	if d.Mailer == nil || !d.Mailer.Enabled() || strings.TrimSpace(toEmail) == "" {
		return
	}
	portalURL := strings.TrimRight(d.Config.AccountOrigin(), "/") + "/"
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		if err := d.Mailer.SendInvitation(ctx, toEmail, targetName, inviterName, role, portalURL); err != nil {
			slog.Warn("send_invitation_email_failed", "target", targetName, "error", err.Error())
		}
	}()
}
