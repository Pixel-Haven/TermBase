// Command termbase-cloud runs the dual-mode TermBase Cloud API server (PROFILE=saas|selfhosted)
// and operational subcommands (serve, migrate, bootstrap, healthcheck, version).
package main

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"os/signal"
	"syscall"
	"time"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/httpapi"
)

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintf(os.Stderr, "termbase-cloud: %v\n", err)
		os.Exit(1)
	}
}

func run(args []string) error {
	subcmd := "serve"
	if len(args) > 0 {
		subcmd = args[0]
	}

	switch subcmd {
	case "version", "--version", "-v":
		fmt.Printf("termbase-cloud %s\n", config.DefaultVersion)
		return nil
	case "healthcheck":
		return runHealthcheck()
	case "migrate":
		return errors.New("database migrations will be implemented in Milestone 1 (PostgreSQL 18 uuidv7)")
	case "bootstrap":
		return errors.New("self-hosted owner bootstrap CLI will be implemented in Milestone 1")
	case "serve":
		return runServe()
	default:
		return fmt.Errorf("unknown subcommand %q (expected serve, migrate, bootstrap, healthcheck, or version)", subcmd)
	}
}

func runServe() error {
	cfg, err := config.LoadFromEnv()
	if err != nil {
		return err
	}

	logger := slog.New(slog.NewJSONHandler(os.Stdout, &slog.HandlerOptions{Level: slog.LevelInfo}))
	logger.Info("starting termbase-cloud",
		"version", cfg.Version,
		"profile", cfg.Profile,
		"listen_addr", cfg.ListenAddr,
		"billing_enabled", cfg.BillingEnabled(),
		"ai_free_relay_enabled", cfg.AIFreeRelayEnabled(),
		"ota_updates_enabled", cfg.OTAUpdatesEnabled(),
	)

	srv := &http.Server{
		Addr:              cfg.ListenAddr,
		Handler:           httpapi.NewHandler(cfg, nil),
		ReadHeaderTimeout: 10 * time.Second,
		ReadTimeout:       30 * time.Second,
		WriteTimeout:      30 * time.Second,
		IdleTimeout:       120 * time.Second,
	}

	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	errCh := make(chan error, 1)
	go func() {
		if err := srv.ListenAndServe(); err != nil && !errors.Is(err, http.ErrServerClosed) {
			errCh <- err
		}
		close(errCh)
	}()

	select {
	case err := <-errCh:
		return err
	case <-ctx.Done():
		shutdownCtx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		return srv.Shutdown(shutdownCtx)
	}
}

func runHealthcheck() error {
	listenAddr := os.Getenv("LISTEN_ADDR")
	if listenAddr == "" {
		listenAddr = ":8080"
	}
	target := "http://127.0.0.1" + listenAddr + "/healthz"
	if len(listenAddr) > 0 && listenAddr[0] != ':' {
		target = "http://" + listenAddr + "/healthz"
	}
	client := &http.Client{Timeout: 3 * time.Second}
	resp, err := client.Get(target) //nolint:gosec // local container self-healthcheck
	if err != nil {
		return err
	}
	defer func() { _ = resp.Body.Close() }()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("healthcheck returned HTTP %d", resp.StatusCode)
	}
	return nil
}
