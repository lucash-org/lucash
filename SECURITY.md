# Security Policy

## Supported versions

Only the latest Lucash release receives security fixes.

## Reporting a vulnerability

Report vulnerabilities privately through GitHub private vulnerability reporting.
Do not open a public issue.

1. Open the repository **Security** tab.
2. Choose **Report a vulnerability**.
3. Or go directly to https://github.com/lucash-org/lucash/security/advisories/new

## Verify a release

Download a release archive, then check its signed provenance:
`gh attestation verify lucash-<target>.tar.gz --repo lucash-org/lucash`
Each archive also has a matching `lucash-<target>.sigstore.json` bundle on the release.
