"""Build the incident detail IP index from two local ip2region source files.

Usage: python scripts/security/build-event-regions.py <directory-with-ipv4_source.txt-and-ipv6_source.txt>
Upstream: https://github.com/lionsoul2014/ip2region/tree/master/data
The matching license notice ships in public/ip2region-LICENSE.txt.
"""
import gzip
import ipaddress
import json
import struct
import sys
from pathlib import Path

OUTPUT = Path(__file__).resolve().parents[2] / "src/workbench/views/terminal/extreme-core/security"


def pack(source, version):
    # Each block contains ascending start addresses with an inclusive lower bound.
    # Store the location only. Merge adjacent ranges with identical locations.
    index = []
    blocks = bytearray()
    entries = []

    def flush():
        index.append((bytes.fromhex(entries[0][0]), len(blocks)))
        raw = json.dumps(entries, ensure_ascii=False, separators=(",", ":")).encode()
        blocks.extend(gzip.compress(raw, compresslevel=7, mtime=0))
        entries.clear()

    address = ipaddress.IPv4Address if version == 4 else ipaddress.IPv6Address
    last = -1
    previous = None
    with source.open(encoding="utf-8") as file:
        for line in file:
            start, end, country, province, city, _, code = line.strip().split("|")
            lo, hi = address(start), address(end)
            if int(lo) <= last or hi < lo:
                raise ValueError(line)
            if last + 1 < int(lo):
                entries.append([address(last + 1).packed.hex(), ""])
                previous = ""
            last = int(hi)
            place = "" if country in ("Reserved", "0") else "|".join((code, country, province, city))
            if previous == place:
                continue
            if len(entries) >= 4096:
                flush()
            entries.append([lo.packed.hex(), place])
            previous = place
    if last != (1 << (32 if version == 4 else 128)) - 1:
        raise ValueError("Incomplete IP data")
    if entries:
        flush()
    with (OUTPUT / f"event-ipv{version}.bin").open("wb") as out:
        out.write(struct.pack(">I", len(index)))
        for start, offset in index:
            out.write(start + struct.pack(">I", offset))
        out.write(blocks)
    print(version, len(index), len(blocks))


if __name__ == "__main__":
    for family in (4, 6):
        pack(Path(sys.argv[1]) / f"ipv{family}_source.txt", family)

