// Package ai provides the optional rate-limited Cloudflare Workers AI daily free relay
// for the Inline AI Shell Composer (zero prompt persistence or logging; disabled by default
// in PROFILE=selfhosted).
package ai

// DefaultModel is the default Cloudflare Workers AI instruct model used when enabled.
const DefaultModel = "@cf/qwen/qwen2.5-coder-32b-instruct"
