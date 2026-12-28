#!/usr/bin/env python3
"""metal-layer.py ASSETS KIT PARTS.json STARTED.json: puts the Metal layer of ASSETS into an update of the whole system, before the kit
is packed: its files into KIT/layer and KIT/files, their hashes into PARTS.json. The folders are those the installer makes
(anathema-rootapply, "== metal"); links and manifests in /usr/local are only for Khronos' loader and stay out. STARTED.json (started-set.py): the installation has to have started with
these very files."""
import hashlib, importlib.util, json, os, plistlib, re, sys, tarfile

assets, kit, listed, started = sys.argv[1:]
spec = importlib.util.spec_from_file_location("started_set", os.path.join(os.path.dirname(os.path.abspath(__file__)), "started-set.py"))
S = importlib.util.module_from_spec(spec); spec.loader.exec_module(S)
bundle = os.path.join(assets, "AnathemaMetal.bundle")
marks = {plistlib.load(open(os.path.join(assets, d, "Contents/Info.plist"), "rb")).get("AnathemaMetalMark") for d in ("AnathemaMetal.bundle", "AnathemaAccel.kext")}
mark = marks.pop()
if marks or not re.fullmatch("[0-9a-f]{16}", mark or ""): sys.exit("metal-layer.py: the Metal layer and AnathemaAccel.kext are of two builds")
JOB, DIR = "Contents/Resources/Metal/", "/Library/Anathema/Vulkan" # the drivers' folder in the packages, and where it goes:
PLACE = f"/System/Library/Extensions/AnathemaMetal-{mark}.bundle/Contents/Resources/Vulkan"
PLIST = "net.summyt.anathema.metalshaders.plist"
files = {}

def write(at, data):
    os.makedirs(os.path.dirname(at), exist_ok=True)
    with open(at, "wb") as f: f.write(data)

def put(path, data, mode):
    files[path] = {"path": path, "sha256": hashlib.sha256(data).hexdigest(), "mode": mode}
    write(kit + "/layer" + path, data)

for name in ("anathema-vulkan-macos-x86_64.tar.gz", "anathema-nvk-macos-x86_64.tar.gz", "anathema-hasvk-macos-x86_64.tar.gz", "anathema-radv-macos-x86_64.tar.gz"):
    if not os.path.exists(os.path.join(assets, name)): continue
    with tarfile.open(os.path.join(assets, name)) as t:
        for e in t:
            old = os.path.normpath("/" + e.name)
            if e.isdir() or not old.startswith(DIR + "/") or old.startswith(DIR + "/bin/"): continue # bin: test programs, the installer leaves them out too
            path = PLACE + old[len(DIR):]
            if e.issym(): files[path] = {"path": path, "link": e.linkname}
            else:
                data = t.extractfile(e).read()
                if path.endswith(".json"): data = data.replace(f"{DIR}/".encode(), f"{PLACE}/".encode())
                put(path, data, e.mode & 0o755)
for d, _, names in os.walk(bundle):
    for n in names:
        at = os.path.join(d, n)
        r, data = os.path.relpath(at, bundle), open(at, "rb").read()
        if r == JOB + PLIST: job = data
        elif r.startswith(JOB): put(f"/Library/Anathema/Metal-{mark}/{n}", data, 0o755 if n == "metalshaders" else 0o644)
        else: put(f"/System/Library/Extensions/AnathemaMetal-{mark}.bundle/{r}", data, 0o755 if r.startswith("Contents/MacOS/") or r.endswith(".dylib") else 0o644)
if wrong := S.layer_wrong(json.load(open(started, encoding="utf-8")), files.values()): sys.exit("metal-layer.py: " + "\n  ".join(wrong[:20]))
parts = json.load(open(listed, encoding="utf-8"))
path = "/System/Library/LaunchDaemons/" + PLIST
# whoever updates from a version with a Metal layer has an older one: its hash is in the list already
before = next((f for f in parts["files"] if f["path"] == path), {})
old = before.get("old", [])
parts["files"] = [f for f in parts["files"] if f["path"] != path] + [{"path": path, **({"was": before["was"]} if "was" in before else {}), "old": old, "new": hashlib.sha256(job).hexdigest(), **({} if old else {"mode": 0o644})}]
write(kit + "/files" + path, job)
parts["layer"] = {"mark": mark, "files": [files[p] for p in sorted(files)]}
with open(listed, "w", encoding="utf-8") as f: json.dump(parts, f)
print(f"Metal layer {mark}: {len(files)} files")
