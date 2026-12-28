"""Opt-in Windows QA; never installs/runs Terminal or exports Microsoft artwork.

    python .github/tests/terminal_release_art.py --download --harness PATH_TO_PLATFORM_TEST_EXE
    python .github/tests/terminal_release_art.py --bundles DIRECTORY --inspect-only
Only the three pinned Microsoft release bundles are read, each in a separate temp directory.
"""
import argparse
from hashlib import sha256
from io import BytesIO
import os
from pathlib import Path
import re
import subprocess
import tempfile
from urllib.request import urlopen
from zipfile import ZipFile

RELEASES = {
    '1.18.3181.0': '1c5b383f79e5e5535ab1adc8debf38e5aa4851450e6209fa25bfe81909b8e20d',
    '1.22.10352.0': 'fa08f1e5c41f7003bbe659444c6fe5e3f59f77730ab482db44dea8087c999225',
    '1.25.3551.0': 'c55eefd61f33dd4c5d76308de5894d38e117c75ea5f47837cfba760ff3b32854',
}
PNG = {
    32: 'fe0594fb68e2bb5d6bcd40e1e5f6548fc148b6a9de140de2db158fec649c868e',
    48: 'f9a2cac1098a1686222f127d28d023ca12817da9bdca16235afc1b8930b01439',
    64: 'f60a0625c378574cd32cc9ccb5723164b57d698d7bce2bb1c3be58013105cf95',
}
TEST = 'apps::package_icon::review_tests::pinned_terminal_release_matches_its_publisher_art_in_both_themes'
LIMIT = 64 * 1024 * 1024


def sample(version, args):
    name = f'Microsoft.WindowsTerminal_{version}_8wekyb3d8bbwe.msixbundle'
    url = f'https://github.com/microsoft/terminal/releases/download/v{version}/{name}'
    with (urlopen(url, timeout=45) if args.download else (args.bundles / name).open('rb')) as src:
        raw = src.read(LIMIT + 1)
    if len(raw) > LIMIT or sha256(raw).hexdigest() != RELEASES[version]:
        raise ValueError(f'{name}: unexpected bundle; will not unpack')
    with ZipFile(BytesIO(raw)) as bundle:
        package = bundle.read(f'CascadiaPackage_{version}_x64.msix')
    with ZipFile(BytesIO(package)) as z, tempfile.TemporaryDirectory(prefix='smooth-terminal-art-') as work:
        root = Path(work)
        (root / 'Images').mkdir()
        (root / 'AppxManifest.xml').write_bytes(z.read('AppxManifest.xml'))
        # Preserve the entire app-list artwork family including negative-control
        # variants, not just the three expected files. Never extract an EXE or arbitrary path.
        names = [n for n in z.namelist() if re.fullmatch(r'Images/Square44x44Logo[.A-Za-z0-9_-]*\.png', n)]
        if len(names) != 99 or any('lightunplated' in n for n in names):
            raise ValueError(f'{name}: unexpected artwork qualifiers')
        for n in names:
            (root / n).write_bytes(z.read(n))
        for size, expected in PNG.items():
            art = root / f'Images/Square44x44Logo.targetsize-{size}_altform-unplated.png'
            if sha256(art.read_bytes()).hexdigest() != expected:
                raise ValueError(f'{name}: unexpected {size}px publisher art')
        if args.harness:
            env = dict(os.environ, SMOOTH_TERMINAL_SAMPLE=str(root))
            subprocess.run([args.harness, TEST, '--exact', '--ignored', '--nocapture'], env=env, timeout=60, check=True)
        result = 'native 32/44/64px, dark AND light match' if args.harness else 'archive inputs only (not a native pixel test)'
        print(f'Terminal {version} (SHA256 {RELEASES[version]}): {result}', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    inputs = parser.add_mutually_exclusive_group(required=True)
    inputs.add_argument('--download', action='store_true', help='read the three pinned public releases from microsoft/terminal')
    inputs.add_argument('--bundles', type=Path, help='read the three already downloaded bundles by their official filenames')
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--harness', type=Path, help='Windows smooth-platform test harness from this revision')
    mode.add_argument('--inspect-only', action='store_true', help='verify inputs only, no Windows or executable required')
    args = parser.parse_args()
    if args.harness:
        args.harness = args.harness.resolve(strict=True)
        listing = subprocess.check_output([args.harness, '--list', '--ignored'], text=True, timeout=30)
        if f'{TEST}: test' not in listing.splitlines():
            raise ValueError('Refusing an empty test run; harness is missing the exact Terminal test')
    for version in RELEASES:
        sample(version, args)


if __name__ == '__main__':
    main()
