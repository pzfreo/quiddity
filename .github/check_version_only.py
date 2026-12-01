"""Is BASE..HEAD a release bump: our own version fields plus documentation, nothing else?

Exit 0 when it is; 1, with the reason, when it is not. Anything unrecognised, and any error,
means "not version-only", so CI then runs everything. Allowed:
- documentation, as ci.yml's docs-only filter counts it (docs/**, **/*.md, LICENSE, NOTICE),
  changed freely, CHANGELOG.md included;
- the package version line of our three manifests, and our own crates' path pins in them;
- the [project] version line of crates/quiddity-py/pyproject.toml;
- in Cargo.lock, the version line of our own crates' [[package]] entries only;
- the expected version in tests/python/test_package.py's version assertion.
Each is a line replaced in place, with only the version string different, and every version
change is the same one transition, OLD -> NEW.

Usage: check_version_only.py [BASE] HEAD   (one argument: HEAD^1..HEAD; none: HEAD^1..HEAD)
"""
import re
import subprocess
import sys
import tomllib

SEMVER = r"\d+\.\d+\.\d+(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?"
MANIFESTS = ("Cargo.toml", "crates/haecceity/Cargo.toml", "crates/quiddity-py/Cargo.toml")
PYPROJECT = "crates/quiddity-py/pyproject.toml"
LOCK = "Cargo.lock"
PYTEST = "tests/python/test_package.py"

PACKAGE_VERSION = re.compile(rf'version = "(?P<v>{SEMVER})"')
PIN = re.compile(
    rf'(?P<name>[A-Za-z0-9_-]+) = \{{(?=[^{{}}]*\bpath = ")[^{{}}]*\bversion = "=?(?P<v>{SEMVER})"[^{{}}]*\}}'
)
ASSERTION = re.compile(rf'\s*assert quiddity\.__version__ == "(?P<v>{SEMVER})"')
HEADER = re.compile(r"\[\[?([^\[\]]+)\]\]?\s*")


class NotVersionOnly(Exception):
    pass


def is_docs(path):
    """ci.yml's paths-ignore: docs/**, **/*.md, LICENSE, NOTICE."""
    return path.startswith("docs/") or path.endswith(".md") or path in ("LICENSE", "NOTICE")


def own_crates(manifests):
    """Our crate names, read from the manifests' text."""
    return {tomllib.loads(text)["package"]["name"] for text in manifests}


def swap(old, new, pattern):
    """The (old, new) version when the two lines differ only in the version string."""
    a, b = pattern.fullmatch(old), pattern.fullmatch(new)
    if not a or not b:
        return None
    start, end = a.span("v")
    if old[:start] + b["v"] + old[end:] != new:
        return None
    return a, (a["v"], b["v"])


def section(lines, i):
    for line in reversed(lines[:i]):
        match = HEADER.fullmatch(line)
        if match:
            return match.group(1).strip()
    return ""


def file_pairs(path, old, new, crates):
    a, b = old.split("\n"), new.split("\n")
    if len(a) != len(b):
        raise NotVersionOnly(f"{path}: lines added or removed")
    pairs = set()
    for i, (x, y) in enumerate(zip(a, b)):
        if x == y:
            continue
        where = section(a, i)
        found = None
        if path in MANIFESTS:
            if where in ("package", "workspace.package"):
                found = swap(x, y, PACKAGE_VERSION)
            elif where.endswith("dependencies"):
                found = swap(x, y, PIN)
                if found and found[0]["name"] not in crates:
                    found = None
        elif path == PYPROJECT and where == "project":
            found = swap(x, y, PACKAGE_VERSION)
        elif path == LOCK and where == "package":
            names = [l for l in a[:i] if l.startswith("name = ") or l == "[[package]]"]
            name = names[-1] if names else ""
            if name in {f'name = "{c}"' for c in crates}:
                found = swap(x, y, PACKAGE_VERSION)
        elif path == PYTEST:
            found = swap(x, y, ASSERTION)
        if not found:
            raise NotVersionOnly(f"{path}:{i + 1}: not a version line of ours: {y!r}")
        pairs.add(found[1])
    return pairs


def classify(changes, crates):
    """changes: (status, old_mode, new_mode, path, old_text, new_text); texts are read lazily
    through callables. Returns the one (OLD, NEW) transition or raises NotVersionOnly."""
    pairs = set()
    for status, old_mode, new_mode, path, old_text, new_text in changes:
        if is_docs(path):
            continue
        if path not in (*MANIFESTS, PYPROJECT, LOCK, PYTEST):
            raise NotVersionOnly(f"{path}: not a version file or documentation")
        if status != "M" or old_mode != new_mode or new_mode != "100644":
            raise NotVersionOnly(f"{path}: status {status}, mode {old_mode} -> {new_mode}")
        pairs |= file_pairs(path, old_text(), new_text(), crates)
    if len(pairs) != 1:
        raise NotVersionOnly(f"expected one version transition, found {sorted(pairs)}")
    (pair,) = pairs
    if pair[0] == pair[1]:
        raise NotVersionOnly("the version does not change")
    return pair


def git(*args, cwd=None):
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True).stdout


def blob(sha, cwd=None):
    return lambda: git("cat-file", "blob", sha, cwd=cwd).decode("utf-8")


def git_changes(base, head, cwd=None):
    raw = git("diff", "--raw", "-z", "--no-renames", "--no-abbrev", "--no-ext-diff", base, head, cwd=cwd)
    fields = raw.split(b"\0")
    changes = []
    for meta, path in zip(fields[0::2], fields[1::2]):
        old_mode, new_mode, old_sha, new_sha, status = meta.decode().lstrip(":").split(" ")
        changes.append((status, old_mode, new_mode, path.decode("utf-8"), blob(old_sha, cwd), blob(new_sha, cwd)))
    return changes


def check(base, head, cwd=None):
    manifests = [git("show", f"{head}:{m}", cwd=cwd).decode("utf-8") for m in MANIFESTS]
    return classify(git_changes(base, head, cwd), own_crates(manifests))


def main(argv):
    if len(argv) > 2:
        sys.exit(__doc__)
    head = argv[-1] if argv else "HEAD"
    base = argv[0] if len(argv) == 2 else f"{head}^1"
    try:
        old, new = check(base, head)
    except Exception as error:  # fail closed on anything
        print(f"not version-only: {error}")
        return 1
    print(f"version-only: {old} -> {new}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
