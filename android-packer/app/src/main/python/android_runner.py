"""In-process Chaquopy driver executing tools/prepare.py + NativePacker JNI calls."""

import json
import os
import runpy
import shutil
import sys
from pathlib import Path

from java import jclass

# Importing the package extracts the tools for filesystem access by the pipeline.
import bfe_tools

_TOOLS_DIR = Path(bfe_tools.__file__).resolve().parent
if str(_TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(_TOOLS_DIR))

_NATIVE_CLASS = None


def _native():
    global _NATIVE_CLASS
    if _NATIVE_CLASS is None:
        _NATIVE_CLASS = jclass("com.battlefront.eternal.packer.NativePacker")
    return _NATIVE_CLASS


def _evict_bfe_tool_modules():
    tool_names = {
        p.stem for p in _TOOLS_DIR.glob("*.py") if p.stem != "android_runner"
    }
    for mod in list(sys.modules):
        if mod in tool_names:
            del sys.modules[mod]


def _install_android_hooks():
    import zero_family
    import upscale_hud

    zero_family.script_tool = lambda: Path("/system/bin/sh")

    def _call_script(args_list):
        al = jclass("java.util.ArrayList")()
        for item in args_list:
            al.add(str(item))
        return str(_native().runScriptToolList(al))

    def _read_script_globals(archive, script_name, names, tool=None):
        values = json.loads(_call_script(["globals", str(archive), str(script_name), *map(str, names)]))
        if not isinstance(values, dict):
            raise ValueError(f"bfe-script globals for {script_name} did not return object")
        return values

    def _read_addon_listing(addme_script, tool=None):
        listing = json.loads(_call_script(["addon", str(addme_script)]))
        if not isinstance(listing, dict) or not isinstance(listing.get("lists"), dict):
            raise ValueError(f"bfe-script addon for {addme_script} did not return lists")
        return listing

    def _read_mission_manifest(mission_archive, script_name, tool=None):
        raw = _call_script(["manifest", str(mission_archive), str(script_name)])
        return zero_family.preparation_manifest(json.loads(raw), script_name)

    zero_family.read_script_globals = _read_script_globals
    zero_family.read_addon_listing = _read_addon_listing
    zero_family.read_mission_manifest = _read_mission_manifest

    def _upscale_convert(common, scale=4):
        _native().nativeUpscaleHud(str(common), int(scale))
        manifest_path = Path(common) / "raster-hud" / "manifest.json"
        return json.loads(manifest_path.read_text(encoding="utf-8"))

    upscale_hud.convert = _upscale_convert


class _LineForwarder:
    def __init__(self, on_line):
        self._buf = ""
        self._on_line = on_line

    def write(self, text):
        if not text:
            return 0
        self._buf += text
        while "\n" in self._buf:
            line, self._buf = self._buf.split("\n", 1)
            self._on_line(line)
        return len(text)

    def flush(self):
        if self._buf:
            self._on_line(self._buf)
            self._buf = ""


def _run_tool_in_process(tools_dir, script_name, args, env_overrides, handle_line):
    old_argv = sys.argv
    old_env = os.environ.copy()
    old_cwd = os.getcwd()
    old_out, old_err = sys.stdout, sys.stderr

    stream = _LineForwarder(handle_line)
    sys.stdout = stream
    sys.stderr = stream
    try:
        if env_overrides:
            for k, v in env_overrides.items():
                os.environ[str(k)] = str(v)
        os.chdir(str(tools_dir.parent))
        sys.argv = [str(tools_dir / script_name), *map(str, args)]
        _evict_bfe_tool_modules()
        _install_android_hooks()
        rc = 0
        try:
            if script_name == "upscale_hud.py":
                common = str(Path("public/common"))
                scale = 4
                it = iter(args)
                for tok in it:
                    if tok == "--common":
                        common = str(next(it, common))
                    elif tok == "--scale":
                        scale = int(next(it, scale))
                count = int(_native().nativeUpscaleHud(str(common), scale))
                handle_line(f"  raster HUD: {count} lossless WebP atlases at {scale}x")
            else:
                # Chaquopy's path hook treats even individual script paths as import locations.
                runpy.run_module(Path(script_name).stem, run_name="__main__", alter_sys=True)
        except SystemExit as exc:
            code = exc.code
            if code is None:
                rc = 0
            elif isinstance(code, int):
                rc = code
            else:
                handle_line(str(code))
                rc = 1
        except Exception as exc:  # noqa: BLE001
            import traceback

            for tb_line in traceback.format_exc().splitlines():
                handle_line(tb_line)
            rc = 1
        return rc
    finally:
        stream.flush()
        sys.stdout = old_out
        sys.stderr = old_err
        os.chdir(old_cwd)
        os.environ.clear()
        os.environ.update(old_env)
        sys.argv = old_argv


def run_prepare_for_family(family, game_dir, content_dir, callback):
    """Runs prepare.py --jobs 1 --no-enhanced-sound in-process for `family`."""
    content_path = Path(content_dir)
    content_path.mkdir(parents=True, exist_ok=True)

    step_weights = {}
    step_prog = {}
    total_weight = 1.0
    error_msg = None

    def handle_line(line):
        nonlocal total_weight, error_msg
        if line.startswith("@@"):
            try:
                ev = json.loads(line[2:])
            except ValueError:
                return
            kind = ev.get("event")
            if kind == "plan":
                step_weights.clear()
                wsum = 0.0
                for s in ev.get("steps") or []:
                    if s.get("available", True) and s.get("key") and s.get("weight") is not None:
                        w = max(0.1, float(s["weight"]))
                        step_weights[s["key"]] = w
                        wsum += w
                if wsum > 0.0:
                    total_weight = wsum
            elif kind == "step":
                key = ev.get("key") or ""
                label = ev.get("label") or key
                status = ev.get("status") or ""
                if status in ("done", "left-out", "off", "unavailable"):
                    frac = 1.0
                elif status == "running":
                    frac = max(0.0, min(1.0, float(ev.get("progress") or 0.0)))
                else:
                    frac = 0.0
                if key:
                    step_prog[key] = frac
                done_w = sum(w * step_prog.get(k, 0.0) for k, w in step_weights.items())
                pct = max(0.0, min(1.0, done_w / total_weight))
                callback.onPrepareProgress(str(family), str(label), str(status), float(pct))
            elif kind == "error":
                error_msg = ev.get("message") or "Preparation error"
            elif kind == "finished":
                failed = ev.get("failed") or []
                if failed:
                    failures = ev.get("failures") or []
                    reason = None
                    if failures and isinstance(failures[0], dict):
                        reason = failures[0].get("reason") or failures[0].get("error")
                    error_msg = reason or f"Failed steps: {', '.join(map(str, failed))}"
        elif line.strip():
            callback.onLog(f"[{family}] {line}")

    old_argv = sys.argv
    old_env = os.environ.copy()
    old_cwd = os.getcwd()
    old_out, old_err = sys.stdout, sys.stderr

    env_base = {
        "BFE_FAMILY": family,
        "BFE_GAME_DIR": game_dir,
        "BFE_CONTENT_DIR": str(content_path),
        "BFE_PACKER_TOOL": "android-in-process",
        "BFE_ALLOW_PCM_FALLBACK": "1",
        "BFE_SCRIPT_TOOL": "/system/bin/sh",
        "PYTHONDONTWRITEBYTECODE": "1",
    }

    stream = _LineForwarder(handle_line)
    sys.stdout = stream
    sys.stderr = stream
    try:
        os.environ.update(env_base)
        os.chdir(str(_TOOLS_DIR.parent))
        sys.argv = [
            str(_TOOLS_DIR / "prepare.py"),
            "--jobs",
            "1",
            "--no-enhanced-sound",
            "--no-compressed-textures",
        ]
        _evict_bfe_tool_modules()
        _install_android_hooks()
        import prepare
        from collections import deque

        def patched_run_tool(script, *args, prefix="", env=None):
            if callback.isCancelled():
                raise RuntimeError("Packaging was interrupted")
            tail = deque(maxlen=12)
            item = getattr(prepare.STEP, "item", None)
            merged_env = dict(os.environ if env is None else env)
            if item:
                merged_env["BFE_STEP_PROGRESS"] = "1"
            handle_line(f"{prefix}$ {script} " + " ".join(map(str, args)))

            def child_line(raw_line):
                part = prepare.progress_of(raw_line) if item else None
                if part is not None:
                    prepare.emit(
                        "step",
                        key=item[0],
                        label=item[2],
                        phase=item[1],
                        weight=item[3],
                        status="running",
                        progress=round(part, 3),
                    )
                    return
                handle_line(prefix + raw_line.rstrip("\n"))
                if raw_line.strip():
                    tail.append(raw_line.strip())

            rc = _run_tool_in_process(_TOOLS_DIR, script, args, merged_env, child_line)
            return prepare.Ran(rc == 0, tail, rc)

        prepare.run_tool = patched_run_tool
        rc = prepare.main()
        if rc != 0:
            raise RuntimeError(error_msg or f"prepare.py exited with code {rc}")
        if error_msg:
            raise RuntimeError(error_msg)
    finally:
        stream.flush()
        sys.stdout = old_out
        sys.stderr = old_err
        os.chdir(old_cwd)
        os.environ.clear()
        os.environ.update(old_env)
        sys.argv = old_argv


def build_pack(swbf1_raw, swbf2_raw, staging_root, out_path, callback):
    """Detects SWBF1/SWBF2 installs, runs prepare.py, exports `.bfepack`, and cleans staging."""
    staging = Path(staging_root)
    if callback.isCancelled():
        raise RuntimeError("Packaging was interrupted")
    if staging.exists():
        shutil.rmtree(staging, ignore_errors=True)
    staging.mkdir(parents=True, exist_ok=True)

    swbf1_prep = ""
    swbf2_prep = ""
    try:
        jobs = []
        if swbf1_raw and swbf1_raw.strip():
            det1 = json.loads(str(_native().nativeDetectGame(swbf1_raw.strip())))
            if det1.get("error"):
                raise RuntimeError(det1["error"])
            if det1.get("family") != "swbf1":
                raise RuntimeError(f"Detected {det1.get('family')} in the SWBF1 folder instead of SWBF1 (2004)")
            jobs.append(("swbf1", det1["gameDir"], str(staging / "swbf1")))
        if swbf2_raw and swbf2_raw.strip():
            det2 = json.loads(str(_native().nativeDetectGame(swbf2_raw.strip())))
            if det2.get("error"):
                raise RuntimeError(det2["error"])
            if det2.get("family") != "swbf2":
                raise RuntimeError(f"Detected {det2.get('family')} in the SWBF2 folder instead of SWBF2 (2005)")
            jobs.append(("swbf2", det2["gameDir"], str(staging / "swbf2" / ".content")))
        if not jobs:
            raise RuntimeError("Select at least one source game folder.")

        for fam, gdir, cdir in jobs:
            callback.onLog(f"Preparing {fam}: {gdir} -> {cdir}")
            run_prepare_for_family(fam, gdir, cdir, callback)
            if fam == "swbf1":
                swbf1_prep = cdir
            else:
                swbf2_prep = cdir

        if callback.isCancelled():
            raise RuntimeError("Packaging was interrupted")
        callback.onLog(f"Packing .bfepack -> {out_path}")
        summary_json = str(
            _native().nativeExportPack(
                swbf1_prep or None,
                swbf2_prep or None,
                str(out_path),
                str(_TOOLS_DIR),
                callback,
            )
        )
        return summary_json
    finally:
        shutil.rmtree(staging, ignore_errors=True)
