"""Package a native, tested release binary and its SHA-256 checksum."""
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import zipfile


def main():
    target = sys.argv[1]
    windows = target.endswith("-windows-msvc")
    name = "agent-sbx.exe" if windows else "agent-sbx"
    binary = Path("target", target, "release", name).resolve()
    version = subprocess.check_output([str(binary), "--version"], text=True).strip()
    if not version.startswith("agent-sbx "):
        raise SystemExit(f"Unexpected version output: {version}")
    if os.environ.get("GITHUB_REF_TYPE") == "tag":
        expected = "agent-sbx " + os.environ["GITHUB_REF_NAME"].removeprefix("v")
        if version != expected:
            raise SystemExit(f"Version mismatch: {version!r} != {expected!r}")

    license_file = Path("LICENSE").resolve()
    license_bytes = license_file.read_bytes()
    dist = Path("dist")
    dist.mkdir(exist_ok=True)
    archive = dist / f"agent-sbx-{target}{'.zip' if windows else '.tar.gz'}"
    if windows:
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as out:
            out.write(binary, name)
            out.write(license_file, "LICENSE")
    else:
        with tarfile.open(archive, "w:gz") as out:
            info = out.gettarinfo(str(binary), arcname=name)
            info.mode = 0o755
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            with binary.open("rb") as stream:
                out.addfile(info, stream)
            license_info = out.gettarinfo(str(license_file), arcname="LICENSE")
            license_info.mode = 0o644
            license_info.uid = license_info.gid = 0
            license_info.uname = license_info.gname = ""
            with license_file.open("rb") as stream:
                out.addfile(license_info, stream)

    # Smoke-test the packaged executable, rather than only the build output.
    with tempfile.TemporaryDirectory() as tmp:
        executable = Path(tmp) / name
        if windows:
            with zipfile.ZipFile(archive) as source:
                executable.write_bytes(source.read(name))
                if source.read("LICENSE") != license_bytes:
                    raise SystemExit("Packaged license does not match source")
        else:
            with tarfile.open(archive) as source:
                with source.extractfile("LICENSE") as stream:
                    if stream.read() != license_bytes:
                        raise SystemExit("Packaged license does not match source")
                member = source.getmember(name)
                if not member.isfile() or not member.mode & 0o111:
                    raise SystemExit("Archive does not contain an executable file")
                with source.extractfile(member) as stream:
                    executable.write_bytes(stream.read())
            executable.chmod(member.mode)
        if subprocess.check_output([str(executable), "--version"], text=True).strip() != version:
            raise SystemExit("Packaged binary failed version check")

    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_name(archive.name + ".sha256").write_text(
        f"{digest}  {archive.name}\n", encoding="ascii", newline="\n"
    )
    print(f"{version}: {archive} ({digest})")


if __name__ == "__main__":
    main()
