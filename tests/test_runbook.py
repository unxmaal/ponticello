import subprocess
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parent.parent / "tools"))
import runbook as rb

CODE = """### A1 A thing
- Kind: code
- Who: haiku
- Needs: none
- Files: `crates/x/src/a.rs`, `crates/x/tests/a.rs`
- Red: **it_adds**: 1 and 1 give 2. **it_was_there**: stays *(guard)*. **it_carries**: 9 and 1.
- Fails with: `not yet implemented`
- Green: add.
- Test: `true`
"""
HEAD = "# Part 1: x\n\n# Part 3: Tasks\n\n"
RED = "test it_adds ... FAILED\ntest it_was_there ... ok\ntest m::it_carries ... FAILED\nnot yet implemented\n"
GREEN = RED.replace("FAILED", "ok")


def one(text=CODE):
    return rb.parse(HEAD + text)["A1"]


def test_the_real_runbook_is_well_formed():
    tasks = rb.parse((rb.ROOT / "RUNBOOK.md").read_text())
    roots = [t.id for t in tasks.values() if not t.needs]
    assert roots == ["G0"]


def test_red_tests_and_guards_are_told_apart():
    assert one().tests() == ({"it_adds", "it_carries"}, {"it_was_there"})


@pytest.mark.parametrize(
    ("old", "new", "why"),
    [
        ("- Who: haiku", "- Who: gpt", "unknown Who"),
        ("- Kind: code", "- Kind: cod", "unknown Kind"),
        ("- Green: add.\n", "", "Green"),
        ("- Green: add.", "- Review: x\n- Green: add.", "Review"),
        ("Needs: none", "Needs: Z9", "unknown task Z9"),
        ("Needs: none", "Needs: A1", "circle"),
        ("**it_carries**", "**it_adds**", "named twice"),
        (", `crates/x/tests/a.rs`", "", "no test file"),
        ("- Green: add.", "- Green: add.\nstray", "not a field"),
    ],
)
def test_bad_tasks_are_refused(old, new, why):
    with pytest.raises(rb.Refused, match=why):
        one(CODE.replace(old, new))


def test_a_good_red_and_green_pass():
    rb.judge_red(one(), 101, RED)
    rb.judge_green(one(), 0, GREEN)


@pytest.mark.parametrize(
    ("status", "output", "why"),
    [
        (0, GREEN, "passes"),
        (101, "error[E0425]: x\ncould not compile", "does not build"),
        (101, RED.replace("it_adds ... FAILED", "it_adds ... ok"), "did not fail at red: it_adds"),
        (101, RED.replace("test it_was_there ... ok\n", ""), "did not run: it_was_there"),
        (101, RED + "test old ... FAILED\n", "does not name fail at red: old"),
        (101, RED.replace("not yet implemented", "boom"), "does not hold"),
    ],
)
def test_bad_reds_are_refused(status, output, why):
    with pytest.raises(rb.Refused, match=why):
        rb.judge_red(one(), status, output)


def test_green_needs_every_test_seen_to_pass():
    with pytest.raises(rb.Refused, match="it_adds"):
        rb.judge_green(one(), 0, GREEN.replace("it_adds ... ok", "it_adds ... ignored"))
    with pytest.raises(rb.Refused, match="fails at green"):
        rb.judge_green(one(), 101, GREEN)


@pytest.fixture
def repo(tmp_path):
    def git(*args):
        subprocess.run(["git", "-C", tmp_path, "-c", "user.name=t", "-c", "user.email=t@t",
                        *args], check=True, capture_output=True)

    def commit(subject, **files):
        for name, text in files.items():
            path = tmp_path / "crates/x" / {"src": "src/a.rs", "test": "tests/a.rs",
                                            "other": "src/b.rs"}[name]
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        git("add", ".")
        git("commit", "--allow-empty", "-m", subject)

    git("init", "-q", "-b", "main")
    commit("start")
    git("switch", "-qc", "task/A1")
    return tmp_path, commit


def test_red_then_green_is_accepted(repo):
    path, commit = repo
    commit("red: A1 add", src="stub", test="t")
    commit("green: A1 add", src="real")
    assert len(rb.check_history(path, one())) == 2


@pytest.mark.parametrize(
    ("commits", "why"),
    [
        ([("green: A1 add", {"src": "r", "test": "t"})], "found 1"),
        ([("green: A1 a", {"src": "r"}), ("red: A1 a", {"test": "t"})], "must start with"),
        ([("red: B2 a", {"test": "t"}), ("green: A1 a", {"src": "r"})], "must start with"),
        ([("red: A1 a", {"src": "s"}), ("green: A1 a", {"src": "r"})], "no test file"),
        ([("red: A1 a", {"test": "t"}), ("green: A1 a", {"src": "r", "test": "u"})],
         "changes a test file"),
        ([("red: A1 a", {"test": "t"}), ("green: A1 a", {"other": "r"})], "outside Files"),
    ],
)
def test_bad_histories_are_refused(repo, commits, why):
    path, commit = repo
    for subject, files in commits:
        commit(subject, **files)
    with pytest.raises(rb.Refused, match=why):
        rb.check_history(path, one())


def test_uncommitted_work_is_refused(repo):
    path, _ = repo
    (path / "x").write_text("x")
    with pytest.raises(rb.Refused, match="uncommitted"):
        rb.check_history(path, one())


def test_show_gives_the_contract_and_one_task():
    text = HEAD + CODE + CODE.replace("A1", "A2")
    shown = rb.show(text, rb.parse(text)["A2"])
    assert "# Part 1" in shown and "### A2" in shown and "### A1" not in shown


def test_seed_adds_and_drops_needs(monkeypatch):
    calls = []
    rows = {i: {"id": f"p-{i}"} for i in ("A1", "A2", "A3")}

    def br(*args):
        calls.append(args)
        return [{"depends_on_id": "p-A3"}] if args[:2] == ("dep", "list") else None

    monkeypatch.setattr(rb, "issues", lambda: rows)
    monkeypatch.setattr(rb, "br", br)
    tasks = rb.parse(HEAD + CODE + CODE.replace("A1", "A2").replace("Needs: none", "Needs: A1"))
    rb.seed({"A2": tasks["A2"]})
    assert ("dep", "add", "p-A2", "p-A1") in calls
    assert ("dep", "remove", "p-A2", "p-A3") in calls


def test_each_task_builds_in_its_own_folder(tmp_path):
    # Cargo names a workspace crate's output the same in every worktree.
    seen = [rb.run("echo $CARGO_TARGET_DIR", tmp_path, name)[1].strip() for name in ("A1", "B1")]
    assert seen == [str(rb.ROOT / "tmp/target/check-A1"), str(rb.ROOT / "tmp/target/check-B1")]


def test_landing_reuses_one_folder_and_a_check_does_not(monkeypatch):
    names = []

    def at_commit(commit, commands, name):
        names.append(name)
        raise rb.Refused("far enough")

    monkeypatch.setattr(rb, "check_history", lambda tree, task: ["red", "green"])
    monkeypatch.setattr(rb, "at_commit", at_commit)
    task = rb.parse(HEAD + CODE)["A1"]
    for args in ((task,), (task, "land")):
        with pytest.raises(rb.Refused, match="far enough"):
            rb.check(*args)
    assert names == ["A1", "land"]


def test_red_runs_every_test_file(monkeypatch):
    ran = []

    def at_commit(commit, commands, name):
        ran.append(commands[0])
        raise rb.Refused("far enough")

    monkeypatch.setattr(rb, "check_history", lambda tree, task: ["red", "green"])
    monkeypatch.setattr(rb, "at_commit", at_commit)
    text = CODE.replace("`true`", "`cargo test -p x --test a --test b`")
    task = rb.parse(HEAD + text)["A1"]
    with pytest.raises(rb.Refused, match="far enough"):
        rb.check(task)
    assert ran == ["cargo test --no-fail-fast -p x --test a --test b"]
