"""Create an isolated developer sample from a reviewed owner-supplied source.

The original launcher is used without local Git, autocommit, services or
module hooks. Never update or clean an existing workspace here.
"""
import contextlib
import hashlib
import io
import json
from pathlib import Path
import runpy
import sys


def verify(root, catalog):
    entries = []
    for f in root.rglob("*"):
        if f.is_symlink() or getattr(f, "is_junction", lambda: False)():
            raise ValueError("Links are not allowed in the template")
        if f.is_dir():
            continue
        if not f.is_file() or f.stat().st_nlink != 1 or f.stat().st_size > 32 * 1024 * 1024:
            raise ValueError("Unexpected entry")
        entries.append([f.relative_to(root).as_posix(), hashlib.sha256(f.read_bytes()).hexdigest()])
    buf = json.dumps(sorted(entries), ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    if len(entries) != catalog["files"] or hashlib.sha256(buf).hexdigest() != catalog["tree"]:
        raise ValueError("Unrecognized kit release")


def main():
    if not sys.flags.isolated or not sys.flags.dont_write_bytecode or len(sys.argv) < 4:
        raise SystemExit("Use npm run preview:kit with --source and --new")
    source, dest = (Path(p).resolve() for p in sys.argv[1:3])
    if (dest.exists() or not dest.parent.is_dir() or dest.is_relative_to(source)
            or any(str(p).startswith(("//", "\\\\")) for p in (source, dest))):
        raise ValueError("A new local project directory is required")
    requested = sys.argv[3:]
    catalog = json.loads(Path(__file__).with_name("kit-source.json").read_text("utf8"))
    if len(requested) != len(set(requested)) or not set(requested) <= {m["id"] for m in catalog["modules"]}:
        raise ValueError("Check the requested modules")
    verify(source, catalog)
    # Reserve the destination atomically. The kit only accepts an empty folder.
    dest.mkdir(exist_ok=False)
    with contextlib.redirect_stdout(io.StringIO()):
        build = runpy.run_path(str(source / "tools" / "scaffold.py"))["scaffold"]
        result = build("AgentSoul Lab", str(dest), slug="agent-soul-lab", group="none", git=False)
        if result["kept_existing"] or result["unfilled_placeholders"]:
            raise ValueError("Incomplete project skeleton")
        installer = runpy.run_path(str(dest / "ops" / "module.py"))["install_many"]
        if installer(requested, no_hooks=True, overwrite=False) != 0:
            raise ValueError("Module import failed")
    project = json.loads((dest / "project.json").read_text("utf-8-sig"))
    registered = project["modules"]
    if set(registered) != set(requested) or (dest / ".git").exists():
        raise ValueError("Unexpected registration")
    placed = 0
    components = 0
    for m in catalog["modules"]:
        key = m["id"]
        if key not in registered:
            continue
        if m["hasHooks"] and registered[key].get("hooks") != "off":
            raise ValueError("Unexpected module hook")
        local = dest / "modules" / key
        spec = json.loads((local / "module.json").read_text("utf-8-sig"))
        for name in spec.get("files") or []:
            file = (local / name).resolve()
            if not file.is_relative_to(local) or not file.is_file():
                raise ValueError("Missing module file")
            components += 1
        if spec.get("root"):
            receipt = json.loads((local / "installed.json").read_text("utf-8-sig"))
            if receipt.get("conflicts") or set(receipt["files"]) != set(receipt["sha"]):
                raise ValueError("Incomplete module installation")
            for rel, expected in receipt["sha"].items():
                path = (dest / rel).resolve()
                if not path.is_relative_to(dest) or not path.is_file():
                    raise ValueError("Unexpected project path")
                actual = hashlib.sha256(path.read_bytes().replace(b"\r\n", b"\n")).hexdigest()
                if actual != expected:
                    raise ValueError("Installed file differs from the module receipt")
                placed += 1
    print(json.dumps({"ok": True, "count": len(registered), "moduleHooks": False,
                      "verifiedFiles": placed, "componentFiles": components,
                      "startedTask": False, "git": False}))


if __name__ == "__main__":
    main()
