"""PR-only, offscreen checks against the tested Windows EXE and its synthetic render fixtures."""
import copy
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
# Smooth 0.7.1 exposes 40 languages. Keep this expected list independent of the
# app's locale registry so a missing, duplicated or mistranslated label fails.
LANGUAGES = (
    'English', 'Bahasa Indonesia', 'Català', 'Čeština', 'Dansk', 'Deutsch',
    'Eesti', 'Español', 'Français', 'Hrvatski', 'Italiano', 'Latviešu',
    'Lietuvių', 'Magyar', 'Nederlands', 'Norsk bokmål', 'Polski', 'Português',
    'Română', 'Slovenčina', 'Slovenščina', 'Srpski', 'Suomi', 'Svenska',
    'Tiếng Việt', 'Türkçe', 'Ελληνικά', 'Български', 'Қазақша', 'Русский',
    'Українська', 'العربية', 'فارسی', 'हिन्दी', 'বাংলা', 'ไทย',
    '日本語', '简体中文', '繁體中文', '한국어',
)
LANGUAGE_COLUMNS = 3
EPS = .01  # existing DIP rounding tolerance; <= .02 pixels at the tested scales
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


def language_menu(view, locale):
    """Check the actual accessible spots of the new column-major selector.

    The old one-column hit_rows validator remains the contract for Chrome.
    A language selector has exactly 3 non-overlapping columns and must expose
    each language plus Auto exactly once, all without scrolling or clipping.
    """
    _, _, width, height = view['at']
    if not (math.isfinite(width) and math.isfinite(height) and width > 0 and height > 0):
        raise ValueError(f'Invalid language menu bounds: {view["at"]}')
    columns = []
    rectangles = []
    labels = []
    for spot in view['spots']:
        x, y, w, h = spot['at']
        if not (all(math.isfinite(n) for n in (x, y, w, h)) and
                w > 0 and h > 0 and x >= 0 and y >= 0 and
                x + w <= width + EPS and y + h <= height + EPS):
            raise ValueError(f'Empty or out-of-bounds language target: {spot}')
        for label, (px, py, pw, ph) in rectangles:
            # Test both axes for *every* pair, not merely adjacent targets in
            # the same column. Touching shared edges are not an overlap.
            if min(x+w, px+pw) - max(x, px) > EPS and min(y+h, py+ph) - max(y, py) > EPS:
                raise ValueError(f'Overlapping language targets: {label!r}, {spot}')
        if not columns or abs(x - columns[-1][0]['at'][0]) > EPS:
            if columns:
                px, _, pw, _ = columns[-1][0]['at']
                if x < px + pw - EPS:
                    raise ValueError(f'Columns overlap or are not in reading order: {spot}')
            columns.append([])
        col = columns[-1]
        if col:
            px, py, pw, ph = col[-1]['at']
            if (abs(x - px) > EPS or abs(w - pw) > EPS or abs(h - ph) > EPS or
                    abs(y - py - ph) > EPS):
                raise ValueError(f'Inconsistent, gapped or overlapping column rows: {spot}')
        col.append(spot)
        rectangles.append((spot['name'], (x, y, w, h)))
        labels.append(spot['name'])
    auto = '自动' if locale == 'zh-CN' else '自動'
    expected = (auto, *LANGUAGES)
    if tuple(labels) != expected:
        raise ValueError(f'Expected Auto and all 40 distinct language names in reading order: {labels}')
    per_col = math.ceil(len(expected) / LANGUAGE_COLUMNS)
    lengths = [min(per_col, len(expected) - c * per_col) for c in range(LANGUAGE_COLUMNS)]
    if [len(col) for col in columns] != lengths:
        raise ValueError(f'Expected three visible language columns of {lengths}, got {[len(c) for c in columns]}')
    # Align the top of each column and test the shared row grid (including the
    # shorter final column). This catches gaps or partial rows accidentally
    # reported as a valid set of 41 clickable text labels.
    first = columns[0]
    for col in columns[1:]:
        for row, reference in zip(col, first):
            if any(abs(row['at'][idx] - reference['at'][idx]) > EPS for idx in (1, 2, 3)):
                raise ValueError(f'Language columns do not share a visible row grid: {row}')
    return labels


def check_language_validator():
    """Independent synthetic negatives. The actual render is checked below.

    Use the reported Server failure rectangle (Magyar, [161, 7, 154, 34])
    as the second column's origin. The other synthetic rectangles are not
    represented as native screenshots or proof of a successful Windows run.
    """
    def rejected(view, check, reason):
        try:
            check(view)
        except ValueError:
            return
        raise ValueError(f'Language validator accepted {reason}')

    expected = ('自动', *LANGUAGES)
    grid = {'at': [0, 0, 476, 490], 'spots': [
        {'name': label, 'at': [7 + i // 14 * 154, 7 + i % 14 * 34, 154, 34]}
        for i, label in enumerate(expected)
    ]}
    if grid['spots'][14] != {'name': 'Magyar', 'at': [161, 7, 154, 34]}:
        raise ValueError('Regression fixture no longer contains the reported native rectangle')
    rejected(grid, hit_rows, 'a valid grid under the old single-column contract')
    language_menu(grid, 'zh-CN')

    def verify_bad(reason, change):
        view = copy.deepcopy(grid)
        change(view)
        rejected(view, lambda v: language_menu(v, 'zh-CN'), reason)

    verify_bad('missing language', lambda v: v['spots'].pop())
    verify_bad('duplicate Chinese language', lambda v: v['spots'][39].update(name='简体中文'))
    verify_bad('empty hit area', lambda v: v['spots'][5]['at'].__setitem__(2, 0))
    verify_bad('target outside the menu', lambda v: v['spots'][-1]['at'].__setitem__(1, 480))
    verify_bad('row overlap', lambda v: v['spots'][1]['at'].__setitem__(1, 39))
    verify_bad('overlap between columns', lambda v: [
        spot['at'].__setitem__(0, 159) for spot in v['spots'][14:28]
    ])
    verify_bad('wrong column reading order', lambda v: v['spots'].__setitem__(slice(1, 3), v['spots'][1:3][::-1]))
    verify_bad('misaligned column rows', lambda v: [
        spot['at'].__setitem__(1, spot['at'][1] + 1) for spot in v['spots'][28:]
    ])
    two_columns = {'at': [0, 0, 322, 728], 'spots': [
        {'name': label, 'at': [7 + i//21 * 154, 7 + i%21 * 34, 154, 34]}
        for i, label in enumerate(expected)
    ]}
    rejected(two_columns, lambda v: language_menu(v, 'zh-CN'), 'wrong number of otherwise valid columns')
    print('Synthetic language geometry: old one-column negative, new three-column positive, all nine corruption controls rejected')


def chrome(view, locale):
    labels = hit_rows(view)
    new, all_windows, close_all = MENU[locale]
    if len(labels) < 4 or labels[0] != 'Google Chrome' or labels[1] not in new or not {all_windows, close_all} <= set(labels[2:]):
        raise ValueError(f'Unexpected {locale} multi-window targets: {labels}')


def main(exe, out):
    check_language_validator()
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
        for locale in ('zh-CN', 'zh-tw'):
            scales = (1, 1.25, 1.5, 2)
            baseline = None
            for scale in scales:
                folder = Path(home) / f'{locale}-{scale}'
                search = ['search:Settings'] if scale == 1 else []
                render('layers', folder, 'menu-browser', 'menu-language', *search, locale, f'scale={scale}')
                layers = json.loads((folder / 'layers.json').read_text(encoding='utf-8'))
                menu = layers['menu-browser']
                chrome(menu, locale)
                language = layers['menu-language']
                language_menu(language, locale)
                for layer in [menu, language]:
                    size = dimensions(folder / layer['file'])
                    expected = tuple(math.ceil(dip * scale) for dip in layer['at'][2:])
                    if size != expected:
                        raise ValueError(f'{locale} {scale=} expected {expected} pixels, got {size}')
                logical = tuple((layer['at'], layer['spots']) for layer in (menu, language))
                if baseline is not None and logical != baseline:
                    raise ValueError(f'{locale} logical Chrome or language click targets changed at {scale=}')
                baseline = logical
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
                print(f'{locale} {scale:g}x: Chrome and New window distinct; two window commands; 40 languages in 3 columns; PNG scale and hit bounds OK')


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]))
