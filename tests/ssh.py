import os
import pwd
import shutil
import socket
import subprocess as sp
import time
from pathlib import Path

import pexpect

if os.getenv("KC_ISOLATED_TEST") != "1" or not os.getenv("DBUS_SESSION_BUS_ADDRESS"):
    raise SystemExit("Run KC_TEST_SSH=1 bash tests/linux.sh")

root = Path.home()
remote = root / "remote"
remote.mkdir(mode=0o700)
user = pwd.getpwuid(os.getuid()).pw_name
kc = Path(shutil.which("kc")).resolve()
ssh = shutil.which("ssh")


def run(*args, data=None, ok=True, env=None):
    result = sp.run(args, input=data, capture_output=True, timeout=30, env=env)
    assert (result.returncode == 0) == ok, (args[0], result.returncode, result.stderr)
    return result.stdout


def key(name):
    filename = root / name
    run("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", filename)
    return filename.with_suffix(".pub").read_text()


def put(name, value, env=None):
    run(kc, "add", "--stdin", name, data=(value + b"\n") * 2, env=env)


def push(*args, ok=True):
    out = run(kc, "sync", *args, ok=ok)
    assert b"fixture-value" not in out
    return out


def replace(answer, ok):
    proc = pexpect.spawn(str(kc), ["sync", "fixture", "A", "--resolve", "replace-remote"], timeout=30)
    proc.expect("Type A to confirm:")
    proc.sendline(answer)
    proc.expect(pexpect.EOF)
    proc.close()
    assert (proc.exitstatus == 0) == ok


def exercise(env):
    put("A", b"fixture-value-1")
    put("B", b"fixture-value-2")
    known = root / "known"
    trusted = known.read_text()
    known.write_text(trusted.split(" ")[0] + " " + key("wrong-host"))
    push("fixture", "A", ok=False)
    assert not run(kc, "list", env=env)
    known.write_text(trusted)
    assert b"source-only=1 shared=0" in push("--dry-run", "fixture", "A")
    assert not run(kc, "list", env=env)
    put("B", b"local", env)
    assert push("--plan", "fixture", "A", "B") == (
        b"source-only=1 shared=1 matched=0 different=0 inaccessible=0 unchecked=1\n"
    )
    assert push("--dry-run", "fixture", "A", "B", ok=False) == (
        b"source-only=1 shared=1 matched=0 different=1 inaccessible=0 unchecked=0\n"
    )
    assert run(kc, "get", "B", env=env) == b"local"
    assert not run(kc, "sync", "--plan", "fixture", "MISSING", ok=False)
    assert b"No history" in push("history", "fixture", "B")
    assert b"Conflict" in push("fixture", "A", "B", ok=False)
    assert run(kc, "list", env=env) == b"B\n"
    assert b"Create" in push("fixture", "A")
    assert b"matched=1 different=0" in push("--dry-run", "fixture", "A")
    assert b"Match" in push("fixture", "A")
    assert run(kc, "get", "A", env=env) == b"fixture-value-1"
    run("secret-tool", "store", "--label=env:A", "service", "env", "name", "A",
        "host", run("hostname", "-s").decode().strip(), data=b"rotated")
    assert b"Update" in push("fixture", "A")
    assert run(kc, "get", "A", env=env) == b"rotated"
    run("secret-tool", "store", "--label=env:A", "service", "env", "name", "A",
        "host", run("hostname", "-s").decode().strip(), data=b"changed", env=env)
    assert b"Kept" in push("fixture", "A", "--resolve", "keep-remote")
    push("fixture", "A", "--resolve", "replace-remote", ok=False)
    replace("wrong", False)
    assert run(kc, "get", "A", env=env) == b"changed"
    replace("A", True)
    assert run(kc, "get", "A", env=env) == b"rotated"
    assert run(kc, "list", env=env) == b"A\nB\n"
    assert run(kc, "list") == b"A\nB\n"
    history = push("history", "fixture", "A")
    assert [line.split()[-1] for line in history.splitlines()] == [
        b"Create", b"Match", b"Update", b"Kept", b"Replaced"
    ]
    run("secret-tool", "clear", "service", "env", "name", "A", env=env)
    assert b"Conflict" in push("fixture", "A", ok=False)
    assert run(kc, "list", env=env) == b"B\n"
    assert b"Conflict" in push("history", "fixture", "A")
    assert not list(root.rglob("secret-env-names"))


def main():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    (root / "authorized").write_text("restrict " + key("client"))
    (root / "known").write_text(f"[127.0.0.1]:{port} " + key("host"))
    (root / "config").write_text(f"""Host fixture
  HostName 127.0.0.1
  Port {port}
  User {user}
  IdentityFile {root}/client
  IdentitiesOnly yes
  UserKnownHostsFile {root}/known
  GlobalKnownHostsFile /dev/null
  BatchMode yes
""")
    wrapper = root / "ssh"
    wrapper.write_text(f'#!/bin/sh\nexec "{ssh}" -F "{root}/config" "$@"\n')
    wrapper.chmod(0o700)
    os.environ["PATH"] = f'{root}:{os.environ["PATH"]}'
    env = dict(os.environ, HOME=str(remote), XDG_RUNTIME_DIR=str(remote))
    bus = sp.Popen(["dbus-daemon", "--session", "--nofork", "--print-address"], env=env, stdout=sp.PIPE)
    try:
        env["DBUS_SESSION_BUS_ADDRESS"] = bus.stdout.readline().decode().strip()
        assert env["DBUS_SESSION_BUS_ADDRESS"].startswith("unix:")
        run("gnome-keyring-daemon", "--unlock", "--components=secrets", data=b"dummy", env=env)
        (root / "sshd_config").write_text(f"""ListenAddress 127.0.0.1
LogLevel ERROR
Port {port}
HostKey {root}/host
PidFile {root}/pid
AuthorizedKeysFile {root}/authorized
StrictModes no
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitUserRC no
AllowUsers {user}
DisableForwarding yes
ForceCommand /usr/bin/env -i HOME={remote} XDG_RUNTIME_DIR={remote} DBUS_SESSION_BUS_ADDRESS={env["DBUS_SESSION_BUS_ADDRESS"]} {kc} sync-receive-v1
""")
        server = sp.Popen([shutil.which("sshd"), "-D", "-e", "-f", root / "sshd_config"])
        try:
            for _ in range(100):
                assert server.poll() is None
                if (root / "pid").exists():
                    break
                time.sleep(0.02)
            exercise(env)
        finally:
            server.terminate()
            server.wait(timeout=5)
    finally:
        bus.terminate()
        bus.wait(timeout=5)
    print("Isolated SSH sync passed")


main()
