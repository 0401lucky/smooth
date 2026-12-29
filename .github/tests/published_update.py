"""Prepare trusted input for the *manual* GitHub-hosted Windows upgrade test. Does not publish anything."""
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import urllib.request
import zipfile

REPO = "0401lucky/smooth"
ROOT = f"https://github.com/{REPO}/releases"
# This is the exact standalone EXE shipped before attestations were introduced.
V051 = "8b0d8abde92be0fd67ed124e21df144af6158fe2ee8b264d14cd56b896ca94c6"
MAX = 64 << 20


def gh(*args):
    return subprocess.check_output(["gh", *args], timeout=60)


def read_api(path):
    return json.loads(gh("api", f"repos/{REPO}/{path}"))


def stable(tag):
    if not re.fullmatch(r"v(?:0|[1-9][0-9]{0,9})(?:\.(?:0|[1-9][0-9]{0,9})){2}", tag):
        raise ValueError("Expected a stable vX.Y.Z tag")
    ver = tuple(map(int, tag[1:].split(".")))
    if max(ver) > 2**32 - 1:
        raise ValueError("Version component outside the updater range")
    return ver


def asset(release, tag, name):
    if release["tag_name"] != tag or release["draft"] or release["prerelease"] or release["html_url"] != f"{ROOT}/tag/{tag}":
        raise ValueError("Not the requested public stable release")
    matches = [a for a in release["assets"] if a["name"] == name]
    if len(matches) != 1:
        raise ValueError("Expected exactly one " + name)
    a = matches[0]
    if (a["state"] != "uploaded" or not 0 < a["size"] <= MAX or not re.fullmatch("sha256:[0-9a-f]{64}", a["digest"])
            or a["browser_download_url"] != f"{ROOT}/download/{tag}/{name}"):
        raise ValueError("Invalid release asset metadata")
    # Deliberately anonymous: an asset that only the workflow token can open does not pass.
    with urllib.request.urlopen(a["browser_download_url"], timeout=40) as response:
        data = response.read(a["size"] + 1)
    if len(data) != a["size"] or "sha256:" + hashlib.sha256(data).hexdigest() != a["digest"]:
        raise ValueError("Public asset does not match its published bytes")
    return data


def verified_exe(out, release, tag):
    data = asset(release, tag, "smooth.exe")
    exe = out / f"Smooth-{tag}.exe"
    exe.write_bytes(data)
    sha = hashlib.sha256(data).hexdigest()
    if tag == "v0.5.1":
        if sha != V051:
            raise ValueError("Pre-attestation source EXE does not match its originally published hash")
    else:
        verify(exe, tag)
    return exe, sha


def verify(path, tag):
    commit = read_api(f"commits/tags/{tag}")["sha"]
    if not re.fullmatch("[0-9a-f]{40}", commit):
        raise ValueError("Could not resolve the release tag to a commit")
    subprocess.run(["gh", "attestation", "verify", str(path), "--repo", REPO, "--signer-workflow",
                    f"{REPO}/.github/workflows/release.yml", "--source-digest", commit,
                    "--deny-self-hosted-runners"], check=True, timeout=60)


def prepare():
    if (os.getenv("GITHUB_REPOSITORY") != REPO or os.getenv("GITHUB_REF") != "refs/heads/main" or
            os.getenv("GITHUB_EVENT_NAME") != "workflow_dispatch" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted"):
        raise RuntimeError("Manual test on the public fork's hosted main workflow only")
    old, new = os.environ["FROM_TAG"], os.environ["TO_TAG"]
    if stable(old) >= stable(new) or stable(old) < (0, 5, 1) or stable(new) < (0, 6, 0):
        raise ValueError("Expected an older source tag and an attestable target")
    folder = Path(os.environ["RUNNER_TEMP"]) / "published-smooth-upgrade"
    folder.mkdir()
    _, old_sha = verified_exe(folder, read_api(f"releases/tags/{old}"), old)
    latest = read_api("releases/latest")  # asset() below requires requested target to actually be Latest.
    if sorted(a["name"] for a in latest["assets"]) != ["SHA256SUMS.txt", "smooth-x64.zip", "smooth.exe"]:
        raise ValueError("Expected this fork's three x64 release assets")
    exe, new_sha = verified_exe(folder, latest, new)
    archive = folder / "smooth-x64.zip"
    archive.write_bytes(asset(latest, new, archive.name))
    zip_sha = hashlib.sha256(archive.read_bytes()).hexdigest()
    if asset(latest, new, "SHA256SUMS.txt") != f"{new_sha}  smooth.exe\n{zip_sha}  smooth-x64.zip\n".encode("ascii"):
        raise ValueError("Published checksums differ")
    verify(archive, new)
    with zipfile.ZipFile(io.BytesIO(archive.read_bytes())) as z:
        if z.namelist() != ["smooth.exe"] or z.getinfo("smooth.exe").file_size != exe.stat().st_size or z.read("smooth.exe") != exe.read_bytes():
            raise ValueError("ZIP does not contain the standalone executable exactly")
    print(f"Verified public {old} -> {new}: EXE {new_sha} ({exe.stat().st_size} B); ZIP {zip_sha} ({archive.stat().st_size} B)")
    # Accessible names of the actual published v0.6.3 controls, not values read
    # from the candidate's translations. JSON (ASCII escapes) works with Windows PowerShell 5.
    zh = {"about": "关于", "check": ["立即检查", "重新检查"], "install": "立即更新",
          "detail": f"查看更新内容, 版本 {old[1:]}, Smooth {new[1:]} 已就绪"}
    en = {"about": "About", "check": ["Look for a new one", "Look again"], "install": "Update now",
          "detail": f"See what is new, Version {old[1:]}, Smooth {new[1:]} is here"}
    (folder / "fixture.json").write_text(json.dumps(dict(
        old=old[1:], new=new[1:], old_sha=old_sha, new_sha=new_sha, zh=zh, en=en)), encoding="ascii")


if __name__ == "__main__":
    prepare()
