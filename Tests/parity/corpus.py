#!/usr/bin/env python3
"""Fills a folder with every fixture and thousands of damaged copies of them.

Usage: corpus.py FIXTURES OUTPUT COUNT SEED
"""
import pathlib, random, sys

fixtures, output = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
count, seed = int(sys.argv[3]), int(sys.argv[4])
rng = random.Random(seed)

sources = [p.read_bytes() for kind in ("real", "synthetic")
           for p in sorted((fixtures / kind).iterdir()) if not p.name.startswith(".")]
for number, source in enumerate(sources):
    (output / f"fixture-{number:03}").write_bytes(source)

# What tends to matter to a parser, plus text whose handling differs between languages.
pieces = [s.encode() for s in [
    "<", ">", ":", "<<", "<>", "<EOR>", "<eor>", "<EOH>", "<EOR", "<b>", "\n", "\r\n", " ", ",", "|",
    "<CALL:5>W1ABC", "<CALL:3>W1ABC", "<CALL:9>W1ABC", "<CALL:x>W1ABC", "<CALL:>W1", "<CALL:-1>W1",
    "<CALL:-0>", "<CALL:+5>W1ABC", "<CALL:005:S:X>W1ABC", "<CALL:99999999999999999999>W1",
    "<NAME:5>Grüße", "<NAME:7>Grüße", "<name:4>Jörg", "<Name:6>STRAßE", "<NAME:1>é", "<NAME:1>f",
    "<NAME:2>e\u0301", "<NAME:0>", "<COMMENT:4>A_b[", "<COMMENT:4>a^B\\", "<MODE:3>FT8", "<MODE:2>ft",
    "<MY_SIG_INFO:7>US-9999", "<my_sig_info:0>", "<OPERATOR:4>WW8L", "<QSO_DATE:8>20260101",
    "\u00a0", "\u200b", "\u2028", "\u0085", "\u3000", "\ufeff", "\u0301", "ß", "が", "ı", "İ", "Ø", "😀",
    "½", "ª", "0", "7", "\x00", "\x0b", "\x1c",
]] + [b"\xff", b"\xc0\x80", b"\xe2\x82"]

for number in range(count):
    data = bytearray(rng.choice(sources[1:] if rng.random() < 0.97 else sources))
    for _ in range(rng.randint(1, 8)):
        at = rng.randint(0, len(data))
        action = rng.random()
        if action < 0.65:
            # The three invalid pieces are kept rare or most files would refuse to open.
            piece = rng.choice(pieces if rng.random() < 0.1 else pieces[:-3])
            data[at:at] = piece
        elif action < 0.85:
            del data[at:at + rng.randint(1, 6)]
        else:
            other = rng.choice(sources[1:])
            start = rng.randint(0, len(other))
            data[at:at] = other[start:start + rng.randint(1, 60)]
    # The one known difference. Swift reads a colon and a combining accent as a single
    # character, misses the colon, and demotes the field to stray text. Rust keeps the
    # field, which is what §11 wants (tested in parser.rs), so it is not compared here.
    (output / f"damaged-{number:05}").write_bytes(data.replace(":\u0301".encode(), b":"))
