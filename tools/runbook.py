# /// script
# requires-python = ">=3.12"
# ///
"""Read RUNBOOK.md, make its tracker issues, and enforce red then green."""

from __future__ import annotations

import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from fnmatch import fnmatchcase
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO = "rustup run 1.99.0 cargo "
TIME_LIMIT = 1200
KINDS = {"code", "check", "owner"}
WHOS = {"haiku", "sonnet", "coordinator", "owner"}
BASE = ["Kind", "Who", "Needs", "Test"]
WANTED = {
    "code": BASE + ["Files", "Red", "Fails with", "Green"],
    "check": BASE + ["Files", "Do"],
    "owner": BASE + ["Do"],
}
GATE = [
    "cargo fmt --all --check",
    "cargo clippy --workspace --all-targets --locked -- -D warnings",
    "cargo test --workspace --locked",
]
HEADING = re.compile(r"^### (\S+) (.+)$")
FIELD = re.compile(r"^- ([A-Z][A-Za-z ]*): (.*)$")
TEST_NAME = re.compile(r"\*\*([a-z0-9_]+)\*\*")
GUARD = "*(guard)*"
RESULT = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED)$", re.M)
NOT_A_RED = ("error[E", "could not compile", "error: no test target", "error: unexpected")


class Refused(Exception):
    pass


@dataclass(frozen=True)
class Task:
    id: str
    title: str
    text: str
    fields: dict[str, str]

    @property
    def kind(self) -> str:
        return self.fields["Kind"]

    @property
    def needs(self) -> list[str]:
        raw = self.fields["Needs"]
        return [] if raw == "none" else [n.strip() for n in raw.split(",")]

    @property
    def files(self) -> list[str]:
        return re.findall(r"`([^`]+)`", self.fields.get("Files", ""))

    @property
    def test(self) -> str:
        return self.fields["Test"].strip("`")

    @property
    def fails_with(self) -> str:
        return self.fields["Fails with"].strip("`")

    def tests(self) -> tuple[set[str], set[str]]:
        """The tests that must fail at red, and those that may already pass."""
        must, guards = set(), set()
        red = self.fields["Red"]
        found = list(TEST_NAME.finditer(red))
        for at, match in enumerate(found):
            end = found[at + 1].start() if at + 1 < len(found) else len(red)
            (guards if GUARD in red[match.end() : end] else must).add(match[1])
        return must, guards


def parse(text: str) -> dict[str, Task]:
    head, mark, body = text.partition("\n# Part 3: Tasks\n")
    if not mark:
        raise Refused("RUNBOOK.md has no '# Part 3: Tasks'")
    blocks: list[list[str]] = []
    for line in body.splitlines():
        if HEADING.match(line):
            blocks.append([line])
        elif line.startswith("#"):
            blocks.append([])
        elif blocks and blocks[-1]:
            blocks[-1].append(line)
    tasks: dict[str, Task] = {}
    for block in filter(None, blocks):
        ident, title = HEADING.match(block[0]).groups()
        fields: dict[str, str] = {}
        for line in filter(str.strip, block[1:]):
            match = FIELD.match(line)
            if not match:
                raise Refused(f"{ident}: not a field: {line[:60]!r}")
            if match[1] in fields:
                raise Refused(f"{ident}: {match[1]!r} given twice")
            fields[match[1]] = match[2].strip()
        if ident in tasks:
            raise Refused(f"{ident}: used twice")
        tasks[ident] = Task(ident, title, "\n".join(block).strip(), fields)
        _validate(tasks[ident])
    _check_needs(tasks)
    return tasks


def _validate(task: Task) -> None:
    kind = task.fields.get("Kind")
    if kind not in KINDS:
        raise Refused(f"{task.id}: unknown Kind {kind!r}")
    if set(task.fields) != set(WANTED[kind]):
        odd = sorted(set(task.fields) ^ set(WANTED[kind]))
        raise Refused(f"{task.id}: missing or unexpected field: {', '.join(odd)}")
    if task.fields["Who"] not in WHOS:
        raise Refused(f"{task.id}: unknown Who {task.fields['Who']!r}")
    if kind == "code":
        if not task.tests()[0]:
            raise Refused(f"{task.id}: no test that must fail")
        names = TEST_NAME.findall(task.fields["Red"])
        if len(names) != len(set(names)):
            raise Refused(f"{task.id}: a test is named twice")
        if not any(_is_test(f) for f in task.files):
            raise Refused(f"{task.id}: Files has no test file")


def _check_needs(tasks: dict[str, Task]) -> None:
    done: set[str] = set()

    def visit(ident: str, path: tuple[str, ...]) -> None:
        if ident in path:
            raise Refused("circle in Needs: " + " -> ".join((*path, ident)))
        if ident in done:
            return
        for need in tasks[ident].needs:
            if need not in tasks:
                raise Refused(f"{ident}: needs unknown task {need}")
            visit(need, (*path, ident))
        done.add(ident)

    for ident in tasks:
        visit(ident, ())


def show(text: str, task: Task) -> str:
    return text.partition("\n# Part 3: Tasks\n")[0].rstrip() + "\n\n# Your task\n\n" + task.text


def _is_test(name: str) -> bool:
    return "tests" in Path(name).parts[:-1]


def _allowed(name: str, patterns: list[str]) -> bool:
    parts = name.split("/")
    return any(
        len(parts) == len(p.split("/")) and all(map(fnmatchcase, parts, p.split("/")))
        for p in patterns
    )


def git(repo: Path, *args: str) -> str:
    done = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True)
    if done.returncode:
        raise Refused(f"git {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout


def check_history(tree: Path, task: Task) -> list[str]:
    if git(tree, "status", "--porcelain"):
        raise Refused("the worktree has uncommitted changes")
    commits = git(tree, "rev-list", "--reverse", "main..HEAD").split()
    prefixes = ["red", "green"] if task.kind == "code" else ["check"]
    if len(commits) != len(prefixes):
        raise Refused(f"wanted {len(prefixes)} commit(s), found {len(commits)}")
    for commit, prefix in zip(commits, prefixes):
        subject = git(tree, "log", "-1", "--format=%s", commit).strip()
        if not subject.startswith(f"{prefix}: {task.id} "):
            raise Refused(f"subject must start with '{prefix}: {task.id} ': {subject!r}")
        names = git(tree, "diff", "--name-only", "--no-renames", f"{commit}^", commit).split("\n")
        names = [n for n in names if n]
        outside = [n for n in names if not _allowed(n, task.files)]
        if outside:
            raise Refused(f"changed outside Files: {', '.join(outside)}")
        if prefix == "green" and any(map(_is_test, names)):
            raise Refused("the green commit changes a test file")
        if prefix == "red" and not any(map(_is_test, names)):
            raise Refused("the red commit has no test file")
    return commits


def results(output: str) -> dict[str, set[str]]:
    found: dict[str, set[str]] = {"ok": set(), "FAILED": set()}
    for name, result in RESULT.findall(output):
        found[result].add(name.rsplit("::", 1)[-1])
    return found


def judge_red(task: Task, status: int, output: str) -> None:
    for marker in NOT_A_RED:
        if marker in output:
            raise Refused(f"not a red, it does not build: {marker!r}\n{_tail(output)}")
    if status == 0:
        raise Refused("the red commit passes")
    must, guards = task.tests()
    got = results(output)
    if quiet := must - got["FAILED"]:
        raise Refused(f"did not fail at red: {', '.join(sorted(quiet))}")
    if absent := guards - got["FAILED"] - got["ok"]:
        raise Refused(f"guards that did not run: {', '.join(sorted(absent))}")
    if others := got["FAILED"] - must - guards:
        raise Refused(f"tests the task does not name fail at red: {', '.join(sorted(others))}")
    if task.fails_with not in output:
        raise Refused(f"the red output does not hold {task.fails_with!r}")


def judge_green(task: Task, status: int, output: str) -> None:
    if status:
        raise Refused(f"Test fails at green\n{_tail(output)}")
    if task.kind == "code":
        must, guards = task.tests()
        # Exit status 0 also covers tests that were skipped or never ran.
        if absent := (must | guards) - results(output)["ok"]:
            raise Refused(f"not seen to pass at green: {', '.join(sorted(absent))}")


def _tail(output: str) -> str:
    return "\n".join(output.rstrip().splitlines()[-20:])


def run(command: str, cwd: Path, name: str) -> tuple[int, str]:
    command = re.sub(r"^cargo ", CARGO, command)
    env = {k: v for k, v in os.environ.items() if not k.startswith("CARGO_")}
    env |= {"CARGO_TARGET_DIR": str(ROOT / "tmp/target" / f"check-{name}"), "CARGO_TERM_COLOR": "never"}
    with tempfile.TemporaryFile() as log:
        child = subprocess.Popen(
            command, shell=True, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
            stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
        )
        try:
            status = child.wait(TIME_LIMIT)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait()
            raise Refused(f"longer than {TIME_LIMIT} s: {command}") from None
        log.seek(0)
        return status, log.read().decode(errors="replace")


def at_commit(commit: str, commands: list[str], name: str) -> list[tuple[int, str]]:
    base = ROOT / "tmp/check"
    base.mkdir(parents=True, exist_ok=True)
    tree = Path(tempfile.mkdtemp(dir=base))
    try:
        git(ROOT, "worktree", "add", "--quiet", "--detach", str(tree), commit)
        return [run(command, tree, name) for command in commands]
    finally:
        subprocess.run(["git", "-C", str(ROOT), "worktree", "remove", "--force", str(tree)],
                       capture_output=True)
        shutil.rmtree(tree, ignore_errors=True)


def check(task: Task, folder: str = "") -> None:
    if task.kind == "owner":
        raise Refused(f"{task.id} is an owner task: there is nothing to check")
    commits = check_history(ROOT / "tmp/wt" / task.id, task)
    if task.kind == "code":
        # Without this, cargo skips the test files after the first one that fails.
        test = task.test.replace("cargo test ", "cargo test --no-fail-fast ", 1)
        judge_red(task, *at_commit(commits[0], [test], folder or task.id)[0])
        print("red: every named test fails as it should")
    first, *gate = at_commit(commits[-1], [task.test, *GATE], folder or task.id)
    judge_green(task, *first)
    print("green: every named test passes")
    for command, (status, output) in zip(GATE, gate):
        if status:
            raise Refused(f"{command}\n{_tail(output)}")
    print("gate: format, clippy and all tests pass")


def br(*args: str) -> object:
    done = subprocess.run(["br", *args, "--json"], cwd=ROOT, capture_output=True, text=True)
    if done.returncode:
        raise Refused(f"br {' '.join(args)}: {(done.stderr or done.stdout).strip()}")
    return json.loads(done.stdout) if done.stdout.strip() else None


def issues() -> dict[str, dict]:
    reply = br("list", "--all", "--limit", "0")
    rows = reply["issues"] if isinstance(reply, dict) else reply
    return {row["external_ref"]: row for row in rows if row.get("external_ref")}


def seed(tasks: dict[str, Task]) -> None:
    have = issues()
    new = [task for task in tasks.values() if task.id not in have]
    for task in new:
        br("create", f"{task.id} {task.title}", "--type", "task", "--external-ref", task.id,
           "--labels", f"{task.fields['Who']},{task.kind}",
           "--description", f"Read it with: uv run tools/runbook.py show {task.id}")
    have = issues()
    changed = 0
    for task in tasks.values():
        ident = have[task.id]["id"]
        now = {row["depends_on_id"] for row in br("dep", "list", ident) or []}
        want = {have[need]["id"] for need in task.needs}
        for need in sorted(want - now):
            br("dep", "add", ident, need)
        for need in sorted(now - want):
            br("dep", "remove", ident, need)
        changed += now != want
    print(f"{len(new)} issue(s) made, Needs changed on {changed}")


def land(task: Task) -> None:
    issue = issues().get(task.id)
    if not issue:
        raise Refused(f"{task.id} has no issue: run seed")
    blocked = [n for n in task.needs if issues()[n]["status"] != "closed"]
    if blocked:
        raise Refused(f"{task.id} waits for {', '.join(blocked)}")
    if git(ROOT, "symbolic-ref", "--short", "HEAD").strip() != "main":
        raise Refused("the main checkout is not on main")
    branch = f"task/{task.id}"
    if git(ROOT, "merge-base", "main", branch) != git(ROOT, "rev-parse", "main"):
        raise Refused(f"main has moved: rebase {branch} and land again")
    # One landing at a time, from new checkouts: only outside crates are reused.
    check(task, "land")
    git(ROOT, "merge", "--ff-only", branch)
    br("close", issue["id"], "--reason", "landed")
    git(ROOT, "worktree", "remove", str(ROOT / "tmp/wt" / task.id))
    git(ROOT, "branch", "-d", branch)
    for name in (task.id, f"check-{task.id}"):
        shutil.rmtree(ROOT / "tmp/target" / name, ignore_errors=True)
    print(f"{task.id} is on main, and {issue['id']} is closed")


def main(argv: list[str]) -> int:
    commands = {"lint", "seed", "show", "check", "land"}
    if not argv or argv[0] not in commands or len(argv) != (1 if argv[0] in {"lint", "seed"} else 2):
        print("use: runbook.py lint | seed | show ID | check ID | land ID", file=sys.stderr)
        return 2
    try:
        text = (ROOT / "RUNBOOK.md").read_text()
        tasks = parse(text)
        if argv[0] == "lint":
            print(f"{len(tasks)} tasks, well formed")
        elif argv[0] == "seed":
            seed(tasks)
        elif argv[1] not in tasks:
            raise Refused(f"no task {argv[1]}")
        elif argv[0] == "show":
            print(show(text, tasks[argv[1]]))
        else:
            {"check": check, "land": land}[argv[0]](tasks[argv[1]])
    except Refused as why:
        print(f"REFUSED: {why}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
