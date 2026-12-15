# Security policy

## Reporting a vulnerability

Report vulnerabilities **privately** through GitHub private vulnerability
reporting for this repository: open the repository's **Security** tab and
choose **Report a vulnerability**. Do not open public issues, pull requests
or discussions for security problems.

Please include the affected version (`santa --version` prints the version
and source commit), the role (`santa manage` or `santa serve`), the
configuration relevant to the problem and steps to reproduce. Reports are
handled confidentially; fixes are released as patch versions and credited
on request.

## Supported versions

| Version | Security fixes |
|---|---|
| 0.1.x (latest patch release) | yes |
| pre-releases (`0.1.0-rc.*`) | no — upgrade to 0.1.x |

## Verifying releases

Release artifacts are signed with the owner-held release key; see
`docs/RELEASE-SIGNING.md` for the fingerprint channels and the verification
steps.

## Scope and boundaries

See `docs/OPERATIONS.md` §12 and `docs/SANTA-SPEC-01.md` S-100. In short:
the serving role is unprivileged and has no access to catalog, keys, staging
or management; clients verify native signatures independently. Out of scope:
compromised kernel or root, compromised client trust stores, volumetric
denial of service, and malicious content signed by an authorized publisher.
Known operational limitations are listed in `docs/RELEASE-NOTES-V010.md`.
