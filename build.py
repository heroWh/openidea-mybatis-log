"""Build the local OpenIDEA package with Python 3.11+ and Rust wasm32-wasip2."""
from pathlib import Path
import hashlib
import io
import os
import shutil
import subprocess
import tarfile
import tomllib
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parent
os.chdir(ROOT)
SDK = Path("sdk/openidea-plugin")
ARCHIVE = "https://codeload.github.com/l0ng-ai/openidea/tar.gz/refs/tags/v0.1.64"
DIGEST = "2f21e77c30e7a33ef97c2463f3e9ca351161c3487daa14254c74d20a6cea9d35"


def prepare_sdk():
    if (SDK / "Cargo.toml").is_file():
        return
    with urllib.request.urlopen(ARCHIVE, timeout=120) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != DIGEST:
        raise ValueError("Unexpected OpenIDEA SDK archive")
    prefix = "openidea-0.1.64/sdk/rust/openidea-plugin/"
    with tarfile.open(fileobj=io.BytesIO(data)) as archive:
        for member in archive:
            if not member.name.startswith(prefix) or not member.isfile():
                continue
            rel = Path(member.name[len(prefix):])
            if rel.anchor or ".." in rel.parts:
                raise ValueError("Invalid SDK member")
            target = SDK / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            with archive.extractfile(member) as src, target.open("wb") as out:
                shutil.copyfileobj(src, out)


def build():
    prepare_sdk()
    target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
    # Do not embed the developer's local filesystem paths into public binaries.
    env = os.environ.copy()
    if 'CARGO_TARGET_WASM32_WASIP2_RUSTFLAGS' not in env:
        home = Path(os.environ.get('CARGO_HOME', Path.home() / '.cargo')).resolve()
        env.setdefault('CARGO_ENCODED_RUSTFLAGS', '\x1f'.join([
            f'--remap-path-prefix={home}=/cargo',
            f'--remap-path-prefix={ROOT}=/src',
            f'--remap-path-prefix={Path.home()}=/home/build',
        ]))
    subprocess.run(["cargo", "test", "--locked", "--target-dir", str(target)], check=True)
    subprocess.run(["cargo", "build", "--locked", "--release", "--target", "wasm32-wasip2",
                    "--target-dir", str(target)], check=True, env=env)
    manifest = tomllib.loads(Path("plugin.toml").read_text(encoding="utf8"))
    wasm = Path(manifest["wasm"])
    wasm.parent.mkdir(exist_ok=True)
    shutil.copyfile(target / "wasm32-wasip2/release/openidea_mybatis_log.wasm", wasm)
    if wasm.read_bytes()[:8] != b"\0asm\r\0\x01\0":
        raise ValueError("Expected a WebAssembly component")
    files = ["plugin.toml", wasm, manifest["icon"], manifest["description-file"],
             manifest["screenshots"][0]["path"], "LICENSE", "NOTICE",
             "web/index.html", "web/style.css", "web/main.js"]
    package = Path(f"{manifest['id']}-{manifest['version']}.oiplugin")
    with zipfile.ZipFile(package, "w", zipfile.ZIP_DEFLATED) as archive:
        for file in files:
            archive.write(file)
    with zipfile.ZipFile(package) as archive:
        if archive.testzip() is not None:
            raise ValueError("Package verification failed")
    print(package.resolve())


if __name__ == "__main__":
    build()

