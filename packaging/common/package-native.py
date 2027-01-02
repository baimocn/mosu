#!/usr/bin/env python3
"""Package binaries built on native Windows or macOS hosts."""
import argparse
import hashlib
import os
from pathlib import Path
import platform
import plistlib
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib

repo = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser()
parser.add_argument('--output', type=Path, default=repo/'dist')
args = parser.parse_args()
if sys.platform not in ('win32', 'darwin'):
    parser.error('Run on a native Windows or macOS host')
version = tomllib.loads((repo/'Cargo.toml').read_text())['workspace']['package']['version']
arch = {'amd64':'x86_64','x86_64':'x86_64','arm64':'aarch64','aarch64':'aarch64'}[platform.machine().lower()]
os_name = 'windows' if sys.platform == 'win32' else 'macos'
name = f'mosu-v{version}-{os_name}-{arch}'
output = args.output.resolve()
output.mkdir(parents=True, exist_ok=True)
binaries = Path(os.environ.get('CARGO_TARGET_DIR', repo/'target'))/'release'
commit = subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
with tempfile.TemporaryDirectory(prefix='mosu-package-') as temp:
    stage = Path(temp)/name
    stage.mkdir()
    suffix = '.exe' if os_name == 'windows' else ''
    for binary in ('mosu-gui','mosu-cli'):
        shutil.copy2(binaries/(binary+suffix),stage/(binary+suffix))
    for doc in ('README.md','CHANGELOG.md','LICENSE','PRODUCT.md','DESIGN.md'):
        shutil.copy2(repo/doc,stage/doc)
    (stage/'docs').mkdir()
    for doc in ('desktop-workbench.md','cross-platform-release.md','agent-wechat.md','im-pi-kernel.md'):
        shutil.copy2(repo/'docs'/doc,stage/'docs'/doc)
    shutil.copy2(repo/'crates/mosu-gui/assets/lucide/LICENSE',stage/'LICENSE.lucide')
    shutil.copy2(repo/'crates/mosu-gui/web/public/pi-LICENSE.txt',stage/'LICENSE.pi')
    shutil.copy2(repo/'crates/mosu-gui/web/public/typebox-LICENSE.txt',stage/'LICENSE.typebox')
    (stage/'BUILD-INFO.txt').write_text(f'version={version}\ncommit={commit}\ntarget={os_name}-{arch}\n',encoding='utf-8')
    if os_name == 'windows':
        from windows_imports import imports
        records=[]
        for binary in ('mosu-gui.exe','mosu-cli.exe'):
            dependencies=imports(stage/binary)
            assert not any(d.lower().startswith(('vcruntime','msvcp140')) for d in dependencies), 'Visual C runtime was not linked statically'
            records.append(binary+'\n'+'\n'.join(dependencies)+'\n')
        (stage/'DEPENDENCIES.txt').write_text('\n'.join(records),encoding='utf-8')
        for item in ('Install.ps1','run-preview.cmd'):
            shutil.copy2(repo/'packaging/windows'/item,stage/item)
        images=[(n,(repo/f'crates/mosu-gui/assets/mosu-{n}.png').read_bytes()) for n in (16,32,48,64,128,256)]
        offset=6+16*len(images)
        entries=[]
        for size,data in images:
            entries.append(struct.pack('<BBBBHHII',size%256,size%256,0,0,1,32,len(data),offset))
            offset+=len(data)
        (stage/'mosu.ico').write_bytes(struct.pack('<HHH',0,1,len(images))+b''.join(entries)+b''.join(data for _,data in images))
    else:
        bundle=stage/'Mosu.app/Contents'
        (bundle/'MacOS').mkdir(parents=True)
        (bundle/'Resources').mkdir()
        shutil.move(stage/'mosu-gui',bundle/'MacOS/mosu-gui')
        info={'CFBundleName':'Mosu','CFBundleDisplayName':'墨溯 Mosu','CFBundleIdentifier':'cn.baimo.mosu',
              'CFBundleExecutable':'mosu-gui','CFBundleIconFile':'Mosu.icns',
              'CFBundleShortVersionString':version.split('-')[0],
              'CFBundleVersion':version.split('-')[0]+'d'+version.rsplit('.',1)[1],
              'CFBundlePackageType':'APPL','LSMinimumSystemVersion':'13.0','NSHighResolutionCapable':True}
        (bundle/'Info.plist').write_bytes(plistlib.dumps(info))
        iconset=Path(temp)/'Mosu.iconset'
        iconset.mkdir()
        for n in (16,32,128,256,512):
            for factor in (1,2):
                size=n*factor
                dest=iconset/f'icon_{n}x{n}{"@2x" if factor==2 else ""}.png'
                shutil.copy2(repo/f'crates/mosu-gui/assets/mosu-{min(size,512)}.png',dest)
                if size>512:
                    subprocess.run(['sips','-z',str(size),str(size),str(dest)],check=True,stdout=subprocess.DEVNULL)
        subprocess.run(['iconutil','-c','icns',str(iconset),'-o',str(bundle/'Resources/Mosu.icns')],check=True)
        launcher=stage/'run-preview.command'
        shutil.copy2(repo/'packaging/macos/run-preview.command',launcher)
        launcher.chmod(0o755)
        subprocess.run(['codesign','--force','--deep','--sign','-',str(bundle.parent)],check=True)
        subprocess.run(['codesign','--verify','--deep','--strict',str(bundle.parent)],check=True)
    archive=Path(shutil.make_archive(str(output/name),'zip',temp,name))
    digest=hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_suffix('.zip.sha256').write_text(f'{digest}  {archive.name}\n',encoding='utf-8')
    print(archive)
