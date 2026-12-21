// Package oauth implements OAuth2 Authorization Code + PKCE (S256), RFC 9207 iss,
// RFC 9728 discovery metadata, single-use rotating refresh tokens, and RFC 7009 revocation.
package oauth

// PublicClientIDs lists the built-in public OAuth2 PKCE clients across TermBase native platforms.
var PublicClientIDs = []string{
	"termbase-macos",
	"termbase-ios",
	"termbase-linux",
	"termbase-windows",
	"termbase-cli",
	"termbase-web",
}
