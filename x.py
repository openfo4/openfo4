#!/usr/bin/python3

import argparse
import os
import shutil
import subprocess
import stat
import tempfile

import hashlib
import tarfile
import pathlib 
import zipfile

import urllib.request
from pathlib import Path
from urllib.parse import urlparse

# 755 permissions
RWX_PERMS = stat.S_IRUSR | stat.S_IWUSR | stat.S_IXUSR | stat.S_IRGRP | stat.S_IXGRP | stat.S_IROTH | stat.S_IXOTH

CARGO_ABOUT_VERSION = "0.9.3"

def main():
    args = parse_args()

    cwd = os.getcwd()
    print(f"executing in {cwd}")

    build_dir = "build/staging"
    os.makedirs(build_dir, exist_ok=True)
    
    tmpdir = "build/tmp"
    os.makedirs(tmpdir, exist_ok=True)

    rustflags = []
    features = []

    if args.embed_shaders:
        rustflags.append("openfo4_embed_shaders")

    if args.tracy:
        features.append("tracy")

    cargo_build("openfo4_client", rustflags, features)
    shutil.copyfile(with_exe_suffix("target/release/openfo4_client"), build_dir + with_exe_suffix("/openfo4_client"))
    os.chmod(build_dir + with_exe_suffix("/openfo4_client"), RWX_PERMS)

    generate_licenses(build_dir, tmpdir)
    shutil.copyfile("LICENSE", f"{build_dir}/LICENSE")

    # Licenses for rustc std and dependencies:
    # https://github.com/rust-lang/rust/issues/67014#issuecomment-3066977642
    rustc_licenses = run_command(["rustc", "--print", "sysroot"]).strip() + "/share/doc/rust/COPYRIGHT-library.html"
    shutil.copyfile(rustc_licenses, f"{build_dir}/THIRDPARTYLICENSES_rust.html")

    if args.bundle_ffmpeg:
        download_ffmpeg(build_dir, tmpdir)

    if os.name == "nt":
        archive_format = "zip"
        archive_name = "openfo4-x86_64-windows"
    else:
        archive_format = "gztar"
        archive_name = "openfo4-x86_64-linux"

    shutil.make_archive(f"build/{archive_name}", archive_format, build_dir)

def run_command(args, cwd=None, env=None):
    cmd = " ".join(args)
    print(f"running {cmd}")

    if env is not None:
        env = {**os.environ, **env}

    output = subprocess.run(args, cwd=cwd, env=env, stdout=subprocess.PIPE)
    if output.returncode != 0:
        print(f"command {cmd} exited with failure status code")
        exit(output.returncode)

    return output.stdout.decode()


def with_exe_suffix(s: str) -> str:
    if os.name == "nt":
        return s + ".exe"
    else:
        return s


def cargo_build(bin: str, rustflags: [str] = None, features: [str] = None):
    args = ["cargo", "build", "--release", "--bin", bin]

    env = None
    if rustflags is not None:
        flags = ""
        for flag in rustflags:
            flags += f"--cfg {flag}"
        env = { "RUSTFLAGS": flags }
    
    if features is not None:
        args.append("--no-default-features")

        if len(features) > 0:
            featuresJoined = ",".join(features)
            args.append(f"--features={featuresJoined}")

    run_command(args, env=env)


def download_ffmpeg(build_dir, tmpdir):
    # Windows
    if os.name == "nt":
        url = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-n9.1-latest-win64-lgpl-9.1.zip"
        hash = "d5840902d6397a837e52894295dbc0b69e9d64fa5a16a6fcddef530d557002ef"
    else:
        url = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-n9.1-latest-linux64-lgpl-9.1.tar.xz"
        hash = "f18455ac2b5c8eefafd7ebbef13dde0daf9235f81581bb2a68cc1fdd33d93d9a"

    file = download_file(tmpdir, url, hash)

    if os.name == "nt":
        with zipfile.ZipFile(file) as archive:
            ffmpeg = archive.open('ffmpeg-n9.1-latest-win64-lgpl-9.1/bin/ffmpeg.exe')
            license = archive.open('ffmpeg-n9.1-latest-win64-lgpl-9.1/LICENSE.txt')

            with open(build_dir + "/ffmpeg.exe", 'wb') as f:
                f.write(ffmpeg.read())
            
            with open(build_dir + "/THIRDPARTYLICENSES_ffmpeg.txt", 'wb') as f:
                f.write(license.read())

    else:
        with tarfile.open(file) as archive:
            ffmpeg = archive.extractfile('ffmpeg-n9.1-latest-linux64-lgpl-9.1/bin/ffmpeg')
            license = archive.extractfile('ffmpeg-n9.1-latest-linux64-lgpl-9.1/LICENSE.txt')

            with open(build_dir + "/ffmpeg", 'wb') as f:
                f.write(ffmpeg.read())
            
            with open(build_dir + "/THIRDPARTYLICENSES_ffmpeg.txt", 'wb') as f:
                f.write(license.read())


    # Make ffmpeg[.exe] executable, sometimes the downloaded file is not.
    os.chmod(build_dir + with_exe_suffix("/ffmpeg"), RWX_PERMS)


def download_file(tmpdir, url, hash):
    name = os.path.basename(urlparse(url).path)
    file = tmpdir + f"/{name}"

    # File already exists
    if Path(file).is_file():
        return file

    print(f"downloading {url}")

    urllib.request.urlretrieve(url, file)

    with open(file, 'rb') as f:
        is_hash = hashlib.file_digest(f, 'sha256').hexdigest()
        assert is_hash == hash, f"hash of downloaded file {url} incorrect: expected hash {hash}, found {is_hash}"

    return file


def build_archive(dir, target):
    print(f"building archive {target}")

    if os.name == "nt":
        pass
    else:
        with tarfile.open(target, 'w:gz') as archive:
            archive.add(dir, arcname='')


def generate_licenses(build_dir, tmpdir):
    cargo_about_bin = tmpdir + with_exe_suffix("/bin/cargo-about")

    if not Path(cargo_about_bin).is_file():
        print("installing cargo-about")
        run_command(["cargo", "install", "--root", tmpdir, "--features", "cli", "--locked", "--version", f"={CARGO_ABOUT_VERSION}", "cargo-about"])

    run_command([cargo_about_bin, "generate", "about.hbs", "--output-file", f"{build_dir}/THIRDPARTYLICENSES"])


def parse_args():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--tracy", help="Enable tracy profiler integration", action=argparse.BooleanOptionalAction, default=False)
    parser.add_argument("--embed-shaders", help="Embed shaders into the binary and disable runtime shader loading", action=argparse.BooleanOptionalAction, default=True)
    parser.add_argument("--bundle-ffmpeg", help="Bundle ffmpeg binary with the game", default=True)

    return parser.parse_args()


if __name__ == "__main__":
    main()
