"""Prepare the files for a release: the version comes from the tag, the changelog from the commits.

Usage: python release.py <tag> [notes.md]
  Cargo.toml, Cargo.lock - the workspace version becomes that of the tag (v1.2.0 -> 1.2.0)
  CHANGELOG.md           - a section with every commit after the previous tag goes on top; made again, it is replaced
  notes.md               - the same section without its heading, for the GitHub release
Writes version= and prerelease= to GITHUB_OUTPUT.
"""

import os
import re
import subprocess
import sys
from pathlib import Path

TITLE = "# Changelog\n"
# The commit the release workflow itself makes.
OWN = "chore(release): "
SEMVER = re.compile(r"v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)")


def git(*args: str) -> str:
    return subprocess.run(("git", *args), check=True, capture_output=True, text=True, encoding="utf-8").stdout.strip()


def previous(tag: str) -> str | None:
    try:
        return git("describe", "--tags", "--abbrev=0", "--match", "v[0-9]*", f"{tag}^")
    except subprocess.CalledProcessError:
        return None  # The first release.


def commits(tag: str, url: str) -> str:
    before = previous(tag)
    log = git("log", "--no-merges", "--format=%h%x09%H%x09%s", f"{before}..{tag}" if before else tag)
    rows = [line.split("\t", 2) for line in log.splitlines()]
    lines = [f"- {subject} ([{short}]({url}/commit/{full}))" for short, full, subject in rows if not subject.startswith(OWN)]
    return "\n".join(lines or ["- No changes."]) + "\n"


def with_section(text: str, version: str, section: str) -> str:
    body = text.removeprefix(TITLE).strip("\n")
    parts = [p for p in re.split(r"(?m)^(?=## )", body) if p.strip() and not p.startswith(f"## {version} ")]
    return TITLE + "\n" + "\n\n".join([section.strip("\n"), *(p.strip("\n") for p in parts)]) + "\n"


def write(path: str, text: str) -> None:
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


def main() -> None:
    tag = sys.argv[1]
    m = SEMVER.fullmatch(tag)
    if not m:
        sys.exit(f"::error::{tag}: a release tag looks like v1.2.0 or v1.2.0-beta.1")
    version = m[1]

    cargo = Path("Cargo.toml").read_text(encoding="utf-8")
    cargo, n = re.subn(r'(?ms)(^\[workspace\.package\]\n(?:(?!^\[).)*?^version = ")[^"]*', rf"\g<1>{version}", cargo, count=1)
    if n != 1:
        sys.exit("::error::no version in [workspace.package] of Cargo.toml")
    write("Cargo.toml", cargo)
    # Only the workspace packages: the dependencies stay as they are.
    subprocess.run(("cargo", "update", "--workspace"), check=True)

    url = re.search(r'(?m)^repository = "([^"]+)"', cargo)[1]
    listed = commits(tag, url)
    day = git("log", "-1", "--format=%cs", tag)
    old = Path("CHANGELOG.md")
    text = old.read_text(encoding="utf-8") if old.exists() else TITLE
    write("CHANGELOG.md", with_section(text, version, f"## {version} ({day})\n\n{listed}"))
    if len(sys.argv) > 2:
        write(sys.argv[2], listed)

    if out := os.environ.get("GITHUB_OUTPUT"):
        with open(out, "a", encoding="utf-8") as f:
            f.write(f"version={version}\nprerelease={'--prerelease' if '-' in version else ''}\n")


if __name__ == "__main__":
    main()
