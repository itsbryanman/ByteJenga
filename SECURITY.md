# Security policy

ByteJenga parses untrusted files and manifests. Parser robustness and resource limits are product requirements.

## Reporting

Please report vulnerabilities privately through GitHub's **Report a vulnerability** (Security → Advisories) on this repository rather than a public issue. Include the ByteJenga version, platform, and a *benign* reproducing input if possible. Expect an acknowledgement within a week.

## Scope

In scope: crashes, hangs or unbounded memory in parsing/decoding/search; anything that makes ByteJenga report an unverified candidate as verified; manifest or challenge files that cause a false "verified"; output-path issues that could overwrite files; script/HTML injection in the playground; any network egress of file data.

Out of scope: bugs in third-party decoders that do not affect ByteJenga's verdicts (report upstream), and denial of service by intentionally running huge budgets on your own machine.

## Non-goals

ByteJenga does not and will not ship crash-preserving, exploit-preserving or detection-evasion oracles, malicious samples, or a hosted arbitrary-file processing service.

See [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md) for the threat model and mitigations.
