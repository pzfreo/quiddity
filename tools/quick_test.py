#!/usr/bin/env python3
"""Run the quick tests locally on an incremental build: every test except the recorded slow ones.

    python3 tools/quick_test.py [--affected [BASE]] [--max-seconds S] [-- NEXTEST ARGS]

A test is slow when CI's Linux run recorded more than S seconds for it
(`.config/test-times.json`); a test with no record runs. `--affected` also runs the slow tests
that CI's PR tier would select for the Rust files changed since BASE (default: origin/main),
uncommitted edits included. Needs cargo-nextest. This is for the edit loop: CI, or
`tools/verify.sh`, still decides whether a change passes.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / ".github"))

from ci_tiers import full_tier_reason, touched_tests  # noqa: E402
from shards import filterset  # noqa: E402

MAX_SECONDS = 1.0


def skipped(durations, max_seconds, changed=()):
    """The recorded slow tests, less those the changed files select."""
    slow = {tuple(key.split(" ", 1)) for key, s in durations.items() if s > max_seconds}
    return slow - touched_tests(slow, changed)


def changed_since(base):
    def lines(*command):
        return subprocess.check_output(["git", *command], cwd=ROOT, text=True).splitlines()

    fork = lines("merge-base", base, "HEAD")[0]
    return (lines("diff", "--no-renames", "--name-only", fork, "--")
            + lines("ls-files", "--others", "--exclude-standard"))


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--affected", nargs="?", const="origin/main", metavar="BASE")
    parser.add_argument("--max-seconds", type=float, default=MAX_SECONDS)
    parser.add_argument("nextest", nargs="*", help="passed on to cargo nextest run, after --")
    args = parser.parse_args()
    changed = changed_since(args.affected) if args.affected else []
    if reason := full_tier_reason(changed):
        print(f"note: CI runs the full suite for this change: {reason}", file=sys.stderr)
    durations = json.loads((ROOT / ".config/test-times.json").read_text())["Linux"]
    skip = skipped(durations, args.max_seconds, changed)
    print(f"Leaving out {len(skip)} recorded slow tests", file=sys.stderr, flush=True)
    os.chdir(ROOT)
    os.execvp("cargo", ["cargo", "nextest", "run", "--workspace", "--tests", "--locked",
                        "--cargo-profile", "fast", "-E", f"not ({filterset(skip)})",
                        *args.nextest])


if __name__ == "__main__":
    main()
