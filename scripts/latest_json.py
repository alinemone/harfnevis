"""Prints latest.json, which the desktop app reads to find updates: latest_json.py <owner/repo> <tag> <folder of .sig files>"""
import json
import sys
from pathlib import Path

repo, tag, folder = sys.argv[1:4]
ENDS = {
    "_x64-setup.exe": ["windows-x86_64"],
    "_x64_en-US.msi": ["windows-x86_64-msi"],
    "_amd64.AppImage": ["linux-x86_64"],
    "_aarch64.AppImage": ["linux-aarch64"],
    "_amd64.deb": ["linux-x86_64-deb"],
    "_arm64.deb": ["linux-aarch64-deb"],
    ".x86_64.rpm": ["linux-x86_64-rpm"],
    ".aarch64.rpm": ["linux-aarch64-rpm"],
    ".app.tar.gz": ["darwin-aarch64", "darwin-x86_64"],
}
platforms = {}
for sig in Path(folder).glob("*.sig"):
    name = sig.name.removesuffix(".sig")
    for end, targets in ENDS.items():
        if name.endswith(end):
            for t in targets:
                platforms[t] = {"signature": sig.read_text().strip(), "url": f"https://github.com/{repo}/releases/download/{tag}/{name}"}
missing = {t for ts in ENDS.values() for t in ts} - platforms.keys()
if not platforms:
    sys.exit("no signed updates")
if missing:
    print(f"no signed update for: {', '.join(sorted(missing))}", file=sys.stderr)
print(json.dumps({"version": tag.removeprefix("v"), "platforms": platforms}, indent=1))
