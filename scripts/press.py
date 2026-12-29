"""Presses keys in a KWin session, as the keyboard would, through its fake input protocol.

Speaks Wayland itself, as nothing that every desktop has can press keys. KWin allows it only in a
session such as scripts/kwin-session starts, never in the user's own.

  press right right esc ctrl+c meta+space  keys by name, with meta+ alt+ ctrl+ shift+ modifiers
  press --text '100 N to lbf'              types text, on an American keyboard
  press --move 640,240 --click             the pointer
"""

import os
import socket
import struct
import sys
import time

# Linux's codes for the keys, from input-event-codes.h.
KEYS = {
    "esc": 1, "delete": 14, "tab": 15, "return": 28, "enter": 28, "space": 57,
    "up": 103, "left": 105, "right": 106, "down": 108,
}
for first, row in [(2, "1234567890-="), (16, "qwertyuiop[]"), (30, "asdfghjkl;'`"), (43, "\\zxcvbnm,./")]:
    KEYS.update({character: first + place for place, character in enumerate(row)})
MODIFIERS = {
    "ctrl": 29, "shift": 42, "alt": 56, "opt": 56, "meta": 125, "cmd": 125,
}
SHIFTED = dict(zip('!@#$%^&*()_+{}:"~|<>?', "1234567890-=[];'`\\,./"))
LEFT_BUTTON = 272

# Every other object is numbered in the order it's made, as Wayland requires.
DISPLAY, REGISTRY = 1, 2


def text_argument(text):
    data = text.encode() + b"\0"
    return struct.pack("<I", len(data)) + data + bytes(-len(data) % 4)


class FakeInput:
    def __init__(self):
        path = os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"])
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(path)
        self.received = b""
        self.next_id = REGISTRY + 1
        self.send(DISPLAY, 1, struct.pack("<I", REGISTRY))
        name = self.wait().get("org_kde_kwin_fake_input")
        if name is None:
            sys.exit("press: KWin allows no fake input here; run it in scripts/kwin-session")
        interface = text_argument("org_kde_kwin_fake_input")
        self.fake_input = self.new_id()
        self.send(REGISTRY, 0, struct.pack("<I", name) + interface + struct.pack("<II", 4, self.fake_input))
        self.send(self.fake_input, 0, text_argument("press") + text_argument("testing"))
        self.wait()
        # Apps see a new keyboard and pointer, and miss what comes before they've taken them up.
        time.sleep(0.15)

    def new_id(self):
        self.next_id += 1
        return self.next_id - 1

    def send(self, target, request, arguments):
        self.socket.sendall(struct.pack("<II", target, (8 + len(arguments)) << 16 | request) + arguments)

    def wait(self):
        """Waits until KWin has handled every request; returns the globals it named meanwhile."""
        callback = self.new_id()
        self.send(DISPLAY, 0, struct.pack("<I", callback))
        names = {}
        while True:
            while len(self.received) >= 8:
                source, header = struct.unpack_from("<II", self.received)
                size, event = header >> 16, header & 0xFFFF
                if len(self.received) < size:
                    break
                body, self.received = self.received[8:size], self.received[size:]
                if source == callback:
                    return names
                if source == DISPLAY and event == 0:
                    sys.exit(f"press: KWin refused: {body[12:].decode(errors='replace')}")
                if source == REGISTRY and event == 0:
                    name, length = struct.unpack_from("<II", body)
                    names[body[8 : 7 + length].decode()] = name
            data = self.socket.recv(65536)
            if not data:
                sys.exit("press: KWin closed the connection")
            self.received += data

    def press(self, *codes):
        for code in codes:
            self.send(self.fake_input, 10, struct.pack("<II", code, 1))
        for code in reversed(codes):
            self.send(self.fake_input, 10, struct.pack("<II", code, 0))
        self.wait()
        # Lets the app handle each key before the next.
        time.sleep(0.05)

    def move(self, x, y):
        self.send(self.fake_input, 9, struct.pack("<ii", int(x * 256), int(y * 256)))
        self.wait()

    def click(self):
        for state in (1, 0):
            self.send(self.fake_input, 2, struct.pack("<II", LEFT_BUTTON, state))
            self.wait()
            # As long as a finger takes: Qt drops a release that comes with its press.
            time.sleep(0.05)


def codes(name):
    *held, key = name.lower().split("+")
    try:
        return [MODIFIERS[modifier] for modifier in held] + [KEYS[key]]
    except KeyError as unknown:
        sys.exit(f"press: unknown key {unknown} in {name}")


def character_codes(character):
    if character == " ":
        return codes("space")
    if character in SHIFTED:
        return codes("shift+" + SHIFTED[character])
    return codes("shift+" + character.lower() if character.isupper() else character)


def main():
    keyboard = FakeInput()
    arguments = iter(sys.argv[1:])
    for argument in arguments:
        if argument == "--text":
            for character in next(arguments, ""):
                keyboard.press(*character_codes(character))
        elif argument == "--move":
            keyboard.move(*map(float, next(arguments, "0,0").split(",")))
        elif argument == "--click":
            keyboard.click()
        else:
            keyboard.press(*codes(argument))


main()
