#!/usr/bin/env python3
"""Builds release-notes.md from CHANGELOG.md, GitHub generated notes, and checksums."""

import argparse
import pathlib
import re


def build_release_notes(
    version: str, changelog: str, generated: str, checksums: str | None = None
) -> str:
    """Combines changelog notes, generated PR/contributor lists, and checksums."""
    # Extract the matching ## [<version>] section from CHANGELOG.md.
    pattern = rf"^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## |\Z)"
    match = re.search(pattern, changelog, flags=re.MULTILINE | re.DOTALL)
    cl_body = match.group(1).strip() if match else ""

    # Split GitHub's generated notes into PR list, new contributors, and full changelog link.
    prs, contrib, full_log = [], [], ""
    section = None
    for line in generated.splitlines():
        if line.startswith("## What's Changed"):
            section = "prs"
            continue
        if line.startswith("## New Contributors"):
            section = "contrib"
            continue
        if line.startswith("**Full Changelog**:"):
            full_log = line.strip()
            section = None
            continue
        if section == "prs" and line.strip():
            prs.append(line)
        elif section == "contrib" and line.strip():
            contrib.append(line)

    parts = []
    if cl_body:
        parts.append(f"## What's Changed\n\n{cl_body}")
    if prs:
        parts.append("## Merged PRs\n\n" + "\n".join(prs))
    if full_log:
        parts.append(full_log)
    if checksums and checksums.strip():
        parts.append(checksums.strip())
    if contrib:
        parts.append("## New Contributors\n\n" + "\n".join(contrib))

    return "\n\n".join(parts) + "\n"


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Assemble GitHub release notes from CHANGELOG.md, generated notes, and checksums."
    )
    parser.add_argument(
        "--version",
        required=True,
        help="Release version (with or without a leading 'v').",
    )
    parser.add_argument(
        "--changelog",
        type=pathlib.Path,
        default=pathlib.Path("CHANGELOG.md"),
        help="Path to CHANGELOG.md (default: CHANGELOG.md).",
    )
    parser.add_argument(
        "--generated-notes",
        type=pathlib.Path,
        required=True,
        help="Path to GitHub's generated release notes markdown.",
    )
    parser.add_argument(
        "--checksums",
        type=pathlib.Path,
        default=None,
        help="Optional path to the verification/checksums markdown file.",
    )
    parser.add_argument(
        "--output",
        type=pathlib.Path,
        required=True,
        help="Path to write the combined release notes markdown.",
    )
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    version = args.version.removeprefix("v")
    changelog = args.changelog.read_text(encoding="utf-8")
    generated = args.generated_notes.read_text(encoding="utf-8")
    checksums = args.checksums.read_text(encoding="utf-8") if args.checksums else None

    notes = build_release_notes(version, changelog, generated, checksums)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(notes, encoding="utf-8")


if __name__ == "__main__":
    main()
