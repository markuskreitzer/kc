import os
from pathlib import Path
if os.environ.get("KC_ISOLATED_TEST") != "1":
    raise SystemExit("Run bash tests/linux.sh")

import pexpect
import subprocess as sp

def check(*args, ok=True):
    result = sp.run(args, capture_output=True)
    assert (result.returncode == 0) == ok, args[0]
    return result.stdout

def prompt(action, name, *values):
    child = pexpect.spawn("kc", [action, name], timeout=5)
    for value in values:
        child.expect(": ")
        child.sendline(value)
    child.expect(pexpect.EOF)
    child.close()
    assert child.exitstatus == 0

registry = Path.home() / ".config/codex/secret-env-names"
assert not registry.exists()
assert check("kc", "list") == b"KC_SAMPLE\n"
registry.parent.mkdir(parents=True, exist_ok=True)
registry.write_text("STALE\ninvalid-name\n")

check("kc", "add", "KC_SAMPLE", ok=False)
check("kc", "update", "KC_MISSING", ok=False)
check("kc", "run", "KC_SAMPLE", "--", "sh", "-c", 'test "$KC_SAMPLE" = fixture')
assert check("kc", "get", "KC_SAMPLE") == b"fixture"
terminal = pexpect.spawn("kc", ["get", "KC_SAMPLE"], timeout=5)
terminal.expect("Refusing terminal output")
terminal.expect(pexpect.EOF)
terminal.close()
assert terminal.exitstatus == 1
assert check("bash", "-c", '. ./kc.sh && kc_get KC_SAMPLE') == b"fixture"
sp.run(["kc", "add", "--stdin", "KC_PIPE"], input=b"test\ntest\n", check=True)
assert check("kc", "get", "KC_PIPE") == b"test"
prompt("rm", "KC_PIPE", "KC_PIPE")
prompt("update", "KC_SAMPLE", "changed", "changed")
assert check("secret-tool", "lookup", "service", "env", "name", "KC_SAMPLE",
             "host", check("hostname", "-s").strip()) == b"changed"
prompt("add", "KC_SECOND", "two", "two")
assert check("kc", "list") == b"KC_SAMPLE\nKC_SECOND\n"
check("kc", "run", "KC_SAMPLE", "KC_SECOND", "--", "sh", "-c",
      'test "$KC_SAMPLE:$KC_SECOND" = changed:two')
check("bash", "-c", '. ./kc.sh && kc_export KC_SECOND && test "$KC_SECOND" = two')
for name in ["KC_SAMPLE", "KC_SECOND"]:
    prompt("rm", name, name)
    check("kc", "run", name, "--", "true", ok=False)
assert check("kc", "list") == b""
assert registry.read_text() == "STALE\ninvalid-name\n"
assert (Path.home() / ".config/kc/credentials.lock").is_file()
print("Linux integration passed")
