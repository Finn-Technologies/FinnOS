"""Rebuild the offline documentation index from the checkout."""
import os
import re
import subprocess
from collections import defaultdict
from html import escape
from pathlib import Path
from urllib.parse import quote

os.chdir(Path(__file__).resolve().parents[1])
output = 'docs/system-map.html'
files = sorted(set(subprocess.check_output(
    ['git', 'ls-files', '-z'], text=True).split('\0')) - {'', output}
    | {'docs/system-map.svg', 'scripts/system-map.py'})
sections = defaultdict(list)


def add(group, name, detail, path):
    assert Path(path).exists() or Path(path).is_symlink(), path
    target = Path(path)
    if target.is_symlink() and not target.exists():
        detail = f'Image symlink → {target.readlink()} · Open containing directory'
        target = target.parent
    sections[group].append(
        f'<a href="../{quote(str(target))}"><b>{escape(name)}</b> '
        f'<span>{escape(detail)}</span> <small>{escape(path)}</small></a>')


for line in Path('NAMING.md').read_text().splitlines():
    if line.startswith('| **'):
        _, name, meaning, _ = line.split('|')
        add('Names', name.strip(' *'), meaning.strip().replace('`', ''), 'NAMING.md')
add('Names', 'CoreAI', 'Opt-in local inference for DeepSystem', 'docs/deepsystem.md')
add('Names', 'finn_desktop_v1', 'Wayland desktop control protocol',
    'src/protocol/finn-desktop-v1.xml')
for line in Path('assets/apps.registry').read_text().splitlines():
    if line.strip() and not line.startswith('#'):
        key, name, icon, cmd, note, *_ = map(str.strip, line.split('|'))
        add('Registry apps', name, f'{key} · {note} · {cmd} · {icon}',
            'assets/elaris.desktop' if key == 'elaris' else f'apps/{key}')
for key, role in [('greeter', 'Sign-in'), ('oobe', 'First setup'),
                  ('recovery-mode', 'Recovery and installation'), ('wallpaper', 'Background')]:
    add('System apps', key if key == 'recovery-mode' else 'finn-' + key, role, 'apps/' + key)

for line in """boot|finn-boot · UEFI picker, BLS entries and unified kernel images
common|Shared paths, settings and glass rendering
comp|finn-comp · Wayland windows, workspaces, input and stacking
protocol|Wayland extension definitions
session|finn-session · app registry, launch broker and client
shell|finn-shell · desktop, tablet, phone and TV interfaces
system|Accounts, login, display modes, networking, Bluetooth, audio and guest tools
ui|FinnUI · controls, animations, translations and SDK exports
qtplugin|Qt platform theme and widget style
compat|Linux desktop entries, Flatpak, AppImage and Windows via finn-win and Android via apklayer
darwin|finn-darwin · Mach-O, Objective-C, Foundation and AppKit
ohos|finn-ohos · OpenHarmony packages, Panda VM and ArkUI
recovery|Recovery and dual-boot planning
ota|finn-update · signed A/B updates, resume and deltas""".splitlines():
    key, role = line.split('|')
    add('Subsystems', key, role, 'src/' + key)

for name in ('finn-bootx64.efi', 'finn-bootaa64.efi'):
    add('Build targets', name, 'UEFI bootloader', 'src/boot/Makefile')
add('Build targets', 'finn-session', 'Session broker', 'src/session/Makefile')
add('Build targets', 'finnui_qml', 'FinnUI QML module', 'src/ui/CMakeLists.txt')
add('Tools', 'finn-update', 'Update client', 'src/ota/finn-update')
add('Names', 'libfinn_wl_clamp.so', 'Wayland sizing helper for Wine', 'src/compat/wl_clamp.c')
for path in files:
    p = Path(path)
    if p.suffix == '.md' or path in ('LICENSE', 'NOTICE', 'CREDITS'):
        headings = re.findall(r'^#{1,2} +(.+)$', p.read_text(), re.M)
        add('Documents', headings[0] if headings else p.name,
            ' · '.join(headings[1:]).replace('`', ''), path)
    if p.parent == Path('base') and p.suffix in ('.service', '.timer'):
        add('Units', p.name, re.search('^Description=(.*)', p.read_text(), re.M)[1], path)
    if p.name == 'CMakeLists.txt':
        for kind, target in re.findall(r'add_(library|executable)\(([\w:-]+)', p.read_text()):
            add('Build targets', target, kind, path)
    if p.parent == Path('tools') and not p.suffix:
        add('Tools', p.name, 'Script', path)
    if path.startswith('base/packages.') and not p.is_symlink():
        packages = [s for s in p.read_text().splitlines() if s and not s.startswith('#')]
        add('Image profiles', p.suffix[1:], f'{len(packages)} entries · Open package list', path)
    if path == 'src/common/paths.hpp':
        for key, value in re.findall(r'\b(k\w+)\s*=\s*"([^"]+)"', p.read_text()):
            add('Shared constants', key, value, path)

for path in files:
    add('Files', Path(path).name, '', path)

html = """<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>FinnOS system map</title>
<style>
@font-face{font-family:Fixel;src:url(../assets/fonts/FixelDisplay/FixelDisplay-Regular.otf)}
body{margin:auto;max-width:1200px;background:#0b0e14;color:#edf4ff;font:17px/1.5 Fixel,sans-serif}
main{padding:0 3% 6%}img{width:100%}a,summary{color:#7ab8ff;cursor:pointer}
input{width:100%;padding:14px;background:#141d2b;color:white;border:1px solid #536985;border-radius:10px;font:inherit}
header{position:sticky;top:0;background:#0b0e14;padding:12px 0}
summary{padding:14px 0;font-size:20px;border-bottom:1px solid #304058}
details a{display:grid;grid-template-columns:1fr 2fr 1.4fr;gap:12px;padding:12px;border-bottom:1px solid #202c40;text-decoration:none;overflow-wrap:anywhere}
details a:hover{background:#141d2b}span{color:#d3deef}small,output{color:#67dec9}
[hidden]{display:none}@media(max-width:720px){details a{display:block}span,small{display:block}}
</style>
<a href="system-map.svg"><img src="system-map.svg" alt="Open the FinnOS architecture diagram at full size"></a>
<main><h1>Source index · VERSION_NUMBER</h1>
<p>Explore the checkout by name or file path. Entries describe source and build definitions.
Installed apps, available runtimes and hardware support vary by machine.
See <a href="compatibility.md">runtime limits</a> and <a href="testing.md">verification coverage</a>.</p>
<header><input type="search" aria-label="Search all sections" placeholder="Search apps, commands, docs and files">
<output aria-live="polite"></output></header>
""".replace('VERSION_NUMBER', Path('VERSION').read_text().strip())
for group, rows in sections.items():
    state = ' open' if group == 'Names' else ''
    html += f'<details{state}><summary>{group} · {len(rows)}</summary>\n'
    html += '\n'.join(rows) + '\n</details>\n'
html += """</main><script>
const search = document.querySelector('input');
search.oninput = () => {
  const q = search.value.trim().toLowerCase();
  let total = 0;
  for (const section of document.querySelectorAll('details')) {
    let count = 0;
    for (const row of section.querySelectorAll('a')) {
      row.hidden = !row.textContent.toLowerCase().includes(q);
      if (!row.hidden) count++;
    }
    section.hidden = !count;
    section.open = q ? count > 0 : section.firstChild.textContent.startsWith('Names');
    total += count;
  }
  document.querySelector('output').textContent = q ? total + ' matching entries' : '';
};
</script></html>
"""
Path(output).write_text(html)
