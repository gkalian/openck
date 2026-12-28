"""Which workspace packages to test: the changed ones and every package that depends on them.

Usage: python affected.py <base> <head>. Writes to GITHUB_OUTPUT (and stdout):
  packages=-p a -p b   - arguments for cargo test
  any=true|false       - whether there is anything to test

If the base is unknown (first push of a branch) or shared build files changed, the whole workspace is tested.
"""

import json
import os
import subprocess
import sys

# A change to any of these files affects every package.
GLOBAL = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/", ".github/workflows/ci.yml", ".github/scripts/")


def run(*cmd: str) -> str:
    return subprocess.run(cmd, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def changed_files(base: str, head: str) -> list[str] | None:
    if not base or set(base) == {"0"}:
        return None
    try:
        out = run("git", "diff", "--name-only", f"{base}...{head}")
    except subprocess.CalledProcessError:
        return None
    return [line.strip() for line in out.splitlines() if line.strip()]


def main() -> None:
    base, head = (sys.argv[1:3] + ["", "HEAD"])[:2]
    root = run("git", "rev-parse", "--show-toplevel").strip()
    meta = json.loads(run("cargo", "metadata", "--format-version", "1", "--no-deps"))
    dirs = {}
    for p in meta["packages"]:
        d = os.path.relpath(os.path.dirname(p["manifest_path"]), root).replace("\\", "/")
        dirs[p["name"]] = d + "/"
    # Reverse dependencies (normal, dev and build: a change can break the dependents' tests too).
    users: dict[str, set[str]] = {n: set() for n in dirs}
    for p in meta["packages"]:
        for dep in p["dependencies"]:
            if dep["name"] in users:
                users[dep["name"]].add(p["name"])

    files = changed_files(base, head)
    if files is None or any(f.startswith(GLOBAL) or f in GLOBAL for f in files):
        picked = set(dirs)
    else:
        picked = {n for n, d in dirs.items() if any(f.startswith(d) for f in files)}
        todo = list(picked)
        while todo:
            for u in users[todo.pop()]:
                if u not in picked:
                    picked.add(u)
                    todo.append(u)

    args = " ".join(f"-p {n}" for n in sorted(picked))
    lines = [f"packages={args}", f"any={'true' if picked else 'false'}"]
    print("\n".join(lines))
    print(f"packages to test: {len(picked)} of {len(dirs)}", file=sys.stderr)
    out = os.environ.get("GITHUB_OUTPUT")
    if out:
        with open(out, "a", encoding="utf-8") as f:
            f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
