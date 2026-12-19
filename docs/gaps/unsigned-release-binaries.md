# Release binaries are not signed

**What.** The published `.exe` has no code signature.

**Where.** `.github/workflows/release.yml`.

**Evidence.** Confirmed: the release notes say so.

**Impact.** SmartScreen may warn. The checksums are published beside the binary,
so they catch corrupted downloads but not a compromised release.

**Possible fix.** Code signing (needs a certificate), or build provenance
attestation in the workflow.
