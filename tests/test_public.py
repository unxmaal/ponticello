"""What git tracks is public: no home folders, drives, home networks or keys of a real person."""
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PRIVATE = {
    "home folder": re.compile(r"/(?:Users|home)/(?!a b/)[a-z]\w*"),
    "drive": re.compile(r"/Volumes/(?=\w*[a-z0-9])(?!MUSIC)\w+"),
    "home network": re.compile(r"\b192\.168\.\d+\.\d+"),
    "tracker": re.compile(r"^\.beads/"),
    "key": re.compile(r"BEGIN [A-Z ]*PRIVATE KEY"),
}
# Its key belongs to a made-up certificate that has expired.
MADE_UP = {("crates/ponticello-sync/tests/http_tls.rs", "key"), ("tests/test_public.py", "key")}


def found(name, text):
    return {kind for kind, pattern in PRIVATE.items()
            if pattern.search(text) or pattern.search(name)} - {k for n, k in MADE_UP if n == name}


def test_nothing_private_is_tracked():
    names = subprocess.run(["git", "ls-files"], cwd=ROOT, check=True, capture_output=True,
                           text=True).stdout.split("\n")[:-1]
    texts = {name: (ROOT / name).read_text(errors="replace") for name in names if (ROOT / name).is_file()}
    assert len(texts) > 50
    assert {name: kinds for name, text in texts.items() if (kinds := found(name, text))} == {}


def test_the_patterns_see_what_they_are_for():
    home, drives = "/Users/" + "someone/x", "/Volumes/" + "Disk1/x"
    assert found("a", home) == {"home folder"}
    assert found("a", drives) == {"drive"}
    assert found("a", "192.168." + "1.20") == {"home network"}
    assert found(".beads/issues.jsonl", "") == {"tracker"}
    assert found("a", "-----BEGIN " + "PRIVATE KEY-----") == {"key"}
    assert found("a", "/Users/a b/x /Volumes/MUSIC/x 10.0.0.5 127.0.0.1") == set()
