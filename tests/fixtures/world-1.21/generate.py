"""Recreate a tiny artificial 1.21.4 world. No player data or game assets."""
import gzip
import struct
import zlib
from pathlib import Path

root = Path(__file__).parent
def string(s):
    return struct.pack(">H", len(s)) + s.encode("ascii")

def tag(kind, name, payload):
    return bytes([kind]) + string(name) + payload

def integer(name, value):
    return tag(3, name, struct.pack(">i", value))

def compound(name, data):
    return tag(10, name, data + b"\0")

version = integer("DataVersion", 4189)
data = version + integer("SpawnX", 8) + integer("SpawnZ", 8)
data += tag(8, "LevelName", string("Oak Hollow"))
data += compound("Version", tag(8, "Name", string("1.21.4")))
(root / "level.dat").write_bytes(gzip.compress(compound("", compound("Data", data)), mtime=0))

region = bytearray(8192)
for x, z, block in [(0,0,"grass_block"), (1,0,"stone"), (0,1,"sand"), (31,31,"grass_block")]:
    section = tag(1, "Y", b"\x04")
    palette = tag(9, "palette", struct.pack(">Bi", 10, 1) + tag(8, "Name", string("minecraft:" + block)) + b"\0")
    section += compound("block_states", palette)
    section += compound("biomes", tag(9, "palette", struct.pack(">Bi", 8, 1) + string("minecraft:plains")))
    sections = tag(9, "sections", struct.pack(">Bi", 10, 1) + section + b"\0")
    record = zlib.compress(compound("", version + integer("xPos", x) + integer("zPos", z) + integer("yPos", -4) + sections))
    struct.pack_into(">I", region, 4*(x+32*z), (len(region)//4096)*256+1)
    region.extend((struct.pack(">IB", len(record)+1, 2) + record).ljust(4096, b"\0"))
(root / "region").mkdir(exist_ok=True)
(root / "region/r.0.0.mca").write_bytes(region)
