"""PR-only, offscreen checks against the tested Windows EXE and its synthetic render fixtures."""
import json
import math
import os
import struct
import subprocess
import sys
import tempfile
from pathlib import Path


# These are end-user labels, independent of the selector implementation. A fallback to
# English, a mix-up between Chinese scripts, or a missing language must be visible.
LANGUAGES = {'English', 'Čeština', 'Deutsch', 'Español', 'Français', 'Italiano', 'Magyar', 'Polski',
             'Português', 'Tiếng Việt', 'Türkçe', 'Русский', '日本語', '한국어', '简体中文', '繁體中文'}
MENU = {
    'zh-CN': ({'新窗口', '新建窗口'}, '所有窗口', '关闭所有窗口'),
    'zh-tw': ({'新視窗'}, '所有視窗', '關閉所有視窗'),
}


def dimensions(path):
    with path.open('rb') as image:
        header = image.read(24)
    if len(header) != 24 or header[:16] != b'\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR':
        raise ValueError(f'Invalid PNG: {path}')
    size = struct.unpack('>II', header[16:24])
    if not all(100 <= n <= 2400 for n in size):
        raise ValueError(f'Unexpected size for {path}: {size}')
    return size


def hit_rows(view):
    _, _, width, height = view['at']
    bottom = 0
    labels = []
    for spot in view['spots']:
        x, y, w, h = spot['at']
        if not (w > 0 and h > 0 and x >= 0 and y >= bottom and x + w <= width + .01 and y + h <= height + .01):
            raise ValueError(f"Overlapping, empty or out-of-bounds menu target: {spot}")
        bottom = y + h
        labels.append(spot['name'])
    return labels


def chrome(view, locale):
    labels = hit_rows(view)
    new, all_windows, close_all = MENU[locale]
    if len(labels) < 4 or labels[0] != 'Google Chrome' or labels[1] not in new or not {all_windows, close_all} <= set(labels[2:]):
        raise ValueError(f'Unexpected {locale} multi-window targets: {labels}')


def main(exe, out):
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as home:
        def render(view, path, *options):
            subprocess.run([str(exe), '--render', view, str(path), *options],
                           env=dict(os.environ, SMOOTH_HOME=home), check=True, timeout=30)

        previews = [('en-dark', 'menu', []), ('en-light', 'menu', ['light']), ('pl-light', 'menu', ['pl', 'light']),
                    ('zh-CN-dark', 'menu', ['zh-CN']), ('zh-CN-browser-multi', 'menu-browser', ['zh-CN'])]
        for name, view, flags in previews:
            path = out / f'{name}.png'
            render(view, path, *flags)
            width, height = dimensions(path)
            print(f'{path}: {width} x {height}')

        # Layers expose logical click targets and the PNG from this very drawing pass.
        # Check actual pixel dimensions as well as the (DPI-independent) hit geometry.
        # This is not a physical monitor switch or an interactive IME test.
        for locale, scales in [('zh-CN', (1, 1.25, 1.5, 2)), ('zh-tw', (1,))]:
            baseline = None
            for scale in scales:
                folder = Path(home) / f'{locale}-{scale}'
                search = ['search:Settings'] if scale == 1 else []
                render('layers', folder, 'menu-browser', 'menu-language', *search, locale, f'scale={scale}')
                layers = json.loads((folder / 'layers.json').read_text(encoding='utf-8'))
                menu = layers['menu-browser']
                chrome(menu, locale)
                languages = hit_rows(layers['menu-language'])
                auto = '自动' if locale == 'zh-CN' else '自動'
                if languages[:1] != [auto] or len(languages) != 1 + len(LANGUAGES) or set(languages[1:]) != LANGUAGES:
                    raise ValueError(f'Expected Auto and all 16 distinct languages: {languages}')
                for layer in [menu, layers['menu-language']]:
                    size = dimensions(folder / layer['file'])
                    expected = tuple(math.ceil(dip * scale) for dip in layer['at'][2:])
                    if size != expected:
                        raise ValueError(f'{locale} {scale=} expected {expected} pixels, got {size}')
                if baseline is not None and (menu['at'], menu['spots']) != baseline:
                    raise ValueError(f'{locale} logical click targets changed at {scale=}')
                baseline = (menu['at'], menu['spots'])
                if scale == 1:
                    # One fixture, same spelling: an installed app's name is external
                    # content. It stays 'Settings'; Smooth's command is translated.
                    names = {s['name'] for s in layers['search:Settings']['spots']}
                    expected = {'Settings. 应用', '设置. 命令'} if locale == 'zh-CN' else {'Settings. 應用程式', '設定. 指令'}
                    if not expected <= names:
                        raise ValueError(f'{locale} external name or translated command missing: {names}')
                    (out / f'{locale}-languages.png').write_bytes((folder / layers['menu-language']['file']).read_bytes())
                    if locale == 'zh-tw':
                        (out / 'zh-TW-browser-multi.png').write_bytes((folder / menu['file']).read_bytes())
                if locale == 'zh-CN' and scale != 1:
                    (out / f'zh-CN-browser-{round(scale * 100)}pct.png').write_bytes((folder / menu['file']).read_bytes())
                print(f'{locale} {scale:g}x: Chrome and New window distinct; two window commands; 16 languages; PNG scale and hit bounds OK')


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]))
