#!/usr/bin/env python3
"""Turn a pinned standalone CPython archive into a bfe-packer runtime ZIP."""

import argparse
import hashlib
from pathlib import Path, PurePosixPath
import runpy
import shutil
import tarfile
import zipfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"))
    parser.add_argument("output", type=Path)
    parser.add_argument("--archive", type=Path, help="Use an already downloaded tar.gz")
    args = parser.parse_args()

    pins = runpy.run_path(str(Path(__file__).with_name("fetch-toolchain.py")))
    url = pins["python_url"](args.target)
    artifact = args.archive or pins["download"](url, require_digest=True)
    with artifact.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != pins["SHA256"][url]:
            parser.error(f"SHA-256 does not match the pinned runtime: {artifact}")

    args.output.parent.mkdir(parents=True, exist_ok=True)
    staged = args.output.with_suffix(args.output.suffix + ".part")
    try:
        with tarfile.open(artifact) as source, zipfile.ZipFile(staged, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
            windows = args.target.endswith("windows-msvc")
            executable = "python.exe" if windows else "bin/python3"
            actual = "python/python.exe" if windows else "python/bin/" + source.getmember("python/bin/python3").linkname
            # Use one real launcher so extraction does not depend on symlink support.
            for member in source:
                if not member.isfile():
                    continue
                path = PurePosixPath(member.name).relative_to("python")
                name = executable if member.name == actual else path.as_posix()
                entry = zipfile.ZipInfo(name)
                entry.create_system = 3
                entry.external_attr = (0o100000 | (member.mode & 0o777)) << 16
                entry.compress_type = zipfile.ZIP_DEFLATED
                with source.extractfile(member) as incoming, bundle.open(entry, "w") as outgoing:
                    shutil.copyfileobj(incoming, outgoing)
            if executable not in bundle.namelist():
                parser.error(f"Runtime archive has no {executable}")
            for notice in sorted((pins["ROOT"] / "licenses").glob("python-standalone-*.txt")):
                bundle.write(notice, f"licenses/{notice.name}")
        staged.replace(args.output)
    finally:
        staged.unlink(missing_ok=True)


if __name__ == "__main__":
    main()
