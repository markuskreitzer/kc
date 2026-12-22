import asyncio
import json
import os
import sys
from pathlib import Path

from dbus_next import Message, MessageType, Variant
from dbus_next.aio import MessageBus
from dbus_next.constants import RequestNameReply

if os.environ.get("KC_ISOLATED_TEST") != "1" or not os.getenv("DBUS_SESSION_BUS_ADDRESS"):
    raise SystemExit("Run bash tests/linux.sh")

DEST = "org.freedesktop.secrets"
ROOT = "/org/freedesktop/secrets"
SERVICE = "org.freedesktop.Secret.Service"
ITEM = "org.freedesktop.Secret.Item"
COLLECTION = "org.freedesktop.Secret.Collection"
PROPERTIES = "org.freedesktop.DBus.Properties"
SCOPE = {"service": "env", "host": os.uname().nodename.split(".")[0]}


async def listing(*args, fail=False, **environment):
    proc = await asyncio.create_subprocess_exec(
        "kc", "list", *args, stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE, env={**os.environ, **environment},
    )
    out, err = await asyncio.wait_for(proc.communicate(), 15)
    assert proc.returncode == int(fail), (proc.returncode, err)
    assert bool(err) == fail
    return out, err


async def mock(bus):
    assert await bus.request_name(DEST) == RequestNameReply.PRIMARY_OWNER
    calls = []
    first, last = ROOT + "/one", ROOT + "/two"

    def respond(msg):
        if msg.message_type != MessageType.METHOD_CALL:
            return
        calls.append((msg.path, msg.interface, msg.member, msg.body))
        if msg.member == "SearchItems":
            if mode == "unavailable":
                return Message.new_error(msg, "org.freedesktop.DBus.Error.Failed", "private")
            return Message.new_method_return(msg, "aoao", [[first], [last]])
        if msg.member == "Get":
            attrs = dict(SCOPE, name="Z")
            if msg.path == last:
                if mode == "denied":
                    return Message.new_error(msg, "org.freedesktop.DBus.Error.AccessDenied", "private")
                if mode == "missing":
                    del attrs["name"]
                elif mode == "invalid":
                    attrs["name"] = "invalid\nvalue"
                elif mode == "wrong_host":
                    attrs["host"] += "-other"
                else:
                    attrs["name"] = "A"
            return Message.new_method_return(msg, "v", [Variant("a{ss}", attrs)])
        return Message.new_error(msg, "org.freedesktop.DBus.Error.Failed", "unexpected call")

    bus.add_message_handler(respond)
    expected = [(ROOT, SERVICE, "SearchItems", [SCOPE])]
    expected.extend((p, PROPERTIES, "Get", [ITEM, "Attributes"]) for p in (first, last))
    for mode in ("ok", "denied", "missing", "invalid", "wrong_host", "unavailable"):
        calls.clear()
        out, err = await listing(fail=mode != "ok")
        assert calls == (expected[:1] if mode == "unavailable" else expected)
        assert b"private" not in err and b"invalid\nvalue" not in err
        if mode == "ok":
            assert out == b"A\nZ\n"
        elif mode in ("missing", "invalid"):
            assert out == b"Z\n" and b"malformed" in err
        else:
            assert out == b""
    print("Metadata call allowlist and failure checks passed")


async def real(bus):
    async def call(path, interface, member, signature, body):
        reply = await bus.call(Message(destination=DEST, path=path, interface=interface,
                                       member=member, signature=signature, body=body))
        assert reply.message_type == MessageType.METHOD_RETURN, member
        return reply.body

    collection, = await call(ROOT, SERVICE, "ReadAlias", "s", ["default"])
    _, session = await call(ROOT, SERVICE, "OpenSession", "sv", ["plain", Variant("s", "")])

    async def create(name, **scope):
        props = {
            ITEM + ".Label": Variant("s", "synthetic"),
            ITEM + ".Attributes": Variant("a{ss}", dict(SCOPE, name=name, **scope)),
        }
        path, prompt = await call(collection, COLLECTION, "CreateItem", "a{sv}(oayays)b",
                                  [props, [session, b"", b"fixture", "text/plain"], False])
        assert prompt == "/"
        return path

    await create("WRONG_HOST", host=SCOPE["host"] + "-other")
    await create("WRONG_SERVICE", service="other")
    assert await listing() == (b"", b"")
    await create("SYN_A")
    assert await listing() == (b"SYN_A\n", b"")
    duplicate = await create("SYN_A")
    out, err = await listing(fail=True)
    assert out == b"SYN_A\n" and b"duplicate" in err
    out, _ = await listing("--json", fail=True)
    assert json.loads(out) == [{"name": "SYN_A", "matches": 2}]
    for args in (["get", "SYN_A"], ["run", "SYN_A", "--", "true"],
                 ["update", "SYN_A"], ["rm", "SYN_A"]):
        proc = await asyncio.create_subprocess_exec(
            "kc", *args, stdin=asyncio.subprocess.DEVNULL,
            stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE,
        )
        out, err = await asyncio.wait_for(proc.communicate(), 10)
        assert proc.returncode == 1 and not out and b"Duplicate entries" in err
    assert await call(duplicate, ITEM, "Delete", "", []) == ["/"]
    assert await listing() == (b"SYN_A\n", b"")
    _, prompt = await call(ROOT, SERVICE, "Lock", "ao", [[collection]])
    assert prompt == "/"
    unlocked, locked = await call(ROOT, SERVICE, "SearchItems", "a{ss}", [SCOPE])
    assert not unlocked and len(locked) == 1
    assert await listing() == (b"SYN_A\n", b"")
    assert await call(ROOT, SERVICE, "SearchItems", "a{ss}", [SCOPE]) == [[], locked]
    out, _ = await listing(fail=True, DBUS_SESSION_BUS_ADDRESS=f"unix:path={Path.home()}/absent")
    assert out == b""
    print("GNOME Keyring metadata checks passed")


async def main():
    bus = await MessageBus().connect()
    try:
        await {"mock": mock, "real": real}[sys.argv[1]](bus)
    finally:
        bus.disconnect()


asyncio.run(main())
