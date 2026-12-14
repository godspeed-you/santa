# Security policy

## Reporting a vulnerability

**Private reporting route: pending owner configuration.** No security contact
has been published yet. Until the project owner configures a private channel
(for example GitHub private vulnerability reporting for this repository), do
not disclose vulnerabilities in public issues; contact the repository owner
through the hosting platform's private means.

## Supported versions

Only the latest release candidate / release receives security fixes during
the v0.1.x series.

## Scope and boundaries

See `docs/OPERATIONS.md` §12 and `docs/SANTA-SPEC-01.md` S-100. In short:
the serving role is unprivileged and has no access to catalog, keys, staging
or management; clients verify native signatures independently. Out of scope:
compromised kernel/root, compromised client trust stores, volumetric denial
of service, and malicious content signed by an authorized publisher.
