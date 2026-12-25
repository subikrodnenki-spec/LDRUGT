"""Создаёт script.rpyc и archive.rpa: свою крошечную игру в формате Ren'Py.

Запуск: python make.py (из этой папки). Сам Ren'Py не нужен.
"""
import pickle
import struct
import sys
import types
import zlib


for package in ["renpy", "renpy.ast", "renpy.sl2", "renpy.sl2.slast", "renpy.text", "renpy.text.text"]:
    sys.modules[package] = types.ModuleType(package)


def node(module, name):
    cls = type(name, (), {"__module__": module})
    setattr(sys.modules[module], name, cls)

    def make(state):
        made = cls()
        made.state = state
        return made

    cls.__reduce_ex__ = lambda self, _: (cls, (), self.state)
    return make


Say, Menu, Define, Translate, PyCode, Displayable = (
    node(module, name)
    for module, name in [
        ("renpy.ast", "Say"),
        ("renpy.ast", "Menu"),
        ("renpy.ast", "Define"),
        ("renpy.ast", "Translate"),
        ("renpy.ast", "PyCode"),
        ("renpy.sl2.slast", "SLDisplayable"),
    ]
)
Text = type("Text", (), {"__module__": "renpy.text.text"})
sys.modules["renpy.text.text"].Text = Text


class PyExpr(str):
    """Кусок кода: в сценарии он хранится объектом, а не простой строкой."""

    __module__ = "renpy.ast"

    def __reduce_ex__(self, _):
        return (PyExpr, (str(self), "game/script.rpy", 1))


sys.modules["renpy.ast"].PyExpr = PyExpr
number = 0


def slots(**fields):
    global number
    number += 1
    return (None, dict(fields, name=("game/script.rpy", 1700000000, number)))


def define(store, name, code):
    code = PyCode((1, PyExpr(code), ("game/script.rpy", 1), "eval"))
    return Define(slots(store=store, varname=name, code=code))


def say(who, what):
    return Say(slots(who=who, what=what))


statements = [
    define("store.config", "name", '_("Little Game")'),
    define("store", "e", 'Character(_("Eileen"), color="#fff")'),
    say("e", "Hello, {i}[player]{/i}! Take [[this]."),
    say(None, "Rain."),
    say('"Guard"', "Stop!"),
    Menu(slots(items=[("Go left", "True", [say("e", "Left it is.")]), ("...", "True", None)])),
    Translate(slots(language="french", block=[say("e", "Bonjour.")])),
    Displayable({"displayable": Text, "positional": [PyExpr('_("Back")')], "keyword": []}),
    Displayable({"displayable": Text, "positional": [PyExpr('"Quit"'), PyExpr("variable")], "keyword": []}),
]


def rpyc(content):
    data = zlib.compress(pickle.dumps(({"version": 1}, content), 2))
    header = b"RENPY RPC2"
    start = len(header) + 3 * 12
    table = struct.pack("<III", 1, start, len(data))
    table += struct.pack("<III", 2, start + len(data), len(data))
    return header + table + struct.pack("<III", 0, 0, 0) + data + data


def rpa(files):
    key = 0x42424242
    body, index = b"", {}
    start = len(b"RPA-3.0 %016x %08x\n" % (0, 0))
    for name, data in files.items():
        index[name] = [((start + len(body)) ^ key, len(data) ^ key, b"")]
        body += data
    offset = start + len(body)
    return b"RPA-3.0 %016x %08x\n" % (offset, key) + body + zlib.compress(pickle.dumps(index, 2))


with open("script.rpyc", "wb") as file:
    file.write(rpyc(statements))
with open("archive.rpa", "wb") as file:
    file.write(rpa({
        "script.rpyc": rpyc(statements),
        "tl/german/script.rpyc": rpyc([say("e", "Hallo.")]),
        "images/a.png": b"not a script",
    }))
