// Command termbase-cloud runs the dual-mode TermBase Cloud API server (PROFILE=saas|selfhosted)
// and operational subcommands (serve, migrate up, bootstrap, healthcheck, version).
package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"os/signal"
	"syscall"
	"time"

	"github.com/Pixel-Haven/TermBase/cloud/internal/config"
	"github.com/Pixel-Haven/TermBase/cloud/internal/db"
	"github.com/Pixel-Haven/TermBase/cloud/internal/httpapi"
	"github.com/Pixel-Haven/TermBase/cloud/internal/identity"
)

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintf(os.Stderr, "termbase-cloud: %v\n", err)
		os.Exit(1)
	}
}

func run(args []string) error {
	subcmd := "serve"
	subargs := []string{}
	if len(args) > 0 {
		subcmd = args[0]
		subargs = args[1:]
	}

	switch subcmd {
	case "version", "--version", "-v":
		fmt.Printf("termbase-cloud %s\n", config.DefaultVersion)
		return nil
	case "healthcheck":
		return runHealthcheck()
	case "migrate":
		return runMigrate(subargs)
	case "bootstrap":
		return runBootstrap(subargs)
	case "serve":
		return runServe()
	default:
		return fmt.Errorf("unknown subcommand %q (expected serve, migrate, bootstrap, healthcheck, or version)", subcmd)
	}
}

func runMigrate(args []string) error {
	if len(args) > 0 && args[0] != "up" {
		return fmt.Errorf("unsupported migrate direction %q (TermBase uses forward-only `migrate up`)", args[0])
	}
	cfg, err := config.LoadFromEnv()
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()

	pool, err := db.OpenPool(ctx, cfg.DatabaseURL)
	if err != nil {
		return err
	}
	defer pool.Close()

	applied, err := db.MigrateUp(ctx, pool)
	if err != nil {
		return err
	}
	fmt.Printf("termbase-cloud: applied %d migration(s)\n", applied)
	return nil
}

func runBootstrap(args []string) error {
	fs := flag.NewFlagSet("bootstrap", flag.ContinueOnError)
	email := fs.String("email", "", "Initial owner email address")
	name := fs.String("name", "", "Initial owner display name")
	password := fs.String("password", "", "Initial owner password (min 10 characters)")
	orgName := fs.String("org", "Default Organization", "Initial organization name")
	orgSlug := fs.String("slug", "default-org", "Initial organization slug")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if *email == "" {
		return errors.New("bootstrap requires --email")
	}

	cfg, err := config.LoadFromEnv()
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()

	pool, err := db.OpenPool(ctx, cfg.DatabaseURL)
	if err != nil {
		return err
	}
	defer pool.Close()

	if _, err := db.MigrateUp(ctx, pool); err != nil {
		return err
	}
	acc, orgID, err := identity.NewStore(pool).BootstrapOwner(ctx, *email, *name, *password, *orgName, *orgSlug)
	if err != nil {
		return err
	}
	fmt.Printf("termbase-cloud: bootstrapped owner %s (%s) for org %s (%s)\n", acc.Email, acc.ID, *orgSlug, orgID)
	return nil
}

func runServe() error {
	cfg, err := config.LoadFromEnv()
	if err != nil {
		return err
	}

	logger := slog.New(slog.NewJSONHandler(os.Stdout, &slog.HandlerOptions{Level: slog.LevelInfo}))
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	pool, err := db.OpenPool(ctx, cfg.DatabaseURL)
	if err != nil {
		return err
	}
	defer pool.Close()

	if _, err := db.MigrateUp(ctx, pool); err != nil {
		return err
	}

	deps, err := httpapi.NewDependencies(cfg, pool)
	if err != nil {
		return err
	}

	if cfg.Profile == config.ProfileSaas && deps.Adjustments != nil {
		if seedErr := deps.Adjustments.SeedCreatorAdjustments(ctx); seedErr != nil {
			logger.Warn("failed to seed founding creator plan adjustments", "error", seedErr)
		}
	}

	logger.Info("starting termbase-cloud",
		"version", cfg.Version,
		"profile", cfg.Profile,
		"listen_addr", cfg.ListenAddr,
		"billing_enabled", cfg.BillingEnabled(),
		"google_oauth_enabled", cfg.GoogleOAuthEnabled(),
		"swipe_configured", cfg.SwipeConfigured(),
		"ai_free_relay_enabled", cfg.AIFreeRelayEnabled(),
		"ota_updates_enabled", cfg.OTAUpdatesEnabled(),
		"mail_driver", cfg.MailDriver,
		"mail_from", cfg.MailFromAddress,
	)

	srv := &http.Server{
		Addr:              cfg.ListenAddr,
		Handler:           httpapi.NewServerHandler(deps),
		ReadHeaderTimeout: 10 * time.Second,
		ReadTimeout:       30 * time.Second,
		WriteTimeout:      30 * time.Second,
		IdleTimeout:       120 * time.Second,
	}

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
